//! Why a low-rank adapter could not be attached, saved, loaded or merged.

use easylabs_api::EngineError;
use std::path::Path;

/// Why a low-rank adapter (LoRA) could not be attached to a session, written, read back
/// or merged into its model. The session is left as it was.
///
/// The interface reports an adapter that is refused as [`EngineError::Parameters`], and an
/// adapter file that does not fit as [`EngineError::Checkpoint`]; the message ends with the
/// code of this error in parentheses.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
#[non_exhaustive]
pub enum AdapterError {
    /// The rank is 0: the adapter would have no numbers.
    #[error("the adapter has the rank 0; a rank of at least 1 is needed")]
    NoRank,
    /// The rank is larger than the shorter side of a chosen matrix: such an adapter has
    /// more numbers than the matrix needs and learns nothing more than a smaller one.
    #[error(
        "the adapter has the rank {rank}, but the matrix \"{tensor}\" of shape {shape:?} \
         allows at most {largest}, the length of its shorter side"
    )]
    RankTooLarge {
        /// The rank of the adapter.
        rank: u32,
        /// The chosen matrix.
        tensor: String,
        /// Its shape.
        shape: Vec<usize>,
        /// The largest rank it allows.
        largest: usize,
    },
    /// The scale is not a finite number above 0, or `alpha / rank` is none as a 32-bit
    /// number.
    #[error(
        "the adapter has alpha = {alpha} with the rank {rank}; alpha has to be a finite number \
         above 0, and alpha / rank one that a 32-bit number can hold"
    )]
    Alpha {
        /// The scale that was given.
        alpha: f64,
        /// The rank of the adapter.
        rank: u32,
    },
    /// The adapter chooses nothing.
    #[error("the adapter names no tensors to adapt")]
    NoTargets,
    /// A target chooses no trainable tensor of the model.
    #[error(
        "the target {index} of the adapter (\"{tensor}\"{}) chooses no trainable tensor of the \
         model",
        block.as_ref().map(|block| format!(" of the block {block}")).unwrap_or_default()
    )]
    NoMatch {
        /// The position of the target, counted from 0.
        index: usize,
        /// Its name pattern.
        tensor: String,
        /// The block it is limited to, if any.
        block: Option<String>,
    },
    /// A target chooses a trainable tensor that is not a matrix.
    #[error(
        "the adapter chooses \"{tensor}\" of shape {shape:?}; only a matrix of two axes can be \
         adapted"
    )]
    NotAMatrix {
        /// The chosen tensor.
        tensor: String,
        /// Its shape.
        shape: Vec<usize>,
    },
    /// The model and its adapter together would have more trainable numbers than the
    /// safety profile allows.
    #[error(
        "the model and its adapter would have {found} trainable numbers, the safety profile \
         allows {limit}; a smaller rank or fewer targets are needed"
    )]
    TooManyParameters {
        /// The numbers of the model and the adapter.
        found: u64,
        /// The most the safety profile allows.
        limit: u64,
    },
    /// A tensor of the adapter cannot be made: it is larger than a tensor may be, or the
    /// device did not take it.
    #[error("the tensor \"{tensor}\" of the adapter cannot be made: {reason}")]
    TensorUnusable {
        /// The tensor of the adapter.
        tensor: String,
        /// Why not.
        reason: String,
    },
    /// The session has an adapter already.
    #[error("the session has an adapter already; a session takes one")]
    AlreadyAdapted,
    /// The session has no adapter to save or merge.
    #[error("{action} needs an adapter, and this session has none")]
    NoAdapter {
        /// What was asked for.
        action: &'static str,
    },
    /// Weights from outside are loaded once an adapter is attached: the model under the
    /// adapter would change under it.
    #[error(
        "weights from outside are loaded before an adapter is attached; with an adapter the \
         model under it stays as it is"
    )]
    WeightsAfterAdapter,
    /// The file was written for another model: other names or shapes of the adapted
    /// matrices, or other numbers in the model under the adapter.
    #[error("belongs to another model: {reason}")]
    OtherBase {
        /// What differs, as the rest of the sentence.
        reason: String,
    },
    /// The file holds another adapter than the one the recipe asks for: another rank,
    /// another alpha or other targets.
    #[error("does not hold the adapter the recipe asks for: {reason}")]
    OtherSpec {
        /// What differs, as the rest of the sentence.
        reason: String,
    },
    /// Two targets choose the same matrix. Every matrix is adapted once, so a target that
    /// adds nothing new is most likely a typing error.
    #[error(
        "the targets {first} and {second} of the adapter both choose the matrix \"{tensor}\"; \
         a matrix is adapted once, so every target has to choose other matrices"
    )]
    SameMatrix {
        /// The matrix both choose.
        tensor: String,
        /// The position of the first target, counted from 0.
        first: usize,
        /// The position of the second target.
        second: usize,
    },
    /// The file is of an earlier version of the format, which names the numbers of the
    /// model under the adapter but not its graph.
    #[error(
        "has the format version {version}, which binds an adapter to the numbers of its model \
         but not to its graph; such a file cannot be told apart from one of another model with \
         the same numbers, so it is not loaded: train the adapter again and save it with this \
         version"
    )]
    Unbound {
        /// The version of the file.
        version: u32,
    },
}

impl AdapterError {
    /// The stable code of this kind of error.
    pub fn code(&self) -> &'static str {
        match self {
            Self::NoRank => "EL-ENGINE-401",
            Self::RankTooLarge { .. } => "EL-ENGINE-402",
            Self::Alpha { .. } => "EL-ENGINE-403",
            Self::NoTargets => "EL-ENGINE-404",
            Self::NoMatch { .. } => "EL-ENGINE-405",
            Self::NotAMatrix { .. } => "EL-ENGINE-406",
            Self::TooManyParameters { .. } => "EL-ENGINE-407",
            Self::TensorUnusable { .. } => "EL-ENGINE-408",
            Self::AlreadyAdapted => "EL-ENGINE-409",
            Self::NoAdapter { .. } => "EL-ENGINE-410",
            Self::WeightsAfterAdapter => "EL-ENGINE-411",
            Self::OtherBase { .. } => "EL-ENGINE-412",
            Self::OtherSpec { .. } => "EL-ENGINE-413",
            Self::SameMatrix { .. } => "EL-ENGINE-414",
            Self::Unbound { .. } => "EL-ENGINE-415",
        }
    }

    /// The error of the interface for an adapter that is refused, with this code at the
    /// end of the message.
    pub(crate) fn refused(&self) -> EngineError {
        EngineError::Parameters {
            reason: format!("{self} ({})", self.code()),
            cause: Some(self.code()),
        }
    }

    /// The error of the interface for the adapter file at `path`, with this code at the
    /// end of the message.
    pub(crate) fn at(&self, path: &Path) -> EngineError {
        EngineError::Checkpoint {
            path: path.display().to_string(),
            reason: format!("{self} ({})", self.code()),
            cause: Some(self.code()),
        }
    }
}
