//! The settings of the view: how the canvas draws the graph.
//!
//! Every feature of the design that a person may want differently is a setting here, not a
//! constant in the code: flow direction, shape of the wires, notation of tensor shapes,
//! names of nodes, grid, overview map, block tags, the small distribution at a node and live
//! values at the wires.

use easylabs_ir::TensorType;

pub use easylabs_graph_model::{FlowDirection, WireShape};

/// How a tensor shape is written at a wire.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ShapeNotation {
    /// Type and shape: `f32[batch, seq, 64]`.
    #[default]
    TypeAndShape,
    /// The shape only: `batch × seq × 64`, and `1` for a single number.
    ShapeOnly,
    /// Shape in brackets, then the type: `[batch,seq,64] f32`.
    Brackets,
}

/// Which wires carry their tensor shape.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ShapeLabels {
    /// Every wire from the zoom of `lod_shape_labels` on; below it as with `Pointed`.
    #[default]
    Always,
    /// Only the wire under the pointer, in focus, or at a selected node.
    Pointed,
    /// None.
    Never,
}

/// Which nodes say the name they have in the graph, behind their title. Only a node that shares
/// its title with another one does so at all: the title of every other says which one it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum NodeNames {
    /// All of them.
    #[default]
    Always,
    /// Only a chosen one, the one in focus, and those something beside the graph speaks of
    /// ([`CanvasDecor::named`](crate::CanvasDecor::named)).
    Chosen,
}

/// The grid behind the graph.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum GridStyle {
    /// A dot at every grid step.
    #[default]
    Dots,
    /// Thin lines at every grid step and stronger ones every fifth.
    Lines,
    /// No grid.
    Off,
}

/// The settings of the view, with the defaults of the design ("balanced").
#[derive(Debug, Clone, PartialEq)]
pub struct ViewSettings {
    /// Which way the data flows.
    pub flow: FlowDirection,
    /// The shape of the wires.
    pub wire_shape: WireShape,
    /// How tensor shapes are written.
    pub notation: ShapeNotation,
    /// Which wires carry their shape.
    pub shape_labels: ShapeLabels,
    /// Which of the nodes with the same title say their name in the graph.
    pub node_names: NodeNames,
    /// The grid behind the graph.
    pub grid: GridStyle,
    /// Whether the overview map is shown in a corner of the canvas.
    pub minimap: bool,
    /// Whether the overview map comes only while a part of the graph is out of sight, where
    /// `minimap` wants it at all.
    pub minimap_when_needed: bool,
    /// The width of the overview map in logical pixels; its height is five eighths of it.
    pub minimap_width: f32,
    /// Whether a node of a block that is no compiled code shows what it is (FORMULA, SCRIPT),
    /// where the tag fits beside its title and its name.
    pub block_tags: bool,
    /// Whether a note on the canvas says that the shapes and problems are those of an older
    /// state of the graph. A window that says it in another place does without.
    pub stale_note: bool,
    /// Whether a node shows the small distribution of its values, where one is known and
    /// fits beside its title and its name; a tag gives way to it.
    pub node_distribution: bool,
    /// Whether wires show live values of a run instead of their shapes, where known.
    pub live_metrics: bool,
    /// Up to how many nodes every element of the graph is in the accessibility tree. With
    /// more nodes only what lies in sight (and `a11y_margin` around it) is, and the element
    /// in focus always; the rest is reached with the arrow keys and the search, which move
    /// the view and so bring it in. Default 200: the tree of 100 nodes cost about 1.3 ms a
    /// frame in `canvas_bench`, and its cost grows faster than the number of elements.
    pub a11y_full_below: usize,
    /// How far around the visible part the accessibility tree reaches when it is limited,
    /// as a share of the canvas size on each side. Default 0.5: half a screen, so that a
    /// screen reader finds the neighbours of what is in sight.
    pub a11y_margin: f32,
    /// The length in logical pixels of one straight piece a curved wire is drawn with; a
    /// short or far-away wire needs fewer pieces, at most 32 are drawn. Default 2: every
    /// wire of 64 pixels or more keeps all 32 pieces, as before; at the zoom that shows a
    /// whole large graph a wire of a few pixels takes two or three.
    pub wire_piece_length: f32,
}

impl Default for ViewSettings {
    fn default() -> Self {
        Self {
            flow: FlowDirection::default(),
            wire_shape: WireShape::default(),
            notation: ShapeNotation::default(),
            shape_labels: ShapeLabels::default(),
            node_names: NodeNames::default(),
            grid: GridStyle::default(),
            minimap: false,
            minimap_when_needed: false,
            minimap_width: 140.0,
            block_tags: true,
            stale_note: true,
            node_distribution: false,
            live_metrics: false,
            a11y_full_below: 200,
            a11y_margin: 0.5,
            wire_piece_length: 2.0,
        }
    }
}

/// `shape` written in `notation`.
pub fn shape_text(shape: &TensorType, notation: ShapeNotation) -> String {
    let dims = || shape.shape.iter().map(ToString::to_string);
    match notation {
        ShapeNotation::TypeAndShape => shape.to_string(),
        ShapeNotation::ShapeOnly if shape.shape.is_empty() => "1".to_owned(),
        ShapeNotation::ShapeOnly => dims().collect::<Vec<_>>().join(" \u{d7} "),
        ShapeNotation::Brackets => {
            format!("[{}] {}", dims().collect::<Vec<_>>().join(","), shape.dtype)
        }
    }
}
