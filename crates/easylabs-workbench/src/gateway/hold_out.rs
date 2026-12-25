//! Taking a file in as a dataset, and holding a part of a dataset back for checking.

use super::DatasetInfo;
pub use easylabs_data::{FEW_HELD_OUT_PAIRS, HeldOut, HeldParts, HoldOut, PartReport, SplitUnit};

/// A dataset that was added to a project, from a file or from another dataset.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DatasetAdded {
    /// The new dataset.
    pub dataset: DatasetInfo,
    /// What became of the part to hold back for checking: both parts with what is in them, or
    /// why there is only the one to train on. None if no part was to be held back.
    pub held_out: Option<HeldOut>,
}
