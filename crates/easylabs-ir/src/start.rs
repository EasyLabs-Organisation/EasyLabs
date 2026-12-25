//! The weights a run starts from: a checkpoint of another run, or a model of the project.
//!
//! A recipe without a start trains from random numbers. An adapter and training on
//! preference pairs change a model that exists, so they need a start.

use crate::{FileKind, FormatError, GraphLimits, checks::Checker};
use serde::{Deserialize, Serialize};

/// Where the weights of a run come from before its first step.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "from", rename_all = "snake_case", deny_unknown_fields)]
pub enum StartWeights {
    /// A checkpoint of another run of the same project.
    Run {
        /// The name of the run.
        run: String,
        /// The step of the checkpoint, at least 1. Without it the last checkpoint of the
        /// run is meant; the manifest of the new run records which one that was.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        step: Option<u64>,
    },
    /// A model listed in `models.lock.toml`.
    Model {
        /// The name of the model in the list.
        name: String,
    },
}

impl StartWeights {
    /// Checks the form of the start: the name of a run or a model is one a folder can
    /// have, and a step is at least 1, because no checkpoint holds less. Whether the run,
    /// its checkpoint or the model exists is known to the core.
    pub fn check(
        &self,
        file: FileKind,
        field: &str,
        limits: &GraphLimits,
    ) -> Result<(), FormatError> {
        let checker = Checker::new(file);
        let names = limits.max_identifier_bytes;
        match self {
            Self::Run { run, step } => {
                checker.file_identifier(&format!("{field}.run"), run, names)?;
                if *step == Some(0) {
                    return Err(
                        checker.invalid(&format!("{field}.step"), "it is 0, at least 1 is needed")
                    );
                }
                Ok(())
            }
            Self::Model { name } => checker.file_identifier(&format!("{field}.name"), name, names),
        }
    }
}

/// What a run started from, as its manifest records it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StartRecord {
    /// Where the weights came from. For a checkpoint of another run the step is always
    /// stated, also when the recipe left it to "the last one".
    pub source: StartWeights,
    /// The SHA-256 checksum of the file the weights were read from, as 64 lower-case hex
    /// digits.
    pub sha256: String,
}

impl StartRecord {
    /// Checks the form of the record, see [`StartWeights::check`], and that it states the
    /// step of a checkpoint.
    pub fn check(
        &self,
        file: FileKind,
        field: &str,
        limits: &GraphLimits,
    ) -> Result<(), FormatError> {
        let checker = Checker::new(file);
        let source = format!("{field}.source");
        self.source.check(file, &source, limits)?;
        if matches!(self.source, StartWeights::Run { step: None, .. }) {
            return Err(checker.invalid(
                &format!("{source}.step"),
                "it is missing; a record states which checkpoint was read",
            ));
        }
        checker.sha256(&format!("{field}.sha256"), &self.sha256)
    }
}
