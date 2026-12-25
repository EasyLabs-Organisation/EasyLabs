//! The value rules of a description, checked after it was read.

use crate::{
    BlockLimits, BlockManifest, BlocksError, ExampleFile, OriginKind, ParamFile, SourceLanguage,
    example::{UsedExample, used_example},
    names,
    paths::check_file_name,
    text::is_deceptive,
};
use easylabs_api::{BlockKind, ParamKind};
use easylabs_ir::{BlockId, Dim, ParamValue, check_identifier};
use std::{collections::BTreeSet, fmt};

/// Checks values of one description and words the refusals for it.
pub(crate) struct Rules<'a> {
    /// The description file, for messages.
    pub file: &'a str,
    /// The bounds.
    pub limits: &'a BlockLimits,
}

impl Rules<'_> {
    /// The refusal of the value in `field`.
    pub fn invalid(&self, field: &str, reason: impl fmt::Display) -> BlocksError {
        BlocksError::Invalid {
            file: self.file.to_owned(),
            field: field.to_owned(),
            reason: reason.to_string(),
        }
    }

    /// Checks a name under the rule of [`check_identifier`].
    pub fn identifier(&self, field: &str, name: &str) -> Result<(), BlocksError> {
        check_identifier(name, self.limits.max_identifier_bytes).map_err(|fault| {
            self.invalid(field, format!("\"{name}\" is not an identifier: {fault}"))
        })
    }

    /// Checks a text for people: not empty, not too long, no character that changes or
    /// hides how it is shown ([`crate::text`]).
    pub fn text(&self, field: &str, text: &str) -> Result<(), BlocksError> {
        if text.trim().is_empty() {
            return Err(self.invalid(field, "it is empty"));
        }
        if text.len() > self.limits.max_text_bytes {
            let reason = format!(
                "it is {} bytes long, the limit is {}",
                text.len(),
                self.limits.max_text_bytes
            );
            return Err(self.invalid(field, reason));
        }
        if text.chars().any(is_deceptive) {
            return Err(self.invalid(
                field,
                "it contains a character that changes or hides how text is shown, such as a \
                 control character, a direction mark or an invisible space",
            ));
        }
        Ok(())
    }

    /// Checks a SHA-256 checksum: 64 lower-case hex digits.
    pub fn sha256(&self, field: &str, value: &str) -> Result<(), BlocksError> {
        let hex = |byte: u8| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte);
        if value.len() == 64 && value.bytes().all(hex) {
            Ok(())
        } else {
            Err(self.invalid(
                field,
                "it is not a SHA-256 checksum of 64 lower-case hex digits",
            ))
        }
    }

    /// Checks the name of a file of the folder `blocks`.
    pub fn file_name(&self, name: &str) -> Result<(), BlocksError> {
        check_file_name(name, self.limits.max_identifier_bytes).map_err(|reason| {
            BlocksError::OutsideProject {
                file: self.file.to_owned(),
                path: name.to_owned(),
                reason,
            }
        })
    }

    /// Refuses a file name other than `expected`, the name the file of this kind has for
    /// the block `id`: a file belongs to the block its name says, and to no other.
    pub fn owned(
        &self,
        field: &str,
        name: &str,
        expected: &str,
        id: &BlockId,
    ) -> Result<(), BlocksError> {
        if name == expected {
            return Ok(());
        }
        Err(self.invalid(
            field,
            format!(
                "it is \"{name}\"; this file of the block \"{id}\" is called \"{expected}\", so \
                 that no file belongs to two blocks"
            ),
        ))
    }

    /// Refuses a list longer than `limit` or with a name twice.
    pub fn names<'n>(
        &self,
        field: &str,
        names: impl Iterator<Item = &'n str>,
        limit: usize,
    ) -> Result<(), BlocksError> {
        let mut seen = BTreeSet::new();
        for (index, name) in names.enumerate() {
            if index >= limit {
                return Err(self.invalid(field, format!("it has more than {limit} entries")));
            }
            self.identifier(&format!("{field}[{index}].name"), name)?;
            if !seen.insert(name) {
                return Err(self.invalid(field, format!("the name \"{name}\" is listed twice")));
            }
        }
        Ok(())
    }
}

/// Checks the values of `manifest`, read from `file`, whose name says it describes the
/// block `expected_id`.
pub(crate) fn check_manifest(
    manifest: &BlockManifest,
    file: &str,
    expected_id: Option<&str>,
    limits: &BlockLimits,
) -> Result<(), BlocksError> {
    let rules = Rules { file, limits };
    rules.identifier("id", manifest.id.as_str())?;
    if let Some(expected) = expected_id
        && manifest.id.as_str() != expected
    {
        return Err(rules.invalid(
            "id",
            format!(
                "it is \"{}\", but the file is called \"{expected}\"; a description is called \
                 after the id of its block",
                manifest.id
            ),
        ));
    }
    rules.text("title", &manifest.title)?;
    rules.text("summary", &manifest.summary)?;
    rules.file_name(&manifest.source.file)?;
    rules.owned(
        "source.file",
        &manifest.source.file,
        &names::source(&manifest.id, manifest.source.language),
        &manifest.id,
    )?;
    rules.sha256("source.sha256", &manifest.source.sha256)?;
    rules.names(
        "params",
        manifest.params.iter().map(|param| param.name.as_str()),
        limits.max_params,
    )?;
    for (index, param) in manifest.params.iter().enumerate() {
        check_param(&rules, &format!("params[{index}]"), param)?;
    }
    check_ports(&rules, manifest)?;
    if manifest.example.is_none() && manifest.source.language == SourceLanguage::Script {
        return Err(rules.invalid(
            "example",
            "a script block needs an example for its acceptance check",
        ));
    }
    // The example the check runs, stated or that of the formula language, meets the same
    // rules and limits in the same place.
    if let Some(used) = used_example(manifest) {
        check_example(&rules, manifest, &used)?;
    }
    if let Some(origin) = &manifest.origin {
        rules.identifier("origin.block", origin.block.as_str())?;
        rules.text("origin.version", &origin.version)?;
        rules.sha256("origin.sha256", &origin.sha256)?;
        rules.file_name(&origin.start_file)?;
        rules.owned(
            "origin.start_file",
            &origin.start_file,
            &names::start(&manifest.id, manifest.source.language),
            &manifest.id,
        )?;
        rules.sha256("origin.start_sha256", &origin.start_sha256)?;
        // A copy starts as the source of its original, so both sums are of the same text;
        // only a script made from a formula starts as another text than its original.
        if origin.how != OriginKind::Converted && origin.start_sha256 != origin.sha256 {
            return Err(rules.invalid(
                "origin.start_sha256",
                "it is not the checksum of the original in \"origin.sha256\", so the copy of \
                 the starting point is not the source the block is said to come from",
            ));
        }
    }
    Ok(())
}

/// Checks one parameter.
fn check_param(rules: &Rules<'_>, field: &str, param: &ParamFile) -> Result<(), BlocksError> {
    rules.text(&format!("{field}.summary"), &param.summary)?;
    if let Some(range) = &param.range {
        let numeric = matches!(param.kind, ParamKind::Int | ParamKind::Float);
        if !numeric {
            return Err(rules.invalid(&format!("{field}.range"), "only a number has a range"));
        }
        if !(range.min.is_finite() && range.max.is_finite() && range.min <= range.max) {
            return Err(rules.invalid(
                &format!("{field}.range"),
                "it needs two finite numbers with min not above max",
            ));
        }
    }
    if let Some(default) = &param.default {
        let Some(value) = param.kind.convert(default) else {
            return Err(rules.invalid(
                &format!("{field}.default"),
                format!(
                    "it is a {}, the parameter is a {}",
                    default.kind(),
                    param.kind
                ),
            ));
        };
        if let Some(reason) = outside_range(param, &value) {
            return Err(rules.invalid(&format!("{field}.default"), reason));
        }
    }
    Ok(())
}

/// Why `value` is outside the range of `param`, if it is.
pub(crate) fn outside_range(param: &ParamFile, value: &ParamValue) -> Option<String> {
    let range = param.range?;
    let number = match value {
        ParamValue::Int(whole) => *whole as f64,
        ParamValue::Float(number) => *number,
        _ => return None,
    };
    (!(range.min..=range.max).contains(&number)).then(|| {
        format!(
            "is {number}, outside the range from {} to {} of the parameter \"{}\"",
            range.min, range.max, param.name
        )
    })
}

/// Checks the ports: only a layer has them, and a layer has an output.
fn check_ports(rules: &Rules<'_>, manifest: &BlockManifest) -> Result<(), BlocksError> {
    let limit = rules.limits.max_ports;
    rules.names(
        "inputs",
        manifest.inputs.iter().map(|input| input.name.as_str()),
        limit,
    )?;
    rules.names(
        "outputs",
        manifest.outputs.iter().map(|output| output.name.as_str()),
        limit,
    )?;
    for (index, input) in manifest.inputs.iter().enumerate() {
        rules.text(&format!("inputs[{index}].summary"), &input.summary)?;
    }
    for (index, output) in manifest.outputs.iter().enumerate() {
        rules.text(&format!("outputs[{index}].summary"), &output.summary)?;
    }
    let has_ports = !manifest.inputs.is_empty() || !manifest.outputs.is_empty();
    match manifest.kind {
        BlockKind::Layer
            if manifest.outputs.is_empty()
                && manifest.source.language == SourceLanguage::Script =>
        {
            Err(rules.invalid("outputs", "a layer needs at least one output"))
        }
        BlockKind::Layer => Ok(()),
        kind if has_ports => Err(rules.invalid(
            "inputs",
            format!("a block of the kind \"{kind}\" has no ports; only a layer lists them"),
        )),
        _ => Ok(()),
    }
}

/// Checks the names and numbers of the example a block runs ([`used_example`]): the same
/// rules and limits for an example the description states and for the example of the
/// formula language. Only the wording differs: a refusal of the second says where the
/// example comes from, since the description holds no field of it.
fn check_example(
    rules: &Rules<'_>,
    manifest: &BlockManifest,
    used: &UsedExample,
) -> Result<(), BlocksError> {
    let example = &used.example;
    let refuse = |field: &str, reason: String| {
        if used.stated {
            rules.invalid(field, reason)
        } else {
            rules.invalid(
                "example",
                format!(
                    "the description states no example, so the check runs the example of the \
                     formula language, and its {field} breaks a rule: {reason}"
                ),
            )
        }
    };
    let identifier = |field: &str, name: &str| match rules.identifier(field, name) {
        Err(BlocksError::Invalid { reason, .. }) => Err(refuse(field, reason)),
        checked => checked,
    };
    for (name, value) in &example.params {
        identifier("example.params", name)?;
        if let Some(param) = manifest.params.iter().find(|param| &param.name == name)
            && let Some(reason) = outside_range(param, value)
        {
            return Err(refuse(&format!("example.params.{name}"), reason));
        }
    }
    for (name, tensor) in &example.inputs {
        identifier("example.inputs", name)?;
        if !(tensor.low.is_finite() && tensor.high.is_finite() && tensor.low < tensor.high) {
            return Err(refuse(
                &format!("example.inputs.{name}"),
                "low and high have to be finite, with low below high".to_owned(),
            ));
        }
    }
    for name in example.sizes.keys() {
        identifier("example.sizes", name)?;
    }
    if !example.learning_rate.is_finite() {
        return Err(refuse(
            "example.learning_rate",
            "it is not a finite number".to_owned(),
        ));
    }
    let limits = rules.limits;
    if example.steps > limits.max_check_steps {
        return Err(refuse(
            "example.steps",
            format!(
                "it asks for {} steps, the limit is {}",
                example.steps, limits.max_check_steps
            ),
        ));
    }
    let values = example_values(example);
    if values > limits.max_check_values {
        return Err(refuse(
            "example.inputs",
            format!(
                "its tensors hold {values} values together, the limit is {}",
                limits.max_check_values
            ),
        ));
    }
    Ok(())
}

/// The values the tensors of `example` hold together, every named length resolved by its
/// sizes; a length it does not name counts as 1 (the check refuses such an example).
pub(crate) fn example_values(example: &ExampleFile) -> u64 {
    example
        .inputs
        .values()
        .map(|tensor| {
            tensor
                .tensor_type
                .shape
                .iter()
                .map(|dim| match dim {
                    Dim::Fixed(length) => *length,
                    Dim::Symbol(name) => example.sizes.get(name).copied().unwrap_or(1),
                })
                .fold(1u64, |values, length| {
                    values.saturating_mul(u64::try_from(length).unwrap_or(u64::MAX))
                })
        })
        .fold(0u64, u64::saturating_add)
}
