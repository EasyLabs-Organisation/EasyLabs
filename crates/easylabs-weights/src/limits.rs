//! The bounds a caller sets.

use serde::{Deserialize, Serialize};

/// The bounds on what a weight file may claim, applied when a file is read and when one is
/// written, so that the writer never makes a file its own reader refuses under the same
/// bounds.
///
/// There are no built-in values and no `Default`: the caller decides, normally from the
/// safety profile of the project. [`WeightLimits::unbounded`] is the explicit way to say
/// "no bound".
///
/// What reading a header costs in memory: the header itself (at most `max_header_bytes`,
/// and never more than the file holds) and the parsed entries, a small multiple of it.
/// Nothing is reserved for tensor data until a tensor is read, and then only as much as
/// its range in the file, which the header check has bounded by the size of the file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WeightLimits {
    /// The most bytes of the JSON header.
    pub max_header_bytes: u64,
    /// The most tensors in one file.
    pub max_tensors: usize,
    /// The most bytes of tensor data in one file: the file without its header.
    pub max_data_bytes: u64,
    /// The most bytes of one tensor name or one metadata key.
    pub max_name_bytes: usize,
    /// The most axes of one tensor.
    pub max_rank: usize,
    /// The most entries of the free text map `__metadata__`.
    pub max_metadata_entries: usize,
}

impl WeightLimits {
    /// Limits that refuse nothing the types can hold. Meant for a caller that has decided
    /// not to bound anything, as the free safety profile does. A file is still checked in
    /// full; only its size is not bounded, so the memory a header takes follows the size
    /// of the file.
    pub fn unbounded() -> Self {
        Self {
            max_header_bytes: u64::MAX,
            max_tensors: usize::MAX,
            max_data_bytes: u64::MAX,
            max_name_bytes: usize::MAX,
            max_rank: usize::MAX,
            max_metadata_entries: usize::MAX,
        }
    }
}

/// The tensors a checkpoint may hold per node of the graph under
/// [`WeightLimits::for_profile`]: the trainable tensors of a block and what its optimizer
/// keeps for each, with room to spare.
pub const TENSORS_PER_NODE: usize = 16;

/// The axes a tensor may have under [`WeightLimits::for_profile`]. The trainable tensors of
/// the standard blocks have at most two.
pub const PROFILE_MAX_RANK: usize = 8;

impl WeightLimits {
    /// The bounds the safety profile `limits` sets for the weight files of a project, such
    /// as a checkpoint or an export: a header as large as a file read whole, data as large
    /// as a file read piece by piece, [`TENSORS_PER_NODE`] tensors for every node a graph
    /// may have, names as long as a text of a graph, at most [`PROFILE_MAX_RANK`] axes and
    /// as many metadata entries as a list may have.
    pub fn for_profile(limits: &easylabs_ir::Limits) -> Self {
        Self {
            max_header_bytes: limits.files.max_file_bytes,
            max_tensors: limits.graph.max_nodes.saturating_mul(TENSORS_PER_NODE),
            max_data_bytes: limits.files.max_streamed_bytes,
            max_name_bytes: limits.graph.max_text_bytes,
            max_rank: PROFILE_MAX_RANK,
            max_metadata_entries: limits.files.max_entries,
        }
    }
}
