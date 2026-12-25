//! The bounds of this crate. They are values the caller states, never numbers in the code.

use serde::{Deserialize, Serialize};

/// How much input the crate accepts. The values come from the caller, who knows the
/// machine and the project; the safety profile of the project is a good source.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CompareLimits {
    /// The largest size in bytes of an event log that is read.
    pub max_log_bytes: u64,
    /// The largest number of events of one log.
    pub max_events: usize,
    /// The largest number of nodes of a graph that is compared.
    pub max_graph_nodes: usize,
    /// The largest number of runs in one comparison.
    pub max_runs: usize,
    /// The largest number of variants in one comparison. The work grows with the square of
    /// this number, because every pair of variants gets its own verdict.
    pub max_variants: usize,
}
