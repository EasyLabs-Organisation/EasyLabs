//! The small parts of a `tokenizer.json`, checked: what is supported is turned into the
//! steps of the pipeline, everything else is refused with the name of its part.
//!
//! Supported: no normalizer or NFC; the pre-tokenizer steps `Split` (with one of the known
//! patterns, `Isolated`, not inverted), `Digits` and `ByteLevel`, with `ByteLevel` as the
//! last step and at most 16 steps that change the pieces;
//! a `ByteLevel` post-processor or none; the `ByteLevel` decoder; a BPE model
//! without dropout, prefix or suffix.

use super::{json::shown, pattern::SplitPattern};
use crate::TokenizerError;
use serde_json::{Map, Value};

/// What is done to text before it is cut.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Normalizer {
    /// Nothing.
    None,
    /// Unicode normalization form C.
    Nfc,
}

/// One step of the pre-tokenizer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Step {
    /// Cut by a pattern; every match and every gap is a piece.
    Split(SplitPattern),
    /// Cut out digits (`char::is_numeric`): each one alone, or each run of them.
    Digits {
        /// Whether each digit is a piece of its own.
        individual: bool,
    },
    /// Prepend a space if asked and the piece has none, cut by the GPT-2 pattern if asked,
    /// then hand the bytes to the model. Always the last step.
    ByteLevel {
        /// Whether a space is put before a piece that does not start with one.
        add_prefix_space: bool,
        /// Whether the piece is cut by the GPT-2 pattern.
        use_regex: bool,
    },
}

/// The checked pipeline of a tokenizer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Pipeline {
    /// The normalizer.
    pub(crate) normalizer: Normalizer,
    /// The steps of the pre-tokenizer, ending with [`Step::ByteLevel`].
    pub(crate) steps: Vec<Step>,
}

fn unsupported(part: &str, found: impl Into<String>) -> TokenizerError {
    TokenizerError::HfUnsupported {
        part: part.to_owned(),
        found: found.into(),
    }
}

/// A value as short text for an error.
fn described(value: &Value) -> String {
    shown(&value.to_string())
}

/// The value as an object with only the `allowed` keys, and its `type`.
fn typed<'v>(
    value: &'v Value,
    part: &str,
    allowed: &[&str],
) -> Result<&'v Map<String, Value>, TokenizerError> {
    let object = value
        .as_object()
        .ok_or_else(|| unsupported(part, described(value)))?;
    if let Some(key) = object
        .keys()
        .find(|key| *key != "type" && !allowed.contains(&key.as_str()))
    {
        return Err(unsupported(
            part,
            format!("the key \"{}\" in {}", shown(key), described(value)),
        ));
    }
    Ok(object)
}

/// The `type` of an object.
fn kind(value: &Value) -> &str {
    value.get("type").and_then(Value::as_str).unwrap_or("")
}

/// A field that must be a boolean; `default` if it is absent.
fn flag(
    object: &Map<String, Value>,
    key: &str,
    part: &str,
    default: Option<bool>,
) -> Result<bool, TokenizerError> {
    match object.get(key) {
        Some(Value::Bool(value)) => Ok(*value),
        None => default.ok_or_else(|| TokenizerError::HfNotThisFormat {
            detail: format!("{part} has no \"{key}\""),
        }),
        Some(other) => Err(TokenizerError::HfNotThisFormat {
            detail: format!("\"{key}\" of {part} is {}", described(other)),
        }),
    }
}

/// Checks `version`, `truncation` and `padding`, and builds the pipeline from
/// `normalizer`, `pre_tokenizer`, `post_processor` and `decoder`.
pub(crate) fn pipeline(settings: &Map<String, Value>) -> Result<Pipeline, TokenizerError> {
    match settings.get("version") {
        None => {}
        Some(Value::String(version)) if version == "1.0" => {}
        Some(other) => return Err(unsupported("version", described(other))),
    }
    for part in ["truncation", "padding"] {
        if let Some(value) = settings.get(part).filter(|value| !value.is_null()) {
            return Err(unsupported(part, described(value)));
        }
    }
    let normalizer = normalizer(settings.get("normalizer").unwrap_or(&Value::Null))?;
    let mut steps = Vec::new();
    match settings.get("pre_tokenizer") {
        Some(value) if !value.is_null() => pre_tokenizer(value, &mut steps)?,
        _ => {}
    }
    let steps = without_idle_digit_steps(steps);
    if steps.len() > MAX_STEPS {
        return Err(unsupported(
            "pre_tokenizer",
            format!(
                "{} steps that each change the pieces; at most {MAX_STEPS} are supported",
                steps.len()
            ),
        ));
    }
    let byte_levels = steps
        .iter()
        .filter(|step| matches!(step, Step::ByteLevel { .. }))
        .count();
    if byte_levels != 1 || !matches!(steps.last(), Some(Step::ByteLevel { .. })) {
        return Err(unsupported(
            "pre_tokenizer",
            "a pipeline that does not end with exactly one ByteLevel step",
        ));
    }
    match settings.get("post_processor") {
        Some(value) if !value.is_null() => byte_level_only(value, "post_processor")?,
        _ => {}
    }
    match settings.get("decoder") {
        Some(value) if !value.is_null() => byte_level_only(value, "decoder")?,
        _ => return Err(unsupported("decoder", "no decoder")),
    }
    Ok(Pipeline { normalizer, steps })
}

/// The most steps of a pre-tokenizer, the `ByteLevel` step included, once steps that change
/// nothing are left out. Each step goes over the whole text once, so this bounds the work
/// of encoding to a fixed number of passes, whatever the file says. The tokenizers this
/// crate is made for have two or three steps.
const MAX_STEPS: usize = 16;

/// `steps` without the `Digits` steps that cut nothing.
///
/// After a `Digits` step every piece is a run of digits (or one digit, with
/// `individual_digits`) or a run without digits, and later steps only cut pieces further,
/// which keeps that true. So a `Digits` step after one that is as strong (the same rule, or
/// one digit per piece before a step that keeps runs) cuts nothing and is left out; at most
/// two `Digits` steps remain. Leaving them out bounds the work a long list of them would
/// cause.
fn without_idle_digit_steps(steps: Vec<Step>) -> Vec<Step> {
    // The strongest `Digits` step so far: `None`, runs (`false`), or one digit (`true`).
    let mut strongest: Option<bool> = None;
    steps
        .into_iter()
        .filter(|step| match *step {
            Step::Digits { individual } => {
                let idle = strongest.is_some_and(|before| before || !individual);
                if !idle {
                    strongest = Some(individual);
                }
                !idle
            }
            _ => true,
        })
        .collect()
}

fn normalizer(value: &Value) -> Result<Normalizer, TokenizerError> {
    if value.is_null() {
        return Ok(Normalizer::None);
    }
    match kind(value) {
        "NFC" => {
            typed(value, "normalizer", &[])?;
            Ok(Normalizer::Nfc)
        }
        "Sequence" => {
            let object = typed(value, "normalizer", &["normalizers"])?;
            let parts = object
                .get("normalizers")
                .and_then(Value::as_array)
                .ok_or_else(|| unsupported("normalizer", described(value)))?;
            // NFC applied twice is NFC applied once.
            let mut result = Normalizer::None;
            for part in parts {
                if normalizer(part)? == Normalizer::Nfc {
                    result = Normalizer::Nfc;
                }
            }
            Ok(result)
        }
        other => Err(unsupported(
            "normalizer",
            format!("the type \"{}\"", shown(other)),
        )),
    }
}

fn pre_tokenizer(value: &Value, steps: &mut Vec<Step>) -> Result<(), TokenizerError> {
    const PART: &str = "pre_tokenizer";
    match kind(value) {
        "Sequence" => {
            let object = typed(value, PART, &["pretokenizers"])?;
            let parts = object
                .get("pretokenizers")
                .and_then(Value::as_array)
                .ok_or_else(|| unsupported(PART, described(value)))?;
            for part in parts {
                pre_tokenizer(part, steps)?;
            }
        }
        "ByteLevel" => {
            let object = typed(
                value,
                PART,
                &["add_prefix_space", "trim_offsets", "use_regex"],
            )?;
            flag(object, "trim_offsets", PART, None)?;
            steps.push(Step::ByteLevel {
                add_prefix_space: flag(object, "add_prefix_space", PART, None)?,
                use_regex: flag(object, "use_regex", PART, Some(true))?,
            });
        }
        "Digits" => {
            let object = typed(value, PART, &["individual_digits"])?;
            steps.push(Step::Digits {
                individual: flag(object, "individual_digits", PART, None)?,
            });
        }
        "Split" => {
            let object = typed(value, PART, &["pattern", "behavior", "invert"])?;
            let pattern = match object.get("pattern") {
                Some(Value::Object(pattern)) if pattern.len() == 1 => pattern.get("Regex"),
                _ => None,
            };
            let Some(Value::String(pattern)) = pattern else {
                return Err(unsupported(
                    PART,
                    format!("the split pattern {}", described(value)),
                ));
            };
            let known = SplitPattern::recognize(pattern).ok_or_else(|| {
                unsupported(PART, format!("the split pattern \"{}\"", shown(pattern)))
            })?;
            if object.get("behavior").and_then(Value::as_str) != Some("Isolated") {
                return Err(unsupported(
                    PART,
                    format!("the split behavior in {}", described(value)),
                ));
            }
            if flag(object, "invert", PART, None)? {
                return Err(unsupported(PART, "an inverted split"));
            }
            steps.push(Step::Split(known));
        }
        other => {
            return Err(unsupported(PART, format!("the type \"{}\"", shown(other))));
        }
    }
    Ok(())
}

/// A post-processor or decoder that must be `ByteLevel`; its flags do not change ids or
/// decoded text.
fn byte_level_only(value: &Value, part: &str) -> Result<(), TokenizerError> {
    if kind(value) != "ByteLevel" {
        return Err(unsupported(
            part,
            format!("the type \"{}\"", shown(kind(value))),
        ));
    }
    typed(
        value,
        part,
        &["add_prefix_space", "trim_offsets", "use_regex"],
    )?;
    Ok(())
}

/// The small fields of the BPE model that change the ids.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct ModelSettings {
    /// Whether a piece that is a token as a whole is taken as it is, without merging.
    pub(crate) ignore_merges: bool,
    /// The token that stands for a character without a token, if one is named.
    pub(crate) unk_token: Option<String>,
    /// Whether characters without a token in a row become one `unk_token`.
    pub(crate) fuse_unk: bool,
    /// Whether a character without a token is written as tokens `<0xNN>`, one per byte of
    /// its UTF-8, if the vocabulary has them all.
    pub(crate) byte_fallback: bool,
}

/// A boolean field of the model; `false` if it is absent or `null`.
fn model_flag(settings: &Map<String, Value>, key: &str) -> Result<bool, TokenizerError> {
    match settings.get(key) {
        None | Some(Value::Null) => Ok(false),
        Some(Value::Bool(value)) => Ok(*value),
        Some(other) => Err(TokenizerError::HfNotThisFormat {
            detail: format!("\"{key}\" of the model is {}", described(other)),
        }),
    }
}

/// Checks the small fields of the model and gives those that change the ids.
pub(crate) fn model(settings: &Map<String, Value>) -> Result<ModelSettings, TokenizerError> {
    const PART: &str = "model";
    match settings.get("type") {
        Some(Value::String(kind)) if kind == "BPE" => {}
        Some(other) => return Err(unsupported(PART, format!("the type {}", described(other)))),
        None => {
            return Err(TokenizerError::HfNotThisFormat {
                detail: "the model has no type".to_owned(),
            });
        }
    }
    match settings.get("dropout") {
        None | Some(Value::Null) => {}
        Some(Value::Number(number)) if number.as_f64() == Some(0.0) => {}
        Some(other) => {
            return Err(unsupported(
                PART,
                format!("the dropout {}", described(other)),
            ));
        }
    }
    for key in ["continuing_subword_prefix", "end_of_word_suffix"] {
        match settings.get(key) {
            None | Some(Value::Null) => {}
            Some(Value::String(text)) if text.is_empty() => {}
            Some(other) => {
                return Err(unsupported(PART, format!("the {key} {}", described(other))));
            }
        }
    }
    let unk_token = match settings.get("unk_token") {
        None | Some(Value::Null) => None,
        Some(Value::String(token)) => Some(token.clone()),
        Some(other) => {
            return Err(unsupported(
                PART,
                format!("the unk_token {}", described(other)),
            ));
        }
    };
    Ok(ModelSettings {
        ignore_merges: model_flag(settings, "ignore_merges")?,
        unk_token,
        fuse_unk: model_flag(settings, "fuse_unk")?,
        byte_fallback: model_flag(settings, "byte_fallback")?,
    })
}
