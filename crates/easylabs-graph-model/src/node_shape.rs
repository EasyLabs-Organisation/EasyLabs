//! The shape of a node: its box and where its ports sit.

use crate::{BlockPorts, CanvasPoint, CanvasRect, CanvasVec};

/// The sizes of a node, in canvas units. Filled from the design tokens through
/// [`EditorConfig::from_sizing`](crate::EditorConfig::from_sizing).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NodeMetrics {
    /// The height of the title bar.
    pub header_height: f32,
    /// The height of one row of ports.
    pub row_height: f32,
    /// The smallest width of a node.
    pub min_width: f32,
    /// The drawn radius of a port.
    pub port_radius: f32,
    /// How far from its centre a port answers the pointer; at least `port_radius`.
    pub port_hit_radius: f32,
}

/// Where a node and its ports are on the canvas.
#[derive(Debug, Clone, PartialEq)]
pub struct NodeGeometry {
    /// The box of the node.
    pub rect: CanvasRect,
    /// The title bar, the top of the box.
    pub header: CanvasRect,
    /// The centre of every input on the left edge, top to bottom.
    pub inputs: Vec<(String, CanvasPoint)>,
    /// The centre of every output on the right edge, top to bottom.
    pub outputs: Vec<(String, CanvasPoint)>,
    /// The rows below the ports that hold the text of a problem, if the node has one:
    /// the bottom of the box, below the last row of ports.
    pub footer: Option<CanvasRect>,
}

impl NodeGeometry {
    /// The centre of the input with this name.
    pub fn input(&self, name: &str) -> Option<CanvasPoint> {
        find(&self.inputs, name)
    }

    /// The centre of the output with this name.
    pub fn output(&self, name: &str) -> Option<CanvasPoint> {
        find(&self.outputs, name)
    }
}

fn find(ports: &[(String, CanvasPoint)], name: &str) -> Option<CanvasPoint> {
    ports
        .iter()
        .find(|(port, _)| port == name)
        .map(|(_, point)| *point)
}

/// The shape of a node with `ports` whose top left corner is `at`.
///
/// `width` is the width the drawing layer measured for the texts of the node; the node is
/// never narrower than `metrics.min_width`. Below the title bar every row holds one input
/// on the left and one output on the right; there is at least one row.
pub fn layout_node(
    ports: &BlockPorts,
    at: CanvasPoint,
    width: f32,
    metrics: &NodeMetrics,
) -> NodeGeometry {
    layout_node_with_footer(ports, at, width, 0, metrics)
}

/// Like [`layout_node`], with `footer_rows` rows of `metrics.row_height` below the ports
/// for the text of a problem ([`NodeGeometry::footer`]); 0 gives no footer.
pub fn layout_node_with_footer(
    ports: &BlockPorts,
    at: CanvasPoint,
    width: f32,
    footer_rows: usize,
    metrics: &NodeMetrics,
) -> NodeGeometry {
    let width = if width.is_finite() {
        width.max(metrics.min_width)
    } else {
        metrics.min_width
    };
    let rows = ports.inputs.len().max(ports.outputs.len()).max(1);
    let ports_height = metrics.header_height + rows as f32 * metrics.row_height;
    let footer_height = footer_rows as f32 * metrics.row_height;
    let height = ports_height + footer_height;
    let rect = CanvasRect::from_min_size(at, CanvasVec::new(width, height));
    let footer = (footer_rows > 0).then(|| {
        CanvasRect::from_min_size(
            CanvasPoint::new(at.x, at.y + ports_height),
            CanvasVec::new(width, footer_height),
        )
    });
    let header = CanvasRect::from_min_size(at, CanvasVec::new(width, metrics.header_height));
    let row_y = |row: usize| at.y + metrics.header_height + (row as f32 + 0.5) * metrics.row_height;
    NodeGeometry {
        rect,
        header,
        inputs: ports
            .inputs
            .iter()
            .enumerate()
            .map(|(row, input)| (input.name.clone(), CanvasPoint::new(at.x, row_y(row))))
            .collect(),
        outputs: ports
            .outputs
            .iter()
            .enumerate()
            .map(|(row, output)| (output.clone(), CanvasPoint::new(at.x + width, row_y(row))))
            .collect(),
        footer,
    }
}

/// Where the fixed node "Model output" and its numbered slots are.
#[derive(Debug, Clone, PartialEq)]
pub struct OutputGeometry {
    /// The box of the node.
    pub rect: CanvasRect,
    /// The title bar.
    pub header: CanvasRect,
    /// The centre of every slot on the left edge: one per graph output and one more, free,
    /// to add an output.
    pub slots: Vec<CanvasPoint>,
}

/// The shape of the model output node with `outputs` graph outputs (plus one free slot)
/// whose top left corner is `at`.
pub fn layout_output_node(
    outputs: usize,
    at: CanvasPoint,
    width: f32,
    metrics: &NodeMetrics,
) -> OutputGeometry {
    let width = if width.is_finite() {
        width.max(metrics.min_width)
    } else {
        metrics.min_width
    };
    let slots = outputs + 1;
    let height = metrics.header_height + slots as f32 * metrics.row_height;
    OutputGeometry {
        rect: CanvasRect::from_min_size(at, CanvasVec::new(width, height)),
        header: CanvasRect::from_min_size(at, CanvasVec::new(width, metrics.header_height)),
        slots: (0..slots)
            .map(|slot| {
                let y = at.y + metrics.header_height + (slot as f32 + 0.5) * metrics.row_height;
                CanvasPoint::new(at.x, y)
            })
            .collect(),
    }
}
