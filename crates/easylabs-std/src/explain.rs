//! What every built-in block does, for beginners and for the advanced, as data in English
//! and German.

use crate::StdError;
use easylabs_ir::{DType, Language, ParamValue, SCHEMA_VERSION};
use serde::{Deserialize, Serialize};

/// The texts of all blocks in one language, as `texts/blocks.<language>.json` holds them.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BlockTexts {
    /// The version of the format the file was written in.
    pub schema_version: u32,
    /// The language of every text in the file.
    pub language: Language,
    /// One entry per block, ordered by id.
    pub blocks: Vec<BlockText>,
}

/// What one block does.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BlockText {
    /// The id of the block, for example `std.linear`.
    pub id: String,
    /// The kind of block, as the registry names it: `layer`, `loss`, `optimizer`,
    /// `schedule`.
    pub kind: String,
    /// A short name for people.
    pub title: String,
    /// One sentence for a beginner.
    pub beginner: String,
    /// A paragraph for the advanced: how it computes and where it is used.
    pub advanced: String,
    /// What the block computes, written as a formula.
    pub formula: String,
    /// What the block receives. For a layer these are its inputs; for a loss, an optimizer
    /// or a schedule, what its kind is handed by the engine.
    pub inputs: Vec<PortText>,
    /// What the block gives out.
    pub outputs: Vec<PortText>,
    /// Every parameter, in the order of the block's description.
    pub params: Vec<ParamText>,
    /// Mistakes that are often made with the block, one per entry.
    pub mistakes: Vec<String>,
}

/// One tensor a block receives or gives out.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PortText {
    /// The name of the port, or of what the kind of block receives.
    pub name: String,
    /// The type of the elements.
    pub dtype: DType,
    /// The usual shape, written with names for the axes, for example `[batch, seq, width]`.
    /// A block may take other shapes as well; the text says so where it matters.
    pub shape: String,
    /// What the tensor holds.
    pub text: String,
}

/// One parameter of a block.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ParamText {
    /// The name of the parameter.
    pub name: String,
    /// What it does.
    pub text: String,
    /// Which values are usual, and why.
    pub typical: String,
    /// Usual values, each of which the block accepts.
    pub typical_values: Vec<ParamValue>,
}

impl BlockTexts {
    /// Reads the texts of one language from the bytes of their file and checks that they
    /// are of this version and of `language`.
    pub(crate) fn read((path, bytes): (&str, &[u8]), language: Language) -> Result<Self, StdError> {
        let texts: Self =
            serde_json::from_slice(bytes).map_err(|error| StdError::built_in(path, error))?;
        if texts.schema_version != SCHEMA_VERSION {
            return Err(StdError::built_in(
                path,
                format!("it has the schema version {}", texts.schema_version),
            ));
        }
        if texts.language != language {
            return Err(StdError::built_in(path, "it is in another language"));
        }
        Ok(texts)
    }

    /// The text of the block `id`.
    pub fn block(&self, id: &str) -> Option<&BlockText> {
        self.blocks.iter().find(|block| block.id == id)
    }
}

impl BlockText {
    /// The text of the parameter `name`.
    pub fn param(&self, name: &str) -> Option<&ParamText> {
        self.params.iter().find(|param| param.name == name)
    }
}
