//! How large a graph may be.

use serde::{Deserialize, Serialize};

/// How large a graph may be. [`order`](crate::order) refuses a graph beyond these bounds.
///
/// There is no built-in value for any bound: the values come from the safety profile of the
/// project, so that a larger machine or a freer profile lifts them without a code change.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GraphLimits {
    /// The largest number of nodes.
    pub max_nodes: usize,
    /// The largest number of inputs of one node.
    pub max_inputs_per_node: usize,
    /// The largest number of parameters of one node.
    pub max_params_per_node: usize,
    /// The largest number of graph outputs.
    pub max_outputs: usize,
    /// The largest length in bytes of a node id, block id, port name or parameter name.
    pub max_identifier_bytes: usize,
    /// The largest length in bytes of the graph name and of a text parameter.
    pub max_text_bytes: usize,
}
