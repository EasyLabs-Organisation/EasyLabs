//! Where every node stands in space: layer along the flow, place across it, height from
//! the size of its output.

use crate::{Annotations, DocStamp, FlowDirection, GraphDoc, PortCatalog};
use easylabs_ir::{BlockId, Dim, NodeId, PortRef, TensorType};
use std::collections::{HashMap, VecDeque};

/// Width and depth of every box, in units of space. Every box has the same footprint, so
/// that boxes on the grid can be sorted from back to front by their place alone.
pub const FOOTPRINT: f32 = 2.0;
/// Distance between the middles of two layers along the flow.
pub const LAYER_PITCH: f32 = 3.5;
/// Distance between the middles of two boxes of one layer.
pub const LANE_PITCH: f32 = 3.0;
/// The height of a box whose output holds one value, and of a box of unknown size.
pub const MIN_HEIGHT: f32 = 0.5;
/// The height no box exceeds, however large its output.
pub const MAX_HEIGHT: f32 = 6.0;
/// How much a box grows each time the number of values in its output doubles.
pub const HEIGHT_PER_DOUBLING: f32 = 0.25;

/// A point or a direction in space: `x` along the flow, `y` up, `z` across.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Vec3 {
    /// Along the flow.
    pub x: f32,
    /// Up.
    pub y: f32,
    /// Across the flow.
    pub z: f32,
}

impl Vec3 {
    /// The point `x`, `y`, `z`.
    pub const fn new(x: f32, y: f32, z: f32) -> Self {
        Self { x, y, z }
    }

    /// Whether every coordinate is finite.
    pub fn is_finite(self) -> bool {
        self.x.is_finite() && self.y.is_finite() && self.z.is_finite()
    }

    /// The dot product.
    pub fn dot(self, other: Self) -> f32 {
        self.x * other.x + self.y * other.y + self.z * other.z
    }

    /// The point halfway to `other`.
    pub fn midpoint(self, other: Self) -> Self {
        Self::new(
            (self.x + other.x) * 0.5,
            (self.y + other.y) * 0.5,
            (self.z + other.z) * 0.5,
        )
    }
}

/// What the height of a box says.
#[derive(Debug, Clone, PartialEq)]
pub enum SpaceSize {
    /// The check found the shape of an output of the node.
    Known {
        /// The output whose shape sets the height.
        output: String,
        /// Its shape.
        shape: TensorType,
        /// The base-2 logarithm of the number of values on its fixed axes. Axes the data
        /// decides (such as `batch` or `seq`) do not count; an axis of length 0 counts as 1.
        log2_values: f64,
        /// How many axes the data decides.
        open_axes: usize,
    },
    /// There is no current check: the size is not known yet.
    Unchecked,
    /// The current check has no shape for any output of the node.
    NoShape,
}

/// The height of a box whose output holds `2^log2_values` values: [`MIN_HEIGHT`] plus
/// [`HEIGHT_PER_DOUBLING`] per doubling, never above [`MAX_HEIGHT`]. A value that is not a
/// number gives [`MIN_HEIGHT`].
pub fn box_height(log2_values: f64) -> f32 {
    if !log2_values.is_finite() || log2_values <= 0.0 {
        return MIN_HEIGHT;
    }
    let grown = f64::from(MIN_HEIGHT) + f64::from(HEIGHT_PER_DOUBLING) * log2_values;
    // Bounded to a small range before the conversion, so it is exact enough and finite.
    grown.min(f64::from(MAX_HEIGHT)) as f32
}

/// One node as a box.
#[derive(Debug, Clone, PartialEq)]
pub struct SpaceNode {
    /// The node.
    pub id: NodeId,
    /// Its place in the node list of the graph.
    pub graph_index: usize,
    /// Its block.
    pub block: BlockId,
    /// The title of the block, or the block id for a block the catalog does not know.
    pub title: String,
    /// Its layer along the flow, from 0.
    pub layer: usize,
    /// Its place within the layer, from 0.
    pub lane: usize,
    /// How many nodes its layer holds.
    pub lanes: usize,
    /// Whether it lies on a cycle of wires (or reads from one): such nodes come after the
    /// last ordinary layer.
    pub on_cycle: bool,
    /// The middle of its footprint on the ground.
    pub ground: Vec3,
    /// Its height.
    pub height: f32,
    /// What the height says.
    pub size: SpaceSize,
}

impl SpaceNode {
    /// The smallest corner of the box.
    pub fn min(&self) -> Vec3 {
        let half = FOOTPRINT * 0.5;
        Vec3::new(self.ground.x - half, 0.0, self.ground.z - half)
    }

    /// The largest corner of the box.
    pub fn max(&self) -> Vec3 {
        let half = FOOTPRINT * 0.5;
        Vec3::new(self.ground.x + half, self.height, self.ground.z + half)
    }

    /// The middle of the box.
    pub fn center(&self) -> Vec3 {
        Vec3::new(self.ground.x, self.height * 0.5, self.ground.z)
    }
}

/// One wire between two boxes: from the node at index `from` to the node at index `to` of
/// [`SpaceLayout::nodes`]. Several wires between the same two nodes are one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SpaceWire {
    /// The node that writes.
    pub from: usize,
    /// The node that reads.
    pub to: usize,
}

/// One group of the document as a hull around its members (and the members of its inner
/// groups).
#[derive(Debug, Clone, PartialEq)]
pub struct SpaceGroup {
    /// The id of the group.
    pub id: String,
    /// Its title.
    pub title: String,
    /// How many nodes it holds, with those of its inner groups.
    pub members: usize,
    /// How many levels of groups lie inside it (0: none). Outer hulls keep more room.
    pub inner_levels: usize,
    /// The smallest corner of the hull.
    pub min: Vec3,
    /// The largest corner of the hull.
    pub max: Vec3,
}

/// What a layout was made from: the document revision, the check it used (if any) and the
/// ports and titles the catalog knew. A layout whose key differs is made again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SpaceKey {
    /// The document and its revision.
    pub doc: DocStamp,
    /// The stamp of the check whose shapes were used.
    pub check: Option<DocStamp>,
    /// The ports and titles the catalog knew ([`PortCatalog::stamp`]).
    pub catalog: u64,
}

impl SpaceKey {
    /// The key of a layout of `doc` with `annotations` (used only when current) and
    /// `catalog`.
    pub fn of(doc: &GraphDoc, catalog: &PortCatalog, annotations: Option<&Annotations>) -> Self {
        Self {
            doc: doc.stamp(),
            check: annotations
                .filter(|found| found.is_current(doc))
                .map(|found| found.stamp),
            catalog: catalog.stamp(),
        }
    }
}

/// Every node of a document as a box in space, in the order of the flow: by layer, then
/// by place in the layer.
#[derive(Debug, Clone, PartialEq)]
pub struct SpaceLayout {
    /// What the layout was made from.
    pub key: SpaceKey,
    /// The boxes, by layer and place.
    pub nodes: Vec<SpaceNode>,
    /// The wires between them.
    pub wires: Vec<SpaceWire>,
    /// The groups as hulls, in the order of the layout file; groups without a node are
    /// left out.
    pub groups: Vec<SpaceGroup>,
    /// How many layers there are, the one of the nodes on cycles included.
    pub layers: usize,
    /// The middle of everything.
    pub center: Vec3,
    /// Half the diagonal of the box around everything; at least 1.
    pub radius: f32,
    /// The smallest corner of the box around everything (the origin without nodes).
    pub low: Vec3,
    /// The largest corner of the box around everything (the origin without nodes).
    pub high: Vec3,
    index: HashMap<NodeId, usize>,
}

impl SpaceLayout {
    /// The layout of `doc`. The shapes of `annotations` set the heights only when they are
    /// current for `doc`; `catalog` names the outputs and titles of the blocks.
    pub fn build(doc: &GraphDoc, catalog: &PortCatalog, annotations: Option<&Annotations>) -> Self {
        let key = SpaceKey::of(doc, catalog, annotations);
        let annotations = annotations.filter(|found| found.is_current(doc));
        let graph = doc.graph();
        let count = graph.nodes.len();
        let by_id: HashMap<&NodeId, usize> = graph
            .nodes
            .iter()
            .enumerate()
            .map(|(index, node)| (&node.id, index))
            .collect();

        // Sources of every node, without repeats, unknown nodes or the node itself.
        let mut sources: Vec<Vec<usize>> = Vec::with_capacity(count);
        for (index, node) in graph.nodes.iter().enumerate() {
            let mut from: Vec<usize> = node
                .inputs
                .values()
                .filter_map(|source| by_id.get(&source.node).copied())
                .filter(|source| *source != index)
                .collect();
            from.sort_unstable();
            from.dedup();
            sources.push(from);
        }
        let layer_of = layers_of(&sources);
        let ordinary = layer_of.iter().flatten().map(|layer| layer + 1).max();
        let cycle_layer = ordinary.unwrap_or(0);
        let layers = if layer_of.iter().any(Option::is_none) {
            cycle_layer + 1
        } else {
            cycle_layer
        };

        // Order within a layer: across the flow as on the flat canvas, then by list order.
        let flow = doc.flow();
        let across: Vec<f32> = graph
            .nodes
            .iter()
            .map(|node| match (doc.position(&node.id), flow) {
                (Some(at), FlowDirection::LeftToRight) => at.y,
                (Some(at), FlowDirection::TopToBottom) => at.x,
                (None, _) => f32::MAX,
            })
            .collect();
        let mut order: Vec<usize> = (0..count).collect();
        order.sort_by(|a, b| {
            let layer_a = layer_of[*a].unwrap_or(cycle_layer);
            let layer_b = layer_of[*b].unwrap_or(cycle_layer);
            layer_a
                .cmp(&layer_b)
                .then(across[*a].total_cmp(&across[*b]))
                .then(a.cmp(b))
        });

        let mut lanes_in = vec![0usize; layers.max(1)];
        for index in &order {
            lanes_in[layer_of[*index].unwrap_or(cycle_layer)] += 1;
        }
        let middle_layer = (layers.max(1) - 1) as f32 * 0.5;
        let mut next_lane = vec![0usize; layers.max(1)];
        let mut nodes = Vec::with_capacity(count);
        let mut index = HashMap::with_capacity(count);
        // The place in `nodes` of every node, by its place in the node list of the graph.
        let mut placed_at = vec![0usize; count];
        for graph_index in order {
            let node = &graph.nodes[graph_index];
            let layer = layer_of[graph_index].unwrap_or(cycle_layer);
            let lane = next_lane[layer];
            next_lane[layer] += 1;
            let lanes = lanes_in[layer];
            let size = size_of(node, graph, catalog, annotations);
            let height = match &size {
                SpaceSize::Known { log2_values, .. } => box_height(*log2_values),
                SpaceSize::Unchecked | SpaceSize::NoShape => MIN_HEIGHT,
            };
            let title = catalog
                .get(&node.block)
                .map_or_else(|| node.block.to_string(), |ports| ports.title.clone());
            // Places across lie on one grid for all layers (no half steps), so that two
            // boxes are either in one row or a whole pitch apart: the order from back to
            // front then follows from the places alone.
            let ground = Vec3::new(
                (layer as f32 - middle_layer) * LAYER_PITCH,
                0.0,
                (lane as f32 - (lanes / 2) as f32) * LANE_PITCH,
            );
            index.insert(node.id.clone(), nodes.len());
            placed_at[graph_index] = nodes.len();
            nodes.push(SpaceNode {
                id: node.id.clone(),
                graph_index,
                block: node.block.clone(),
                title,
                layer,
                lane,
                lanes,
                on_cycle: layer_of[graph_index].is_none(),
                ground,
                height,
                size,
            });
        }

        let mut wires = Vec::new();
        for (to, node) in nodes.iter().enumerate() {
            let mut from: Vec<usize> = sources[node.graph_index]
                .iter()
                .map(|source| placed_at[*source])
                .collect();
            from.sort_unstable();
            for from in from {
                wires.push(SpaceWire { from, to });
            }
        }

        let groups = hulls(doc, &nodes, &index);
        let (low, high) = bounds(&nodes, &groups);
        let center = low.midpoint(high);
        let diagonal = Vec3::new(high.x - low.x, high.y - low.y, high.z - low.z);
        let radius = (diagonal.dot(diagonal).sqrt() * 0.5).max(1.0);
        Self {
            key,
            nodes,
            wires,
            groups,
            layers,
            center,
            radius,
            low,
            high,
            index,
        }
    }

    /// Whether the layout was made from `doc` as it is now, with `annotations` and
    /// `catalog`.
    pub fn is_current(
        &self,
        doc: &GraphDoc,
        catalog: &PortCatalog,
        annotations: Option<&Annotations>,
    ) -> bool {
        self.key == SpaceKey::of(doc, catalog, annotations)
    }

    /// The index in [`SpaceLayout::nodes`] of the node `id`.
    pub fn position_of(&self, id: &NodeId) -> Option<usize> {
        self.index.get(id).copied()
    }

    /// The node after (`forward`) or before `current` in the order of the flow, wrapping
    /// around; the first (or last) node when there is no current one. `None` without nodes.
    pub fn step(&self, current: Option<usize>, forward: bool) -> Option<usize> {
        let count = self.nodes.len();
        if count == 0 {
            return None;
        }
        Some(match current.filter(|at| *at < count) {
            None if forward => 0,
            None => count - 1,
            Some(at) if forward => (at + 1) % count,
            Some(at) => (at + count - 1) % count,
        })
    }
}

/// The layer of every node: the length of the longest chain of wires that leads to it from
/// a node without inputs. Nodes on a cycle, or reading from one, get `None`. Kahn's method,
/// in a loop.
fn layers_of(sources: &[Vec<usize>]) -> Vec<Option<usize>> {
    let count = sources.len();
    let mut readers: Vec<Vec<usize>> = vec![Vec::new(); count];
    let mut waiting: Vec<usize> = Vec::with_capacity(count);
    for (node, from) in sources.iter().enumerate() {
        waiting.push(from.len());
        for source in from {
            readers[*source].push(node);
        }
    }
    let mut layer: Vec<Option<usize>> = vec![None; count];
    let mut ready: VecDeque<usize> = VecDeque::new();
    for node in 0..count {
        if waiting[node] == 0 {
            layer[node] = Some(0);
            ready.push_back(node);
        }
    }
    let mut depth = vec![0usize; count];
    while let Some(node) = ready.pop_front() {
        let next = depth[node] + 1;
        for reader in &readers[node] {
            depth[*reader] = depth[*reader].max(next);
            waiting[*reader] -= 1;
            if waiting[*reader] == 0 {
                layer[*reader] = Some(depth[*reader]);
                ready.push_back(*reader);
            }
        }
    }
    layer
}

/// What the check says about the size of `node`: the shape of its first output (in the
/// order of the block) that has one, else of any port of the node that has one.
fn size_of(
    node: &easylabs_ir::Node,
    graph: &easylabs_ir::Graph,
    catalog: &PortCatalog,
    annotations: Option<&Annotations>,
) -> SpaceSize {
    let Some(annotations) = annotations else {
        return SpaceSize::Unchecked;
    };
    let ports = catalog.ports_of(node, graph);
    let named = ports.outputs.iter().find_map(|output| {
        let port = PortRef {
            node: node.id.clone(),
            port: output.clone(),
        };
        annotations
            .shape_of(&port)
            .map(|shape| (output.clone(), shape))
    });
    let found = named.or_else(|| {
        let first = PortRef {
            node: node.id.clone(),
            port: String::new(),
        };
        annotations
            .port_types
            .range(first..)
            .next()
            .filter(|(port, _)| port.node == node.id)
            .map(|(port, shape)| (port.port.clone(), shape))
    });
    let Some((output, shape)) = found else {
        return SpaceSize::NoShape;
    };
    // Summed as logarithms, so that no product of lengths can overflow: an axis is at most
    // `usize::MAX` long, its logarithm at most 64.
    let mut log2_values = 0.0f64;
    let mut open_axes = 0;
    for dim in &shape.shape {
        match dim {
            Dim::Fixed(length) => log2_values += ((*length).max(1) as f64).log2(),
            Dim::Symbol(_) => open_axes += 1,
        }
    }
    SpaceSize::Known {
        output,
        shape: shape.clone(),
        log2_values,
        open_axes,
    }
}

/// The hulls of the groups that hold at least one node. Outer hulls keep more room, so
/// that the hull of an inner group stays inside.
fn hulls(doc: &GraphDoc, nodes: &[SpaceNode], index: &HashMap<NodeId, usize>) -> Vec<SpaceGroup> {
    let groups = doc.groups();
    // Levels of groups inside each group: walk up from every group (the chain is bounded
    // by the number of groups) and raise the count of every group around it.
    let mut inner_levels: HashMap<&str, usize> = HashMap::new();
    for group in groups {
        for (steps, outer) in doc.group_chain(&group.id).into_iter().enumerate() {
            let level = inner_levels.entry(outer.id.as_str()).or_insert(0);
            *level = (*level).max(steps);
        }
    }
    let mut hulls = Vec::new();
    for group in groups {
        let members: Vec<usize> = doc
            .group_nodes(&group.id)
            .iter()
            .filter_map(|node| index.get(node).copied())
            .collect();
        let Some(first) = members.first() else {
            continue;
        };
        let mut min = nodes[*first].min();
        let mut max = nodes[*first].max();
        for member in &members {
            let (low, high) = (nodes[*member].min(), nodes[*member].max());
            min = Vec3::new(min.x.min(low.x), min.y.min(low.y), min.z.min(low.z));
            max = Vec3::new(max.x.max(high.x), max.y.max(high.y), max.z.max(high.z));
        }
        let levels = inner_levels.get(group.id.as_str()).copied().unwrap_or(0);
        // Bounded so that deep nesting cannot push hulls far out.
        let pad = 0.3 + 0.3 * levels.min(8) as f32;
        hulls.push(SpaceGroup {
            id: group.id.clone(),
            title: group.title.clone(),
            members: members.len(),
            inner_levels: levels,
            min: Vec3::new(min.x - pad, 0.0, min.z - pad),
            max: Vec3::new(max.x + pad, max.y + pad, max.z + pad),
        });
    }
    hulls
}

/// The corners of the box around every box and hull; the origin without nodes.
fn bounds(nodes: &[SpaceNode], groups: &[SpaceGroup]) -> (Vec3, Vec3) {
    let corners = nodes
        .iter()
        .flat_map(|node| [node.min(), node.max()])
        .chain(groups.iter().flat_map(|group| [group.min, group.max]));
    let mut found: Option<(Vec3, Vec3)> = None;
    for corner in corners {
        let (low, high) = found.unwrap_or((corner, corner));
        found = Some((
            Vec3::new(
                low.x.min(corner.x),
                low.y.min(corner.y),
                low.z.min(corner.z),
            ),
            Vec3::new(
                high.x.max(corner.x),
                high.y.max(corner.y),
                high.z.max(corner.z),
            ),
        ));
    }
    let Some((low, high)) = found else {
        return (Vec3::default(), Vec3::default());
    };
    (low, high)
}
