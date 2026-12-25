//! Names of the things the editor points at: wire ends, wires, ports, fresh node ids.

use crate::EditError;
use easylabs_ir::{BlockId, NodeId, PortRef, check_identifier};

/// Where a wire ends. Every input has at most one source, so the end names the wire.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum WireEnd {
    /// The input `input` of the node `node`.
    Input {
        /// The node that reads.
        node: NodeId,
        /// The name of its input.
        input: String,
    },
    /// The place `position` (from 0) in the list of graph outputs, shown as a slot of the
    /// fixed node "Model output".
    GraphOutput {
        /// The place in [`Graph::outputs`](easylabs_ir::Graph::outputs).
        position: usize,
    },
}

impl WireEnd {
    /// The node that reads, if the end is an input of a node.
    pub fn node(&self) -> Option<&NodeId> {
        match self {
            Self::Input { node, .. } => Some(node),
            Self::GraphOutput { .. } => None,
        }
    }
}

/// The identity of a wire: its end.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct WireId(pub WireEnd);

/// One wire of the graph: from an output port to an input or a graph output.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Wire {
    /// The wire, named by its end.
    pub id: WireId,
    /// The output it reads.
    pub from: PortRef,
}

/// One port of one node.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum PortAddr {
    /// An input.
    Input {
        /// The node.
        node: NodeId,
        /// The name of the input.
        input: String,
    },
    /// An output.
    Output {
        /// The node.
        node: NodeId,
        /// The name of the output.
        port: String,
    },
}

impl PortAddr {
    /// The node the port belongs to.
    pub fn node(&self) -> &NodeId {
        match self {
            Self::Input { node, .. } | Self::Output { node, .. } => node,
        }
    }

    /// The name of the port.
    pub fn name(&self) -> &str {
        match self {
            Self::Input { input, .. } => input,
            Self::Output { port, .. } => port,
        }
    }
}

/// A node id for a new node of `block`: the last part of the block id and `_<n>` with the
/// smallest `n` from 1 for which `taken` is false, for example `linear_2` for `std.linear`.
///
/// A last part that does not start with a letter or `_` gets a `_` in front (`_2d_1`), as the
/// importer of earlier files does. A part too long for `max_bytes` is shortened. The result
/// is checked with [`check_identifier`].
pub fn fresh_node_id(
    block: &BlockId,
    taken: impl Fn(&str) -> bool,
    max_bytes: usize,
) -> Result<NodeId, EditError> {
    let last = block.as_str().rsplit('.').next().unwrap_or_default();
    let mut base = if last.is_empty() {
        "node".to_owned()
    } else {
        last.to_owned()
    };
    if !base.starts_with(|first: char| first.is_ascii_alphabetic() || first == '_') {
        base.insert(0, '_');
    }
    let mut number: u64 = 1;
    loop {
        let suffix = format!("_{number}");
        let room = max_bytes.saturating_sub(suffix.len());
        let mut cut = base.len().min(room);
        while !base.is_char_boundary(cut) {
            cut -= 1;
        }
        let candidate = format!("{}{suffix}", &base[..cut]);
        if let Err(fault) = check_identifier(&candidate, max_bytes) {
            return Err(EditError::InvalidName {
                name: candidate,
                fault,
            });
        }
        if !taken(&candidate) {
            return Ok(NodeId::new(candidate));
        }
        // Every id that is taken belongs to a node, so this ends after at most one number
        // more than there are nodes.
        number += 1;
    }
}
