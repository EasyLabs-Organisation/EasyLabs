//! What a measured loss is a number of.
//!
//! Two losses can only be set against each other if they were measured in the same way: by the
//! same loss block with the same settings and in the same version, on the same data. A
//! [`LossMeasure`] stands beside a measured loss and says so.

use crate::BlockUse;

/// How a loss was measured. Two losses compare if their measures are equal.
#[derive(Debug, Clone, PartialEq)]
pub struct LossMeasure {
    /// The loss block of the recipe with its settings. None for the loss on the preferred
    /// answers of preference pairs, which the engine computes itself, in the same way for
    /// every recipe.
    pub loss: Option<BlockUse>,
    /// The checksum the run records for the copy of the loss block, if it is a block of the
    /// project. A block of the engine has none.
    pub loss_sha256: Option<String>,
    /// Whether the run learned from preference pairs instead of the loss of its recipe.
    pub from_pairs: bool,
    /// The checksum of the data the loss was measured on.
    pub data_sha256: String,
}
