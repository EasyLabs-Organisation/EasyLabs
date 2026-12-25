//! The errors the engine finds itself, each with a stable code `EL-ENGINE-<NNN>`.
//!
//! The interface of `easylabs-api` reports a checkpoint that cannot be used as
//! [`EngineError::Checkpoint`], a graphics card that cannot be used as
//! [`EngineError::DeviceUnavailable`] and a run that cannot have or take its steps as
//! [`EngineError::Unsupported`]; that is the code a caller acts on. The engine knows
//! in more detail what went wrong. That detail is one of the errors here, and its code is
//! kept at the end of the message, in parentheses.

mod adapter;
mod parameters;
mod preference;

pub use adapter::AdapterError;
pub use parameters::ParameterError;
pub use preference::PreferenceError;

use easylabs_api::EngineError;
use easylabs_ir::DeviceChoice;
use std::path::Path;

/// Why a checkpoint could not be written or read, or does not fit the session.
///
/// Every message is the rest of a sentence that starts with the checkpoint, as
/// [`EngineError::Checkpoint`] prints it: `the checkpoint "<path>" <message>`.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
#[non_exhaustive]
pub enum CheckpointError {
    /// The file could not be read: it is missing, cannot be opened, or is larger than the
    /// safety profile allows.
    #[error("could not be read: {reason}")]
    Read {
        /// The message of the file system or of the size check.
        reason: String,
    },
    /// The file could not be written, for example because a file of that name exists.
    #[error("could not be written: {reason}")]
    Write {
        /// The message of the file system.
        reason: String,
    },
    /// The bytes of the file could not be put together.
    #[error("could not be written: {reason}")]
    Encode {
        /// What failed: reading a tensor from the device, or building the file.
        reason: String,
    },
    /// A block keeps state under a name with a colon, which the file cannot tell apart.
    #[error("could not be written: the block name \"{block}\" contains a colon")]
    BlockName {
        /// The name of the block.
        block: String,
    },
    /// The checkpoint would be larger than a session reads, so it could not be loaded
    /// again.
    #[error(
        "would hold at least {bytes} bytes, more than the {limit} bytes a session reads; a \
         larger limit for checkpoints or a smaller model is needed"
    )]
    TooLarge {
        /// The size of the checkpoint, or of the part of it that is known.
        bytes: u64,
        /// The largest checkpoint a session reads.
        limit: u64,
    },
    /// A trainable tensor or the state of the optimizer holds a number that is not finite.
    #[error("holds values that are not finite in the tensor \"{tensor}\"")]
    NotFinite {
        /// The name of the tensor in the file.
        tensor: String,
    },
    /// The bytes are not a safetensors file, or its header is damaged.
    #[error("is not a readable checkpoint: {detail}")]
    Malformed {
        /// What the reader found.
        detail: String,
    },
    /// The file is a safetensors file without the entry of a checkpoint in its header.
    #[error("is not a readable checkpoint: its header has no entry \"{key}\"")]
    NoHeader {
        /// The key the entry is looked for under.
        key: &'static str,
    },
    /// The header entry names another format.
    #[error("is not a readable checkpoint: its format is \"{format}\"")]
    WrongFormat {
        /// The format the file names.
        format: String,
    },
    /// The file has a version of the format this build does not read.
    #[error("has the format version {found}, this program reads version {supported}")]
    UnsupportedVersion {
        /// The version in the file.
        found: u32,
        /// The version this build reads.
        supported: u32,
    },
    /// A tensor of the file holds elements a checkpoint never holds.
    #[error(
        "is not a readable checkpoint: the tensor \"{tensor}\" holds {dtype} values, which a \
         checkpoint never does"
    )]
    ElementType {
        /// The name of the tensor in the file.
        tensor: String,
        /// The element type the file gives it.
        dtype: String,
    },
    /// A tensor of kept state does not name the block it belongs to.
    #[error("is not a readable checkpoint: the tensor \"{tensor}\" names no block")]
    StateName {
        /// The name of the tensor in the file.
        tensor: String,
    },
    /// The file was written for another graph, recipe, batch type or seed.
    #[error("belongs to another model or recipe than this session was prepared for")]
    OtherRequest,
    /// The file was written by a run planned for another number of steps. The learning rate
    /// of a schedule depends on that number, so the run would not continue as it began.
    #[error(
        "was written for a run of {found} steps, this session was prepared for {expected}; \
         a run of another length starts anew"
    )]
    OtherLength {
        /// The number of steps of the run that wrote the file.
        found: u64,
        /// The number of steps of this session.
        expected: u64,
    },
    /// The file holds another number of trainable tensors than the model has.
    #[error("holds {found} trainable tensors, the model has {expected}")]
    TensorCount {
        /// The number in the file.
        found: usize,
        /// The number of the model.
        expected: usize,
    },
    /// A trainable tensor of the model is not in the file.
    #[error("does not hold the trainable tensor \"{tensor}\"")]
    MissingTensor {
        /// The name of the tensor in the model.
        tensor: String,
    },
    /// A trainable tensor is in the file with elements that are not floating point numbers.
    #[error("holds the trainable tensor \"{tensor}\" with another element type than f32")]
    TensorType {
        /// The name of the tensor in the model.
        tensor: String,
    },
    /// A trainable tensor is in the file with another shape than the model needs.
    #[error(
        "holds the trainable tensor \"{tensor}\" with shape {found:?}, the model needs {expected:?}"
    )]
    TensorShape {
        /// The name of the tensor in the model.
        tensor: String,
        /// The shape in the file.
        found: Vec<usize>,
        /// The shape the model needs.
        expected: Vec<usize>,
    },
    /// A trainable tensor of the file cannot be put on the device.
    #[error("holds the tensor \"{tensor}\", which {reason}")]
    TensorUnusable {
        /// The name of the tensor in the model.
        tensor: String,
        /// Why the device does not take it.
        reason: String,
    },
    /// Kept state of the file cannot be put on the device.
    #[error("holds the state \"{key}\" of {block}, which {reason}")]
    StateUnusable {
        /// The block the state belongs to.
        block: String,
        /// The key of the state.
        key: String,
        /// Why the device does not take it.
        reason: String,
    },
    /// The file counts more steps done than its run has.
    #[error("counts {done} steps done, more than the {total} steps of its run")]
    PastTheEnd {
        /// The number of steps done the file states.
        done: u64,
        /// The number of steps of the run.
        total: u64,
    },
    /// The file holds state that no block of the session keeps at this point of the run.
    #[error(
        "holds the state \"{key}\" of {block}, which no block of this session keeps after \
         {steps_done} steps"
    )]
    ForeignState {
        /// The block the file names.
        block: String,
        /// The key of the state.
        key: String,
        /// The number of steps done the file states.
        steps_done: u64,
    },
    /// The file lacks state that a block of the session keeps at this point of the run.
    #[error("lacks the state \"{key}\" of {block}, which it keeps after {steps_done} steps")]
    MissingState {
        /// The block that keeps the state.
        block: String,
        /// The key of the state.
        key: String,
        /// The number of steps done the file states.
        steps_done: u64,
    },
    /// The file holds state of a block with values the block never keeps there.
    #[error("holds the state \"{key}\" of {block} with {reason}")]
    WrongState {
        /// The block that keeps the state.
        block: String,
        /// The key of the state.
        key: String,
        /// What is wrong with the values, as the rest of the sentence.
        reason: String,
    },
    /// The file holds the position of a stream of random numbers that no block of the
    /// session draws from.
    #[error("holds random numbers of \"{block}\", which draws none in this session")]
    ForeignGenerator {
        /// The block the file names.
        block: String,
    },
    /// The bytes read from the file do not have the checksum the file was checked with:
    /// it changed in between.
    #[error("changed after it was checked: the bytes read do not have the recorded checksum")]
    Changed,
    /// The file system cannot give a file its name without the risk of replacing another
    /// file of that name: it has no hard links. The checkpoint is not written.
    ///
    /// No longer reported: a checkpoint is written by `easylabs-ir`, which gives a new file
    /// its name without that risk also where the file system has no hard links. The code
    /// stays reserved, so that it keeps its meaning in messages written before.
    #[error(
        "could not be written: the file system has no hard links, so the file cannot get its \
         name without the risk of replacing a file another program writes at the same time \
         ({reason})"
    )]
    NoExclusiveName {
        /// What the file system reported.
        reason: String,
    },
    /// The file holds other numbers for a tensor of the model under the adapter of the
    /// session: with an adapter attached, the model under it stays as it is, also when a
    /// checkpoint is loaded.
    #[error(
        "holds other numbers for \"{tensor}\" than the model under the adapter of this \
         session; with an adapter attached, the model under it stays as it is, so a run \
         continues only on the very model it started on"
    )]
    ModelUnderAdapter {
        /// The tensor of the model whose numbers differ.
        tensor: String,
    },
    /// The file was written for the same model and recipe by a version of the engine whose
    /// built-in blocks computed differently. A run continued with other computations would
    /// not continue as it began.
    #[error(
        "was written for this model and recipe, but by an earlier version of the built-in \
         blocks (revision {found}; this version computes revision {expected}), which computed \
         differently; continue it with the version that wrote it, or start the run anew"
    )]
    OtherRevision {
        /// The revision of the built-in blocks the file was written with.
        found: u32,
        /// The revision of this version.
        expected: u32,
    },
}

impl CheckpointError {
    /// The stable code of this kind of error.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Read { .. } => "EL-ENGINE-001",
            Self::Write { .. } => "EL-ENGINE-002",
            Self::Encode { .. } => "EL-ENGINE-003",
            Self::BlockName { .. } => "EL-ENGINE-004",
            Self::TooLarge { .. } => "EL-ENGINE-005",
            Self::NotFinite { .. } => "EL-ENGINE-006",
            Self::Malformed { .. } => "EL-ENGINE-007",
            Self::NoHeader { .. } => "EL-ENGINE-008",
            Self::WrongFormat { .. } => "EL-ENGINE-009",
            Self::UnsupportedVersion { .. } => "EL-ENGINE-010",
            Self::ElementType { .. } => "EL-ENGINE-011",
            Self::StateName { .. } => "EL-ENGINE-012",
            Self::OtherRequest => "EL-ENGINE-013",
            Self::OtherLength { .. } => "EL-ENGINE-014",
            Self::TensorCount { .. } => "EL-ENGINE-015",
            Self::MissingTensor { .. } => "EL-ENGINE-016",
            Self::TensorType { .. } => "EL-ENGINE-017",
            Self::TensorShape { .. } => "EL-ENGINE-018",
            Self::TensorUnusable { .. } => "EL-ENGINE-019",
            Self::StateUnusable { .. } => "EL-ENGINE-020",
            Self::PastTheEnd { .. } => "EL-ENGINE-021",
            Self::ForeignState { .. } => "EL-ENGINE-022",
            Self::MissingState { .. } => "EL-ENGINE-023",
            Self::WrongState { .. } => "EL-ENGINE-024",
            Self::ForeignGenerator { .. } => "EL-ENGINE-025",
            Self::Changed => "EL-ENGINE-026",
            Self::NoExclusiveName { .. } => "EL-ENGINE-027",
            Self::ModelUnderAdapter { .. } => "EL-ENGINE-028",
            Self::OtherRevision { .. } => "EL-ENGINE-029",
        }
    }

    /// The error of the interface for the checkpoint at `path`, with this code at the end
    /// of the message.
    pub(crate) fn at(&self, path: &Path) -> EngineError {
        EngineError::Checkpoint {
            path: path.display().to_string(),
            reason: self.with_code(),
            cause: Some(self.code()),
        }
    }

    /// The error of the interface for a session whose checkpoints could not be loaded
    /// again, before any file is written.
    pub(crate) fn before_saving(&self) -> EngineError {
        EngineError::Unsupported {
            what: format!("the checkpoints of this session: one {}", self.with_code()),
        }
    }

    fn with_code(&self) -> String {
        format!("{self} ({})", self.code())
    }
}

/// Why a run cannot have the number of steps it was planned for, or cannot take another.
///
/// The interface reports each as [`EngineError::Unsupported`]; the message ends with the
/// code of this error in parentheses.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
#[non_exhaustive]
pub enum RunError {
    /// The run was planned with no steps.
    #[error("a run of 0 steps; a run needs at least 1")]
    NoSteps,
    /// The run was planned with more steps than the safety profile allows.
    #[error("a run of {planned} steps; the safety profile allows at most {limit}")]
    TooManySteps {
        /// The number of steps of the plan.
        planned: u64,
        /// The most the safety profile allows.
        limit: u64,
    },
    /// The run has taken every step of its plan.
    #[error(
        "a step beyond the {total} steps the run was planned for; the run is complete, and \
         a longer run is prepared with more steps"
    )]
    Complete {
        /// The number of steps of the run.
        total: u64,
    },
}

impl RunError {
    /// The stable code of this kind of error.
    pub fn code(&self) -> &'static str {
        match self {
            Self::NoSteps => "EL-ENGINE-201",
            Self::TooManySteps { .. } => "EL-ENGINE-202",
            Self::Complete { .. } => "EL-ENGINE-203",
        }
    }

    /// The error of the interface, with this code at the end of the message.
    pub(crate) fn refused(&self) -> EngineError {
        EngineError::Unsupported {
            what: format!("{self} ({})", self.code()),
        }
    }
}

/// Why the graphics card that was asked for cannot be used.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
#[non_exhaustive]
pub enum DeviceError {
    /// The graphics interface found no card that matches the request.
    #[error("{reason}")]
    NotFound {
        /// The message of the graphics interface.
        reason: String,
    },
    /// The only card found is a program that draws on the processor.
    #[error("only a software adapter was found: {name}")]
    SoftwareOnly {
        /// The name of the adapter, with its interface and driver.
        name: String,
    },
    /// The graphics driver failed while the card was opened.
    #[error("the graphics driver failed while the device was opened")]
    DriverFailed,
    /// An earlier attempt to open a card ended so that no later one can be trusted.
    #[error("an earlier attempt to open the graphics card failed")]
    Unavailable,
}

impl DeviceError {
    /// The stable code of this kind of error.
    pub fn code(&self) -> &'static str {
        match self {
            Self::NotFound { .. } => "EL-ENGINE-101",
            Self::SoftwareOnly { .. } => "EL-ENGINE-102",
            Self::DriverFailed => "EL-ENGINE-103",
            Self::Unavailable => "EL-ENGINE-104",
        }
    }

    /// The error of the interface for the graphics card, with this code in the message.
    pub(crate) fn unavailable(&self) -> EngineError {
        EngineError::DeviceUnavailable {
            requested: DeviceChoice::Gpu,
            reason: format!("{self} ({})", self.code()),
        }
    }
}

#[cfg(test)]
mod tests;
