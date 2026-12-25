//! What the canvas shows beyond the graph itself: where a block comes from and values of a
//! run. The caller owns all of it; the canvas only draws it. Groups of nodes are part of the
//! document ([`GraphDoc::groups`](easylabs_graph_model::GraphDoc::groups)).

use easylabs_api::{BlockSpec, Source};
use easylabs_graph_model::WireId;
use easylabs_ir::{BlockId, NodeId};
use std::collections::{BTreeMap, BTreeSet};

/// Where the behaviour of a block comes from, as the tag at the top of a node says.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BlockTag {
    /// Compiled Rust.
    Rust,
    /// A formula.
    Formula,
    /// A script.
    Script,
}

impl BlockTag {
    /// The tag of a block from where its behaviour comes from.
    pub fn of_source(source: &Source) -> Self {
        match source {
            Source::Native => Self::Rust,
            Source::Formula(_) => Self::Formula,
            Source::Script(_) => Self::Script,
        }
    }

    /// The key of the text of the tag. A built-in block has none: most blocks are built in, and
    /// a tag at every node would say nothing.
    pub(crate) fn key(self) -> Option<&'static str> {
        match self {
            Self::Rust => None,
            Self::Formula => Some("graph_view.tag.formula"),
            Self::Script => Some("graph_view.tag.script"),
        }
    }
}

/// How the nodes of a block look: their tag and the colour of their stripe.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct BlockLook {
    /// The tag.
    pub tag: BlockTag,
    /// The category of the block: the stripe takes the diagram colour of this index.
    pub category: usize,
}

impl BlockLook {
    /// The look of a block from its description: the tag from its source, the category
    /// from its kind.
    pub fn of_spec(spec: &BlockSpec) -> Self {
        Self {
            tag: BlockTag::of_source(&spec.source),
            category: spec.kind as usize,
        }
    }
}

/// A live value at a wire, written by the caller (for example "σ 0,98").
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WireMetric {
    /// The text at the wire.
    pub text: String,
    /// Whether the value needs attention; the wire is then drawn in the warning colour.
    pub warning: bool,
}

/// Everything the canvas shows beyond the graph. Empty by default.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct CanvasDecor {
    /// The look of each block; a block without one has no tag and the first stripe colour.
    pub looks: BTreeMap<BlockId, BlockLook>,
    /// The distribution of the values of a node: bar heights from 0 to 1, left to right.
    pub distributions: BTreeMap<NodeId, Vec<f32>>,
    /// Live values at wires.
    pub wire_metrics: BTreeMap<WireId, WireMetric>,
    /// The nodes something beside the graph speaks of, such as a card about a problem. They say
    /// the name they have in the graph as a chosen node does, so that a reader finds them.
    pub named: BTreeSet<NodeId>,
}
