//! `tokenizer_config.json` and `special_tokens_map.json` of the library `transformers`.
//!
//! Only what can change the ids or the text is read. A setting that would make
//! `transformers` give other ids than the library `tokenizers` (such as `add_bos_token:
//! true`), and any key this crate does not know, is refused with the name of the key.

use super::{
    HfLimits,
    added::HfAddedToken,
    json::{Bounded, BoundedKey, Budget, first_time, read_document, shown},
    read::Added,
};
use crate::TokenizerError;
use serde::de::{self, DeserializeSeed, Deserializer, MapAccess, Visitor};
use serde_json::{Map, Value};
use std::fmt;

/// The settings of `tokenizer_config.json` that matter for ids and text.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TokenizerConfig {
    /// The tokens of `added_tokens_decoder`, sorted by the id each states.
    pub added_tokens: Vec<HfAddedToken>,
    /// `bos_token`: the token that starts a text, if one is named.
    pub bos_token: Option<String>,
    /// `eos_token`: the token that ends a text.
    pub eos_token: Option<String>,
    /// `pad_token`: the token for padding.
    pub pad_token: Option<String>,
    /// `unk_token`: the token for unknown text.
    pub unk_token: Option<String>,
    /// The other named tokens: `sep_token`, `cls_token`, `mask_token`, the entries of
    /// `additional_special_tokens` and of `extra_special_tokens`, with their names.
    pub other_named_tokens: Vec<(String, String)>,
    /// `chat_template`, if it is one text. A list of named templates is not read.
    pub chat_template: Option<String>,
    /// Whether `chat_template` is a list of named templates, which is not supported.
    pub chat_template_is_list: bool,
    /// `model_max_length`, if it is a number below 10^18 (`transformers` writes 10^30 for
    /// "no bound").
    pub model_max_length: Option<u64>,
    /// `tokenizer_class`, for information: the reference of this crate is the library
    /// `tokenizers`, whatever class `transformers` would build.
    pub tokenizer_class: Option<String>,
    /// `add_prefix_space`; it must agree with `tokenizer.json`.
    pub add_prefix_space: Option<bool>,
    /// `pretokenize_regex`; it must be the split pattern of `tokenizer.json`.
    pub pretokenize_regex: Option<String>,
    /// The flags given with a named token in object form, by content: single word, strip
    /// left, strip right, normalized. They must agree with the added token.
    pub(crate) named_flags: Vec<(String, [bool; 4])>,
}

/// The settings of `special_tokens_map.json`. Every token it names must agree with
/// `tokenizer_config.json` and be an added token.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SpecialTokensMap {
    /// The tokens by their names (`bos_token`, `eos_token`, ..., `additional_special_tokens`).
    pub named_tokens: Vec<(String, String)>,
    /// The flags given with a named token in object form, as in [`TokenizerConfig`].
    pub(crate) named_flags: Vec<(String, [bool; 4])>,
}

/// The keys of `tokenizer_config.json` that name one token.
const NAMED: &[&str] = &[
    "bos_token",
    "eos_token",
    "pad_token",
    "unk_token",
    "sep_token",
    "cls_token",
    "mask_token",
];
/// Keys that do not change ids or text, read and not used.
const HARMLESS: &[&str] = &[
    "vocab_size",
    "padding_side",
    "truncation_side",
    "model_input_names",
    "name_or_path",
    "processor_class",
];
fn unsupported(part: &str, found: String) -> TokenizerError {
    TokenizerError::HfUnsupported {
        part: part.to_owned(),
        found,
    }
}

impl TokenizerConfig {
    /// Reads a `tokenizer_config.json` from its bytes, under the bounds of `limits`.
    pub fn from_json(bytes: &[u8], limits: &HfLimits) -> Result<Self, TokenizerError> {
        let budget = Budget::new(limits);
        let (mut added, settings) = read_document(bytes, &budget, ConfigTop(&budget))?;
        added.sort_by_key(|token| token.id);
        let mut config = Self {
            added_tokens: added,
            ..Self::default()
        };
        const PART: &str = "tokenizer_config.json";
        for (key, value) in &settings {
            let key = key.as_str();
            let refused = || unsupported(PART, format!("\"{key}\": {}", shown(&value.to_string())));
            match key {
                "bos_token" => config.bos_token = named(value, &mut config.named_flags, PART)?,
                "eos_token" => config.eos_token = named(value, &mut config.named_flags, PART)?,
                "pad_token" => config.pad_token = named(value, &mut config.named_flags, PART)?,
                "unk_token" => config.unk_token = named(value, &mut config.named_flags, PART)?,
                _ if NAMED.contains(&key) => {
                    if let Some(token) = named(value, &mut config.named_flags, PART)? {
                        config.other_named_tokens.push((key.to_owned(), token));
                    }
                }
                "additional_special_tokens" | "extra_special_tokens" => {
                    let list = listed(value, key, &mut config.named_flags, PART)?;
                    config.other_named_tokens.extend(list);
                }
                "chat_template" => match value {
                    Value::String(text) => config.chat_template = Some(text.clone()),
                    Value::Null => {}
                    _ => config.chat_template_is_list = true,
                },
                "model_max_length" => {
                    config.model_max_length = match value {
                        Value::Number(number) => match number.as_u64() {
                            Some(length) => Some(length),
                            None if number.as_f64().is_some_and(|length| length >= 1e18) => None,
                            None => return Err(refused()),
                        },
                        Value::Null => None,
                        _ => return Err(refused()),
                    }
                }
                "tokenizer_class" => config.tokenizer_class = value.as_str().map(str::to_owned),
                "add_prefix_space" => match value {
                    Value::Bool(flag) => config.add_prefix_space = Some(*flag),
                    Value::Null => {}
                    _ => return Err(refused()),
                },
                "pretokenize_regex" => match value {
                    Value::String(pattern) => config.pretokenize_regex = Some(pattern.clone()),
                    _ => return Err(refused()),
                },
                "add_bos_token"
                | "add_eos_token"
                | "split_special_tokens"
                | "clean_up_tokenization_spaces"
                | "do_lower_case" => {
                    if !matches!(value, Value::Bool(false) | Value::Null) {
                        return Err(refused());
                    }
                }
                "errors" => {
                    if value.as_str() != Some("replace") {
                        return Err(refused());
                    }
                }
                _ if HARMLESS.contains(&key) => {}
                _ => return Err(unsupported(PART, format!("the key \"{}\"", shown(key)))),
            }
        }
        Ok(config)
    }
}

impl SpecialTokensMap {
    /// Reads a `special_tokens_map.json` from its bytes, under the bounds of `limits`.
    pub fn from_json(bytes: &[u8], limits: &HfLimits) -> Result<Self, TokenizerError> {
        const PART: &str = "special_tokens_map.json";
        let budget = Budget::new(limits);
        let value = read_document(bytes, &budget, Bounded(&budget))?;
        let object = value
            .as_object()
            .ok_or_else(|| TokenizerError::HfNotThisFormat {
                detail: format!("{PART} is not an object"),
            })?;
        let mut map = Self::default();
        for (key, value) in object {
            if NAMED.contains(&key.as_str()) {
                if let Some(token) = named(value, &mut map.named_flags, PART)? {
                    map.named_tokens.push((key.clone(), token));
                }
            } else if key == "additional_special_tokens" || key == "extra_special_tokens" {
                let list = listed(value, key, &mut map.named_flags, PART)?;
                map.named_tokens.extend(list);
            } else {
                return Err(unsupported(PART, format!("the key \"{}\"", shown(key))));
            }
        }
        Ok(map)
    }
}

/// A named token: `null`, a string, or an object with `content` and flags.
fn named(
    value: &Value,
    flags: &mut Vec<(String, [bool; 4])>,
    part: &str,
) -> Result<Option<String>, TokenizerError> {
    match value {
        Value::Null => Ok(None),
        Value::String(text) => Ok(Some(text.clone())),
        Value::Object(object) => {
            let content = object.get("content").and_then(Value::as_str);
            let flag = |key: &str| object.get(key).and_then(Value::as_bool).unwrap_or(false);
            let known = [
                "content",
                "single_word",
                "lstrip",
                "rstrip",
                "normalized",
                "special",
                "__type",
            ];
            match (
                content,
                object.keys().find(|key| !known.contains(&key.as_str())),
            ) {
                (Some(content), None) => {
                    flags.push((
                        content.to_owned(),
                        [
                            flag("single_word"),
                            flag("lstrip"),
                            flag("rstrip"),
                            flag("normalized"),
                        ],
                    ));
                    Ok(Some(content.to_owned()))
                }
                _ => Err(unsupported(
                    part,
                    format!("the token {}", shown(&value.to_string())),
                )),
            }
        }
        _ => Err(unsupported(
            part,
            format!("the token {}", shown(&value.to_string())),
        )),
    }
}

/// A list of named tokens, or a map from names to tokens.
fn listed(
    value: &Value,
    key: &str,
    flags: &mut Vec<(String, [bool; 4])>,
    part: &str,
) -> Result<Vec<(String, String)>, TokenizerError> {
    let mut tokens = Vec::new();
    match value {
        Value::Array(items) => {
            for item in items {
                tokens.extend(named(item, flags, part)?.map(|token| (key.to_owned(), token)));
            }
        }
        Value::Object(items) => {
            for (name, item) in items {
                tokens.extend(named(item, flags, part)?.map(|token| (name.clone(), token)));
            }
        }
        Value::Null => {}
        _ => {
            return Err(unsupported(
                part,
                format!("\"{key}\": {}", shown(&value.to_string())),
            ));
        }
    }
    Ok(tokens)
}

/// The top level of `tokenizer_config.json`: `added_tokens_decoder` is read entry by entry,
/// `chat_template` as a text of any length, everything else as bounded values.
struct ConfigTop<'b, 'l>(&'b Budget<'l>);

impl<'de> DeserializeSeed<'de> for ConfigTop<'_, '_> {
    type Value = (Vec<HfAddedToken>, Map<String, Value>);

    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<Self::Value, D::Error> {
        deserializer.deserialize_map(self)
    }
}

impl<'de> Visitor<'de> for ConfigTop<'_, '_> {
    type Value = (Vec<HfAddedToken>, Map<String, Value>);

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("the object of tokenizer_config.json")
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
        let budget = self.0;
        let mut added = Vec::new();
        let mut settings = Map::new();
        let mut seen = [false; 2];
        // A key is held to `max_pattern_bytes` before it is copied, as every other string
        // of the file outside the template.
        while let Some(key) = map.next_key_seed(BoundedKey(Bounded(budget)))? {
            if key == "added_tokens_decoder" {
                first_time(budget, &mut seen, 0, &["added_tokens_decoder"])?;
                added = map.next_value_seed(Decoder(budget))?;
            } else if key == "chat_template" {
                first_time(budget, &mut seen, 1, &["", "chat_template"])?;
                let value = map.next_value_seed(TemplateValue(budget))?;
                settings.insert(key, value);
            } else {
                if settings.contains_key(&key) {
                    let key = easylabs_ir::preview(&key);
                    return Err(budget.fail(TokenizerError::Read(
                        easylabs_ir::ReadError::DuplicateKey { key },
                    )));
                }
                let value = map.next_value_seed(Bounded(budget))?;
                settings.insert(key, value);
            }
        }
        Ok((added, settings))
    }
}

/// The value of `chat_template`: a text is taken whole (the file bound holds it); a list is
/// read as bounded values.
struct TemplateValue<'b, 'l>(&'b Budget<'l>);

impl<'de> DeserializeSeed<'de> for TemplateValue<'_, '_> {
    type Value = Value;

    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<Value, D::Error> {
        deserializer.deserialize_any(self)
    }
}

impl<'de> Visitor<'de> for TemplateValue<'_, '_> {
    type Value = Value;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("a chat template")
    }

    fn visit_str<E: de::Error>(self, text: &str) -> Result<Value, E> {
        Ok(Value::String(text.to_owned()))
    }

    fn visit_unit<E: de::Error>(self) -> Result<Value, E> {
        Ok(Value::Null)
    }

    fn visit_seq<A: de::SeqAccess<'de>>(self, seq: A) -> Result<Value, A::Error> {
        Bounded(self.0).visit_seq(seq)
    }

    fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<Value, A::Error> {
        Bounded(self.0).visit_map(map)
    }
}

/// `added_tokens_decoder`: a map from id (as text) to an added token without its id.
struct Decoder<'b, 'l>(&'b Budget<'l>);

impl<'de> DeserializeSeed<'de> for Decoder<'_, '_> {
    type Value = Vec<HfAddedToken>;

    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<Self::Value, D::Error> {
        deserializer.deserialize_map(self)
    }
}

impl<'de> Visitor<'de> for Decoder<'_, '_> {
    type Value = Vec<HfAddedToken>;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("a map from id to added token")
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
        let budget = self.0;
        let mut tokens: Vec<HfAddedToken> = Vec::new();
        let mut ids = std::collections::HashSet::new();
        while let Some(id) = map.next_key::<IdKey>()? {
            let limit = budget.limits.max_vocab_size;
            budget.count_entry("added_tokens_decoder", tokens.len() + 1, limit)?;
            let token = map.next_value_seed(Added {
                budget,
                part: "tokenizer_config.json",
                with_id: false,
            })?;
            if !ids.insert(id.0) {
                return Err(budget.fail(TokenizerError::HfIdConflict { id: id.0 }));
            }
            tokens.push(HfAddedToken { id: id.0, ..token });
        }
        Ok(tokens)
    }
}

/// A key of `added_tokens_decoder`: an id written as text.
struct IdKey(u32);

impl<'de> serde::Deserialize<'de> for IdKey {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct IdVisitor;
        impl Visitor<'_> for IdVisitor {
            type Value = IdKey;
            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("an id written as text")
            }
            fn visit_str<E: de::Error>(self, text: &str) -> Result<IdKey, E> {
                text.parse()
                    .map(IdKey)
                    .map_err(|_| E::custom(format!("\"{}\" is not an id", shown(text))))
            }
        }
        deserializer.deserialize_str(IdVisitor)
    }
}
