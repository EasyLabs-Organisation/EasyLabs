//! The files a run writes beside its checkpoints.

use crate::{FileKind, FormatError, Limits, checks::Checker};
use serde::{Deserialize, Serialize};

/// What a file of a run beside its checkpoints holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunFileKind {
    /// The trained adapter (LoRA) alone, without the frozen model.
    Adapter,
    /// The log-probabilities of the frozen reference of a run on preference pairs (DPO).
    PreferenceReference,
    /// The weights of the model with its adapter added in.
    MergedWeights,
}

/// One file of a run beside its checkpoints, as the manifest records it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RunFileRecord {
    /// What the file holds.
    pub kind: RunFileKind,
    /// The path of the file inside the run folder, written with `/`.
    pub file: String,
    /// The SHA-256 checksum of the file as 64 lower-case hex digits.
    pub sha256: String,
    /// The size of the file in bytes.
    pub bytes: u64,
}

impl RunFileRecord {
    /// Checks the form of the record: a path that stays inside the run folder as text, a
    /// checksum, and a size of at most `limits.files.max_streamed_bytes`.
    pub fn check(&self, file: FileKind, field: &str, limits: &Limits) -> Result<(), FormatError> {
        let checker = Checker::new(file);
        checker.relative_path(
            &format!("{field}.file"),
            &self.file,
            limits.graph.max_text_bytes,
        )?;
        checker.sha256(&format!("{field}.sha256"), &self.sha256)?;
        checker.at_most(
            &format!("{field}.bytes"),
            self.bytes,
            limits.files.max_streamed_bytes,
        )
    }
}
