//! Why a tensor operation was refused.

use easylabs_ir::DType;

/// Why a tensor operation was refused. Each kind has a stable code for messages and
/// documentation.
///
/// An implementation of [`Ops`](crate::Ops) reports every misuse through this type and
/// never panics: a wrong shape in a user's block must end as a message, not as a crash.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum OpsError {
    /// The handle names no tensor of the current step.
    #[error(
        "{operation}: the tensor handle {handle:#x} is not valid; a handle ends with the step \
         that made it"
    )]
    UnknownHandle {
        /// The operation that was given the handle.
        operation: &'static str,
        /// The raw value of the refused handle.
        handle: u64,
    },
    /// The shapes of the operands do not fit the operation.
    #[error("{operation}: {reason}")]
    Shape {
        /// The refused operation.
        operation: &'static str,
        /// The shapes that were found and what the operation needs.
        reason: String,
    },
    /// An operand holds the wrong type of elements.
    #[error("{operation}: the tensor holds {found} values, {expected} is needed")]
    DType {
        /// The refused operation.
        operation: &'static str,
        /// The element type the operation needs.
        expected: DType,
        /// The element type that was found.
        found: DType,
    },
    /// The named axis does not exist.
    #[error("{operation}: axis {axis} does not exist in a tensor of rank {rank}")]
    Axis {
        /// The refused operation.
        operation: &'static str,
        /// The axis that was asked for, counted from 0.
        axis: usize,
        /// The number of axes of the tensor.
        rank: usize,
    },
    /// An index points outside the axis it indexes.
    #[error("{operation}: the index {index} is outside an axis of length {length}")]
    Index {
        /// The refused operation.
        operation: &'static str,
        /// The refused index.
        index: i64,
        /// The length of the indexed axis.
        length: usize,
    },
    /// An argument that is not a tensor has a value the operation cannot use.
    #[error("{operation}: {reason}")]
    Argument {
        /// The refused operation.
        operation: &'static str,
        /// The value that was found and what the operation needs.
        reason: String,
    },
    /// This implementation, or the state it is in, does not offer the operation.
    #[error("{operation} is not available here: {reason}")]
    Unsupported {
        /// The operation that is not available.
        operation: &'static str,
        /// Why it is not available.
        reason: String,
    },
    /// The library or device behind the implementation failed.
    #[error("{operation} failed in the engine: {reason}")]
    Backend {
        /// The operation that failed.
        operation: &'static str,
        /// The message of the library or device.
        reason: String,
    },
}

impl OpsError {
    /// The stable code of this kind of error.
    pub fn code(&self) -> &'static str {
        match self {
            Self::UnknownHandle { .. } => "EL-API-001",
            Self::Shape { .. } => "EL-API-002",
            Self::DType { .. } => "EL-API-003",
            Self::Axis { .. } => "EL-API-004",
            Self::Index { .. } => "EL-API-005",
            Self::Argument { .. } => "EL-API-006",
            Self::Unsupported { .. } => "EL-API-007",
            Self::Backend { .. } => "EL-API-008",
        }
    }
}
