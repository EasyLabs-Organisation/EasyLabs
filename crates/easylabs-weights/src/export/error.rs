//! Why a model was not exported, or an export not read back.

use crate::WeightsError;
use easylabs_ir::{GraphError, ReadError, VerifyError, WriteError};

/// Why a model was not exported, or an export not read back. Each kind has a stable code
/// `EL-WEIGHTS-<NNN>`; an error of another crate keeps its own code.
///
/// A message names the export folder as the caller wrote it (`shown`) and the files in it by
/// their names, never the folders of the machine.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ExportError {
    /// Something already has the name of the export folder: a file, or a folder that is not
    /// empty. An export never replaces or adds to anything.
    #[error(
        "\"{shown}\" already exists and is not an empty folder; an export never replaces anything"
    )]
    TargetExists {
        /// The export folder as the caller wrote it.
        shown: String,
    },
    /// The path of the export folder breaks a rule: it holds `..`, the name of a Windows
    /// device or a name Windows does not allow, or it names no folder.
    #[error("\"{shown}\" cannot be the folder of an export: {reason}")]
    TargetName {
        /// The export folder as the caller wrote it.
        shown: String,
        /// The rule that is broken.
        reason: String,
    },
    /// The export folder is a symbolic link or a junction.
    #[error("\"{shown}\" is a symbolic link or junction; an export does not follow links")]
    TargetLink {
        /// The export folder as the caller wrote it.
        shown: String,
    },
    /// The export folder lies inside the project folder.
    #[error("\"{shown}\" lies inside the project folder; an export goes to a folder outside it")]
    TargetInProject {
        /// The export folder as the caller wrote it.
        shown: String,
    },
    /// The export folder lies inside the folder of the settings of EasyLabs.
    #[error("\"{shown}\" lies inside the folder of the settings of EasyLabs")]
    TargetInSettings {
        /// The export folder as the caller wrote it.
        shown: String,
    },
    /// The folder that is to hold the export folder does not exist or cannot be resolved.
    #[error("the folder that is to hold \"{shown}\" cannot be used: {detail}")]
    TargetParent {
        /// The export folder as the caller wrote it.
        shown: String,
        /// What the operating system reported.
        detail: String,
    },
    /// The run has no checkpoint yet, so there is nothing to export.
    #[error("the run has no checkpoint yet, so there is no state of the model to export")]
    NoCheckpoint,
    /// The run has no checkpoint after this step: it saved none there, or that one was deleted.
    #[error("the run has no checkpoint after step {step}")]
    NoCheckpointAt {
        /// The step that was asked for.
        step: u64,
    },
    /// The checkpoint file is not a checkpoint of EasyLabs: its header lacks the entry
    /// EasyLabs writes, or the entry is not readable.
    #[error("the checkpoint is not one EasyLabs wrote: {detail}")]
    Checkpoint {
        /// What is wrong, in words.
        detail: String,
    },
    /// The checkpoint holds another number of steps than the log records for it.
    #[error("the log records the checkpoint after step {recorded}, but it holds {found} steps")]
    CheckpointStep {
        /// The step the log records.
        recorded: u64,
        /// The steps the checkpoint holds.
        found: u64,
    },
    /// A trainable tensor of the checkpoint is not stored as 32-bit floating point numbers.
    #[error("the trainable tensor \"{name}\" is stored as {dtype}, not as F32")]
    ParameterType {
        /// The name of the tensor.
        name: String,
        /// The type it is stored as.
        dtype: String,
    },
    /// A trainable tensor holds a number that is not finite (NaN or infinite). Such a model
    /// is not exported: EasyLabs would refuse to load it again.
    #[error(
        "the trainable tensor \"{name}\" holds a number that is not finite at position {index}"
    )]
    NotFinite {
        /// The name of the tensor.
        name: String,
        /// The position of the first such number, counted from 0 in the order of the file.
        index: u64,
    },
    /// The model has more trainable numbers than the safety profile allows.
    #[error("the model has {count} trainable numbers, the safety profile allows {limit}")]
    TooManyParameters {
        /// The trainable numbers of the model.
        count: u64,
        /// The bound of the profile.
        limit: u64,
    },
    /// The model has no trainable tensor, so there are no weights to export.
    #[error("the model has no trainable tensor, so there are no weights to export")]
    NoParameters,
    /// The graph is built like a Llama model, but the trainable tensors of the checkpoint
    /// are not the ones such a model has.
    #[error("the graph is built like a Llama model, but its tensors do not fit: {detail}")]
    Architecture {
        /// What does not fit.
        detail: String,
    },
    /// The description of an export is missing, not readable or breaks a rule of its
    /// format.
    #[error("the description \"{file}\" of the export cannot be used: {detail}")]
    Description {
        /// The name of the file in the export.
        file: String,
        /// What is wrong.
        detail: String,
    },
    /// A file of an export is not the file its description records: it was changed or
    /// replaced after the export was written.
    #[error(
        "the file \"{file}\" of the export is not the file its description records; it was \
         changed after the export was written"
    )]
    Changed {
        /// The name of the file in the export.
        file: String,
    },
    /// The weight file of an export does not hold the tensors its description lists.
    #[error("the weights of the export do not match their description: {detail}")]
    Content {
        /// What does not match.
        detail: String,
    },
    /// The operating system refused a step with the export folder or its temporary folder.
    #[error("the export to \"{shown}\" failed while {operation}: {detail}")]
    Folder {
        /// The step that failed.
        operation: &'static str,
        /// The export folder as the caller wrote it.
        shown: String,
        /// What the operating system reported.
        detail: String,
    },
    /// The checkpoint holds a low-rank adapter next to the model it was trained on. Neither of
    /// the two is the model that was trained; that needs the merged weights.
    #[error(
        "the checkpoint holds a low-rank adapter (LoRA) apart from the model; it is exported only \
         with the weights the adapter is merged into"
    )]
    AdapterNotMerged,
    /// Merged weights were given for a run that trained no adapter.
    #[error("the run trained no low-rank adapter (LoRA), so there are no merged weights to export")]
    NoAdapter,
    /// The merged weights are not the model of the checkpoint with its adapter merged in.
    #[error("the merged weights do not belong to the checkpoint: {detail}")]
    Merged {
        /// What does not match.
        detail: String,
    },
    /// The adapter file is not the file of the adapter of the checkpoint.
    #[error("the adapter file does not belong to the checkpoint: {detail}")]
    AdapterFile {
        /// What does not match.
        detail: String,
    },
    /// Reading or writing the weights failed. The code is the code of the [`WeightsError`].
    #[error(transparent)]
    Weights(#[from] WeightsError),
    /// A file was not the file that was recorded, or could not be read. The code is the
    /// code of the [`VerifyError`].
    #[error(transparent)]
    Verify(#[from] VerifyError),
    /// A file could not be written. The code is the code of the [`WriteError`].
    #[error(transparent)]
    Write(#[from] WriteError),
    /// A file could not be read. The code is the code of the [`ReadError`].
    #[error(transparent)]
    Read(#[from] ReadError),
    /// The graph could not be written or read. The code is the code of the [`GraphError`].
    #[error(transparent)]
    Graph(#[from] GraphError),
}

impl ExportError {
    /// The stable code of this kind of error.
    pub fn code(&self) -> &'static str {
        match self {
            Self::TargetExists { .. } => "EL-WEIGHTS-030",
            Self::TargetName { .. } => "EL-WEIGHTS-031",
            Self::TargetLink { .. } => "EL-WEIGHTS-032",
            Self::TargetInProject { .. } => "EL-WEIGHTS-033",
            Self::TargetInSettings { .. } => "EL-WEIGHTS-034",
            Self::TargetParent { .. } => "EL-WEIGHTS-035",
            Self::NoCheckpoint => "EL-WEIGHTS-036",
            Self::NoCheckpointAt { .. } => "EL-WEIGHTS-037",
            Self::Checkpoint { .. } => "EL-WEIGHTS-038",
            Self::CheckpointStep { .. } => "EL-WEIGHTS-039",
            Self::ParameterType { .. } => "EL-WEIGHTS-040",
            Self::NotFinite { .. } => "EL-WEIGHTS-041",
            Self::TooManyParameters { .. } => "EL-WEIGHTS-042",
            Self::NoParameters => "EL-WEIGHTS-043",
            Self::Architecture { .. } => "EL-WEIGHTS-044",
            Self::Description { .. } => "EL-WEIGHTS-045",
            Self::Changed { .. } => "EL-WEIGHTS-046",
            Self::Content { .. } => "EL-WEIGHTS-047",
            Self::Folder { .. } => "EL-WEIGHTS-048",
            Self::AdapterNotMerged => "EL-WEIGHTS-049",
            Self::NoAdapter => "EL-WEIGHTS-050",
            Self::Merged { .. } => "EL-WEIGHTS-051",
            Self::AdapterFile { .. } => "EL-WEIGHTS-052",
            Self::Weights(error) => error.code(),
            Self::Verify(error) => error.code(),
            Self::Write(error) => error.code(),
            Self::Read(error) => error.code(),
            Self::Graph(error) => error.code(),
        }
    }

    /// Every text of the error that may hold a path, for a caller that names folders in its
    /// own way. The errors of other crates name a file by its name already.
    pub fn texts_mut(&mut self) -> Vec<&mut String> {
        match self {
            Self::TargetExists { shown }
            | Self::TargetLink { shown }
            | Self::TargetInProject { shown }
            | Self::TargetInSettings { shown } => vec![shown],
            Self::TargetName { shown, reason } => vec![shown, reason],
            Self::TargetParent { shown, detail } | Self::Folder { shown, detail, .. } => {
                vec![shown, detail]
            }
            Self::Checkpoint { detail }
            | Self::Architecture { detail }
            | Self::Content { detail }
            | Self::Merged { detail }
            | Self::AdapterFile { detail } => vec![detail],
            Self::Description { file, detail } => vec![file, detail],
            Self::Changed { file } => vec![file],
            Self::NoCheckpoint
            | Self::NoCheckpointAt { .. }
            | Self::CheckpointStep { .. }
            | Self::ParameterType { .. }
            | Self::NotFinite { .. }
            | Self::TooManyParameters { .. }
            | Self::NoParameters
            | Self::AdapterNotMerged
            | Self::NoAdapter
            | Self::Weights(_)
            | Self::Verify(_)
            | Self::Write(_)
            | Self::Read(_)
            | Self::Graph(_) => Vec::new(),
        }
    }
}
