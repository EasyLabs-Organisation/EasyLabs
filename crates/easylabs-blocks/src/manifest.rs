//! The description file of a block of a project: `blocks/<id>.block.json`.

use crate::BlocksError;
use easylabs_api::{BlockKind, CheckCase, ExampleInput, InputSource, ParamKind, ParamSpec};
use easylabs_ir::{BlockId, ParamValue, SCHEMA_VERSION, TensorType};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// The folder of a project that holds its blocks.
pub const BLOCKS_FOLDER: &str = "blocks";

/// The end of the name of every description file: `<id>.block.json`.
pub const MANIFEST_SUFFIX: &str = ".block.json";

/// The language the source of a block is written in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SourceLanguage {
    /// The formula language of `easylabs-formula`.
    Formula,
    /// A Rhai script for `easylabs-script`.
    Script,
}

impl SourceLanguage {
    /// The extension a new source file of this language gets.
    pub fn extension(self) -> &'static str {
        match self {
            Self::Formula => "formula",
            Self::Script => "rhai",
        }
    }
}

/// Where the source of a block is and what it has to hash to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SourceRef {
    /// The language of the source.
    pub language: SourceLanguage,
    /// The name of the source file inside the folder `blocks`; a plain file name, no path.
    pub file: String,
    /// The SHA-256 of the source file as 64 lower-case hex digits.
    pub sha256: String,
}

/// The range a number parameter has to stay in, both ends included.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RangeFile {
    /// The smallest allowed value.
    pub min: f64,
    /// The largest allowed value.
    pub max: f64,
}

/// One parameter of a block.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ParamFile {
    /// The name under which a graph or recipe states the value.
    pub name: String,
    /// The kind of value: `int`, `float`, `bool` or `text`.
    #[serde(with = "names::param_kind")]
    pub kind: ParamKind,
    /// The value for uses that state none; without one the value has to be stated.
    pub default: Option<ParamValue>,
    /// The range of a number, if it has one. A use outside it is refused.
    pub range: Option<RangeFile>,
    /// What the parameter does, in one sentence.
    pub summary: String,
    /// Whether a form shows it only under "Advanced".
    pub advanced: bool,
}

impl From<&ParamSpec> for ParamFile {
    fn from(spec: &ParamSpec) -> Self {
        Self {
            name: spec.name.clone(),
            kind: spec.kind,
            default: spec.default.clone(),
            range: None,
            summary: spec.summary.clone(),
            advanced: spec.advanced,
        }
    }
}

impl ParamFile {
    /// The parameter as the registry describes it; the range is checked by the factory.
    pub fn to_spec(&self) -> ParamSpec {
        ParamSpec {
            name: self.name.clone(),
            kind: self.kind,
            default: self.default.clone(),
            summary: self.summary.clone(),
            advanced: self.advanced,
        }
    }
}

/// One input of a layer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InputFile {
    /// The name under which a graph wires the input.
    pub name: String,
    /// One sentence for the editor.
    pub summary: String,
    /// `node` for an input wired to another node, `batch` for one fed from the batch.
    #[serde(with = "names::input_source")]
    pub from: InputSource,
}

/// One output of a layer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OutputFile {
    /// The name other nodes read from.
    pub name: String,
    /// One sentence for the editor.
    pub summary: String,
}

/// One tensor of the example.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExampleTensorFile {
    /// The type, for example `{"dtype": "f32", "shape": ["batch", 4]}`.
    #[serde(rename = "type")]
    pub tensor_type: TensorType,
    /// The smallest probe value.
    pub low: f32,
    /// The bound above every probe value.
    pub high: f32,
}

/// The example use the acceptance check runs, as
/// [`CheckCase`](easylabs_api::CheckCase) describes it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExampleFile {
    /// Parameter values; defaults apply to the rest.
    pub params: BTreeMap<String, ParamValue>,
    /// The tensors, by name.
    pub inputs: BTreeMap<String, ExampleTensorFile>,
    /// The value of every named length.
    pub sizes: BTreeMap<String, usize>,
    /// How many steps an optimizer or schedule runs.
    pub steps: u64,
    /// The learning rate an optimizer is called with.
    pub learning_rate: f32,
}

impl From<&CheckCase> for ExampleFile {
    fn from(case: &CheckCase) -> Self {
        Self {
            params: case.params.clone(),
            inputs: case
                .inputs
                .iter()
                .map(|(name, input)| {
                    let tensor = ExampleTensorFile {
                        tensor_type: input.tensor_type.clone(),
                        low: input.low,
                        high: input.high,
                    };
                    (name.clone(), tensor)
                })
                .collect(),
            sizes: case.sizes.clone(),
            steps: case.steps,
            learning_rate: case.learning_rate,
        }
    }
}

impl ExampleFile {
    /// The example as the acceptance check takes it.
    pub fn to_case(&self) -> CheckCase {
        CheckCase {
            params: self.params.clone(),
            inputs: self
                .inputs
                .iter()
                .map(|(name, tensor)| {
                    let input = ExampleInput {
                        tensor_type: tensor.tensor_type.clone(),
                        low: tensor.low,
                        high: tensor.high,
                    };
                    (name.clone(), input)
                })
                .collect(),
            sizes: self.sizes.clone(),
            steps: self.steps,
            learning_rate: self.learning_rate,
        }
    }
}

/// How a block came from another one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum OriginKind {
    /// A copy of the source of a formula or script block.
    Variant,
    /// A script made once from a formula.
    Converted,
    /// A copy of the script that behaves like a native block.
    Replica,
}

/// Where a block came from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OriginFile {
    /// The block it came from.
    pub block: BlockId,
    /// Which version of that block: the version of EasyLabs for a block that ships with
    /// it, `project` for a block of the same project.
    pub version: String,
    /// How it came from that block.
    pub how: OriginKind,
    /// The SHA-256 of the source of the original: of its formula or script, or of the
    /// replica script for a native block.
    pub sha256: String,
    /// The copy of the starting point inside the folder `blocks`, which comparing and
    /// resetting use; it is never changed.
    pub start_file: String,
    /// The SHA-256 of that copy. It is the same as [`OriginFile::sha256`] unless the block
    /// was converted, because a copy starts as the source of its original.
    pub start_sha256: String,
}

/// The description of a block of a project.
///
/// It is read strictly: an unknown field, a missing field and a key written twice are
/// refused, as is a newer schema version.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BlockManifest {
    /// The version of the format, [`easylabs_ir::SCHEMA_VERSION`] when written.
    pub schema_version: u32,
    /// The id; the file is called `<id>.block.json`.
    pub id: BlockId,
    /// The kind: `layer`, `loss`, `optimizer`, `schedule`, `sampler` or `metric`.
    #[serde(with = "names::block_kind")]
    pub kind: BlockKind,
    /// A short name for people.
    pub title: String,
    /// What the block does, in everyday language.
    pub summary: String,
    /// The source.
    pub source: SourceRef,
    /// The parameters, in the order a form shows them.
    pub params: Vec<ParamFile>,
    /// The inputs of a layer; empty for every other kind.
    pub inputs: Vec<InputFile>,
    /// The outputs of a layer; empty for every other kind.
    pub outputs: Vec<OutputFile>,
    /// The example of the acceptance check. A formula without one uses the example of the
    /// formula language; a script needs one.
    pub example: Option<ExampleFile>,
    /// The block this one came from, if any.
    pub origin: Option<OriginFile>,
}

impl BlockManifest {
    /// The name of the description file of the block `id`.
    pub fn file_name(id: &BlockId) -> String {
        format!("{id}{MANIFEST_SUFFIX}")
    }

    /// Reads a description from the bytes of the file `file` (relative to the project
    /// folder, for messages). Values are not checked; see [`BlockManifest::check`].
    pub fn from_json(bytes: &[u8], file: &str) -> Result<Self, BlocksError> {
        let refused = |line, column, detail: String| BlocksError::Manifest {
            file: file.to_owned(),
            line,
            column,
            detail,
        };
        let value = easylabs_ir::parse(bytes).map_err(|error| {
            let (line, column) = syntax_position(bytes);
            refused(line, column, format!("{} {error}", error.code()))
        })?;
        let version =
            easylabs_ir::stated_version(&value).map_err(|error| BlocksError::Version {
                file: file.to_owned(),
                detail: format!("{} {error}", error.code()),
            })?;
        if version == SCHEMA_VERSION {
            return serde_json::from_slice(bytes).map_err(|error| {
                let (line, column) = (number(error.line()), number(error.column()));
                refused(line, column, error.to_string())
            });
        }
        let current =
            easylabs_ir::migrate(value, version).map_err(|error| BlocksError::Version {
                file: file.to_owned(),
                detail: format!("{} {error}", error.code()),
            })?;
        serde_json::from_value(current).map_err(|error| refused(None, None, error.to_string()))
    }

    /// The description as the bytes of a file: indented JSON with a final line break.
    pub fn to_json(&self) -> Result<Vec<u8>, BlocksError> {
        let mut bytes = serde_json::to_vec_pretty(self).map_err(|error| BlocksError::Invalid {
            file: Self::file_name(&self.id),
            field: "(whole file)".to_owned(),
            reason: format!("it cannot be written: {error}"),
        })?;
        bytes.push(b'\n');
        Ok(bytes)
    }
}

/// A line or column of the JSON reader, or `None` for 0 (unknown).
fn number(value: usize) -> Option<u32> {
    u32::try_from(value).ok().filter(|value| *value > 0)
}

/// The position of the first syntax fault in `bytes`, as the JSON reader sees it.
fn syntax_position(bytes: &[u8]) -> (Option<u32>, Option<u32>) {
    match serde_json::from_slice::<serde::de::IgnoredAny>(bytes) {
        Err(error) => (number(error.line()), number(error.column())),
        Ok(_) => (None, None),
    }
}

/// The names of enums of `easylabs-api` in files.
mod names {
    /// Defines a module for `#[serde(with)]` that writes an enum as one of fixed names.
    macro_rules! named {
        ($module:ident, $type:ty, $what:literal, [$($variant:path => $name:literal),* $(,)?]) => {
            pub(super) mod $module {
                use serde::{Deserialize, Deserializer, Serializer, de::Error};

                pub fn serialize<S: Serializer>(value: &$type, serializer: S) -> Result<S::Ok, S::Error> {
                    #[allow(unreachable_patterns)]
                    let name = match value {
                        $($variant => $name,)*
                        _ => return Err(serde::ser::Error::custom(concat!("this ", $what, " cannot be written to a file"))),
                    };
                    serializer.serialize_str(name)
                }

                pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<$type, D::Error> {
                    let name = String::deserialize(deserializer)?;
                    match name.as_str() {
                        $($name => Ok($variant),)*
                        _ => Err(D::Error::custom(format!(
                            concat!("unknown ", $what, " {:?}, expected one of: ", $($name, " "),*),
                            name
                        ))),
                    }
                }
            }
        };
    }

    named!(block_kind, easylabs_api::BlockKind, "kind of block", [
        easylabs_api::BlockKind::Layer => "layer",
        easylabs_api::BlockKind::Loss => "loss",
        easylabs_api::BlockKind::Optimizer => "optimizer",
        easylabs_api::BlockKind::Schedule => "schedule",
        easylabs_api::BlockKind::Sampler => "sampler",
        easylabs_api::BlockKind::Metric => "metric",
    ]);

    named!(param_kind, easylabs_api::ParamKind, "kind of parameter", [
        easylabs_api::ParamKind::Int => "int",
        easylabs_api::ParamKind::Float => "float",
        easylabs_api::ParamKind::Bool => "bool",
        easylabs_api::ParamKind::Text => "text",
    ]);

    named!(input_source, easylabs_api::InputSource, "input source", [
        easylabs_api::InputSource::Node => "node",
        easylabs_api::InputSource::Batch => "batch",
    ]);
}
