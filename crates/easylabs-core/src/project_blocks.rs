//! The blocks a project brings in its own files: `blocks/<id>.toml`, one formula each.
//!
//! A run copies the files of the blocks it uses into its folder and pins each copy by its
//! checksum in the manifest; the worker reads only the copies.

use crate::{CoreError, text::clean_text};
use easylabs_api::BlockKind;
use easylabs_ir::{BlockId, Limits, SCHEMA_VERSION, check_identifier, read_toml};
use serde::{Deserialize, Serialize};

/// The folder of a project that holds its blocks.
pub const BLOCKS_FOLDER: &str = "blocks";

/// The end of the name of a block file: `<id>.toml`.
pub const BLOCK_SUFFIX: &str = ".toml";

/// The kinds of block a formula can describe.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FormulaKind {
    /// A layer, for example an activation.
    Layer,
    /// A loss.
    Loss,
    /// A metric.
    Metric,
    /// A learning rate schedule.
    Schedule,
}

impl FormulaKind {
    /// The kind of block in the registry.
    pub fn block_kind(self) -> BlockKind {
        match self {
            Self::Layer => BlockKind::Layer,
            Self::Loss => BlockKind::Loss,
            Self::Metric => BlockKind::Metric,
            Self::Schedule => BlockKind::Schedule,
        }
    }
}

/// The content of a block file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BlockFile {
    /// The version of the format the file was written in.
    pub schema_version: u32,
    /// The id of the block; the file is called `<id>.toml`.
    pub id: BlockId,
    /// The kind of block the formula describes.
    pub kind: FormulaKind,
    /// A short name.
    pub title: String,
    /// One sentence about the block.
    pub summary: String,
    /// The formula.
    pub source: String,
}

impl BlockFile {
    /// Reads a block file from its text and checks it against `limits`.
    ///
    /// `file` is the path inside the project, for messages and for the rule that the file
    /// is named after the block.
    pub fn from_toml(text: &str, file: &str, limits: &Limits) -> Result<Self, CoreError> {
        let refused = |reason: String| CoreError::BlockFile {
            file: file.to_owned(),
            reason: clean_text(&reason, false, limits.graph.max_text_bytes),
            node: None,
        };
        let block: Self = read_toml(text).map_err(refused)?;
        if block.schema_version != SCHEMA_VERSION {
            return Err(refused(format!(
                "it states schema version {}, this build reads version {SCHEMA_VERSION}",
                block.schema_version
            )));
        }
        check_identifier(block.id.as_str(), limits.graph.max_identifier_bytes)
            .map_err(|fault| refused(format!("the id is not an identifier: {fault}")))?;
        let expected = format!("{BLOCKS_FOLDER}/{}{BLOCK_SUFFIX}", block.id.as_str());
        if !file.ends_with(&format!("/{}{BLOCK_SUFFIX}", block.id.as_str())) {
            return Err(refused(format!(
                "the file of the block \"{}\" has to be called {expected}",
                block.id.as_str()
            )));
        }
        for (field, value) in [("title", &block.title), ("summary", &block.summary)] {
            if value.trim().is_empty() {
                return Err(refused(format!("the {field} is empty")));
            }
            if value.len() > limits.graph.max_text_bytes {
                return Err(refused(format!(
                    "the {field} has {} bytes, the limit is {}",
                    value.len(),
                    limits.graph.max_text_bytes
                )));
            }
            if value.chars().any(crate::text::hides) {
                return Err(refused(format!(
                    "the {field} contains a control character or one that hides text or turns \
                     it around"
                )));
            }
        }
        if block.source.len() > limits.formula.max_source_bytes {
            return Err(refused(format!(
                "the formula has {} bytes, the limit is {}",
                block.source.len(),
                limits.formula.max_source_bytes
            )));
        }
        Ok(block)
    }
}

/// The path inside the project of the file of the block `id`.
pub fn block_file_path(id: &BlockId) -> String {
    format!("{BLOCKS_FOLDER}/{}{BLOCK_SUFFIX}", id.as_str())
}

#[cfg(test)]
mod tests {
    use super::BlockFile;
    use easylabs_ir::{Hardware, SafetyProfile};

    fn refused(text: &str) -> String {
        let limits = SafetyProfile::Learning.limits(&Hardware { memory_mib: 16_384 });
        let error = BlockFile::from_toml(text, "blocks/my.block.toml", &limits)
            .expect_err("the file has to be refused");
        assert_eq!(error.code(), "EL-CORE-021");
        error.to_string()
    }

    /// The names in the tables multiply: a kilobyte gives more levels than the stack holds.
    #[test]
    fn a_block_file_nested_too_deeply_is_refused_before_it_is_read() {
        let name = vec!["a"; 20].join(".");
        let message = refused(&format!(
            "schema_version = 1\nz = {}1{}",
            format!("{{{name} = ").repeat(70),
            "}".repeat(70)
        ));
        assert!(message.contains("line 2"), "{message}");
    }

    /// The message of the TOML library repeats the line before it says what is wrong with it.
    #[test]
    fn a_long_line_does_not_hide_what_is_wrong_with_it() {
        let message = refused(&format!("schema_version = \"{}\"", "x".repeat(50_000)));
        assert!(message.contains("line 1, column 18: "), "{message}");
        assert!(message.contains("expected"), "{message}");
        assert!(message.len() < 1_000, "{message}");
    }
}
