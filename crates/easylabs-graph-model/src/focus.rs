//! The keyboard focus inside the canvas, and how the arrow keys move it.

use crate::{
    CanvasPoint, Direction, GeometryCache, GraphDoc, PortAddr, PortCatalog, WireEnd, WireId,
};
use easylabs_ir::NodeId;

/// What has the keyboard focus inside the canvas.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Focus {
    /// Nothing: the canvas itself.
    #[default]
    None,
    /// A node.
    Node(NodeId),
    /// A port of a node.
    Port(PortAddr),
    /// A wire.
    Wire(WireId),
    /// A slot of the model output node; the one after the last graph output is free.
    OutputSlot(usize),
}

impl Focus {
    /// The node the focus is on or in.
    pub fn node(&self) -> Option<&NodeId> {
        match self {
            Self::Node(node) => Some(node),
            Self::Port(port) => Some(port.node()),
            Self::None | Self::Wire(_) | Self::OutputSlot(_) => None,
        }
    }

    /// Whether the focus still points at something of `doc`.
    pub fn exists_in(&self, doc: &GraphDoc, catalog: &PortCatalog) -> bool {
        match self {
            Self::None => true,
            Self::Node(node) => doc.contains(node),
            Self::Port(port) => ports_of_node(doc, catalog, port.node()).contains(port),
            Self::Wire(wire) => doc.source_of(&wire.0).is_some(),
            Self::OutputSlot(position) => *position <= doc.graph().outputs.len(),
        }
    }
}

/// The ports of a node in the order Tab and the arrows walk them: inputs top to bottom,
/// then outputs top to bottom.
pub fn ports_of_node(doc: &GraphDoc, catalog: &PortCatalog, node: &NodeId) -> Vec<PortAddr> {
    let Some(found) = doc.node(node) else {
        return Vec::new();
    };
    let ports = catalog.ports_of(found, doc.graph());
    let inputs = ports.inputs.iter().map(|input| PortAddr::Input {
        node: node.clone(),
        input: input.name.clone(),
    });
    let outputs = ports.outputs.iter().map(|output| PortAddr::Output {
        node: node.clone(),
        port: output.clone(),
    });
    inputs.chain(outputs).collect()
}

/// The nearest node in `direction` from the centre `from`: among the nodes whose centre
/// lies within 60 degrees of the direction, the closest; on equal distance the earlier in
/// the node list. `except` is never chosen.
pub fn nearest_in_direction(
    doc: &GraphDoc,
    cache: &GeometryCache,
    from: CanvasPoint,
    direction: Direction,
    except: Option<&NodeId>,
) -> Option<NodeId> {
    let (dx, dy) = direction.unit();
    // cos 60° = 0.5: within the cone, the part along the direction is at least half of the
    // distance.
    let cone = 0.5;
    let mut best: Option<(f32, &NodeId)> = None;
    for node in &doc.graph().nodes {
        if Some(&node.id) == except {
            continue;
        }
        let Some(shape) = cache.node(&node.id) else {
            continue;
        };
        let offset = shape.rect.center() - from;
        let distance = offset.length();
        let along = offset.x * dx + offset.y * dy;
        if distance <= 0.0 || along < cone * distance {
            continue;
        }
        if best.is_none_or(|(nearest, _)| distance < nearest) {
            best = Some((distance, &node.id));
        }
    }
    best.map(|(_, node)| node.clone())
}

/// The node at the other end of a wire of `node`: right of it the first that reads it, left of
/// it the last that it reads, in the order in which they stand along the flow. So the arrow
/// keys follow a wire from the end of a line to the beginning of the next, where no node
/// stands in their direction.
pub fn along_a_wire(
    doc: &GraphDoc,
    cache: &GeometryCache,
    node: &NodeId,
    direction: Direction,
) -> Option<NodeId> {
    let place = |node: &NodeId| cache.node(node).map(|shape| shape.rect.min.x);
    let placed = |found: NodeId| Some((place(&found)?, found));
    let found = match direction {
        Direction::Right => doc
            .readers_of(node)
            .into_iter()
            .filter_map(|(end, _)| match end {
                WireEnd::Input { node, .. } => placed(node),
                WireEnd::GraphOutput { .. } => None,
            })
            .min_by(|a, b| a.0.total_cmp(&b.0)),
        Direction::Left => doc
            .node(node)?
            .inputs
            .values()
            .filter_map(|source| placed(source.node.clone()))
            .max_by(|a, b| a.0.total_cmp(&b.0)),
        Direction::Up | Direction::Down => None,
    };
    found.map(|(_, found)| found).filter(|found| found != node)
}
