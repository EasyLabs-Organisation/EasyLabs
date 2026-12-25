//! Automatic arrangement of a graph in layers from left to right, broken into lines.
//!
//! Every node stands one layer right of the furthest node it reads. A long row of layers is
//! broken into lines, one below the other like the lines of a text (`layout_lines`), so that a
//! whole model fits into a window. Within a line the nodes stand level with what they read, and
//! below the wires that pass them (`layout_rows`).

use crate::fast_hash::FastMap;
use crate::layout_lines::{Line, break_lines};
use crate::layout_rows::Rows;
use crate::{
    CanvasPoint, CanvasRect, CanvasVec, GraphDoc, NodeGeometry, NodeMetrics, OutputGeometry,
    PortCatalog, layout_node, layout_node_with_footer, layout_output_node,
};
use easylabs_ir::{Graph, NodeId};
use std::collections::{BTreeMap, HashMap};

/// The gaps between nodes in an automatic arrangement, in canvas units.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LayoutSpacing {
    /// Between two layers; default 80.
    pub column_gap: f32,
    /// Between two nodes of one layer; default 32.
    pub row_gap: f32,
    /// Between two lines; default 56. The wires into the next line run back in it.
    pub line_gap: f32,
}

impl Default for LayoutSpacing {
    fn default() -> Self {
        Self {
            column_gap: 80.0,
            row_gap: 32.0,
            line_gap: 56.0,
        }
    }
}

/// What the drawing layer measured for an automatic arrangement: the width of each node,
/// the rows below its ports for the text of a problem, and the widest text at a wire that
/// leaves it. Missing entries mean the smallest width, no footer and no text.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct MeasuredSizes {
    /// The width of each node, at least `NodeMetrics::min_width`.
    pub widths: HashMap<NodeId, f32>,
    /// The rows below the ports for the text of a problem.
    pub footer_rows: HashMap<NodeId, usize>,
    /// The room the widest text at a wire leaving the node needs between two layers, in
    /// canvas units, with its padding and the port markers at both ends.
    pub label_widths: HashMap<NodeId, f32>,
}

/// The number of ordering passes within the layers.
const ORDER_PASSES: usize = 4;

/// A place for every node of `graph`, with every node as wide as `metrics.min_width`.
///
/// See [`auto_layout_measured`].
pub fn auto_layout(
    graph: &Graph,
    catalog: &PortCatalog,
    metrics: &NodeMetrics,
    spacing: &LayoutSpacing,
) -> BTreeMap<NodeId, CanvasPoint> {
    auto_layout_measured(graph, catalog, metrics, spacing, &HashMap::new())
}

/// A place for every node of `graph`, with the widths the drawing layer measured.
///
/// Layers by longest path over the wired inputs: a node without wired inputs (one that
/// reads only from the data) stands in layer 0, every other node one layer right of the
/// furthest node it reads. Within each layer the nodes start in the order of their ids
/// and are then sorted by the mean position of the nodes they read (downward passes) and
/// of the nodes that read them (upward passes), four passes in all, ties by id.
///
/// The layers stand side by side. Where more than four of them (the model output counts as
/// one) make a long row, it is broken into lines, one below the other: only behind a layer of
/// one node that all wires to what follows start from, best where one of them passes other
/// nodes. These wires run back between the two lines ([`Lane`](crate::Lane)). The columns of
/// all lines stand below each other. A node stands level with the nodes it reads, and below a
/// wire that passes it; so no wire runs behind a node it does not belong to, unless too many
/// of them pass the same layer.
///
/// The result depends only on ids and wiring, not on the order of the node list, and is
/// the same on every run. In a graph with a cycle the nodes on or behind the cycle are
/// placed in list order, each one layer right of the furthest node it reads that is
/// already placed.
pub fn auto_layout_measured(
    graph: &Graph,
    catalog: &PortCatalog,
    metrics: &NodeMetrics,
    spacing: &LayoutSpacing,
    widths: &HashMap<NodeId, f32>,
) -> BTreeMap<NodeId, CanvasPoint> {
    let sizes = MeasuredSizes {
        widths: widths.clone(),
        ..MeasuredSizes::default()
    };
    auto_layout_sized(graph, catalog, metrics, spacing, &sizes)
}

/// A place for every node of `graph`, with everything the drawing layer measured: the
/// widths of the nodes, the rows of their problem texts, and the texts at their wires.
///
/// As [`auto_layout_measured`]; in addition, the gap after a layer is the larger of
/// `spacing.column_gap` and the room the widest text at a wire leaving one of its nodes
/// needs ([`MeasuredSizes::label_widths`]), so that the tensor shapes fit between the
/// nodes, and a node with a problem text is as tall as it is drawn.
pub fn auto_layout_sized(
    graph: &Graph,
    catalog: &PortCatalog,
    metrics: &NodeMetrics,
    spacing: &LayoutSpacing,
    sizes: &MeasuredSizes,
) -> BTreeMap<NodeId, CanvasPoint> {
    let wiring = Wiring::of(graph);
    let layered = wiring.layered(graph, catalog, metrics, sizes);
    let lines = break_lines(&layered);
    let label_room = |node: usize| {
        let room = sizes.label_widths.get(wiring.ids[node]).copied();
        room.filter(|width| width.is_finite()).unwrap_or(0.0)
    };
    // The columns are the same in every line: as wide as the widest node in any of them.
    let count = lines.iter().map(|line| line.columns).max().unwrap_or(0);
    let mut widest = vec![0.0f32; count];
    let mut gaps = vec![spacing.column_gap; count];
    for line in &lines {
        for (layer, nodes) in layered.layers_of(line) {
            let column = line.column_of(layer);
            for node in nodes {
                widest[column] = widest[column].max(layered.shapes[*node].rect.width());
                gaps[column] = gaps[column].max(label_room(*node));
            }
        }
    }
    let mut columns = Vec::with_capacity(count);
    let mut left = 0.0;
    for (width, gap) in widest.into_iter().zip(gaps) {
        columns.push((left, left + width));
        left += width + gap;
    }
    let rows = Rows::new(&layered, &columns, spacing.row_gap);
    let mut heights = vec![0.0f32; wiring.ids.len()];
    let mut places = BTreeMap::new();
    let mut top = 0.0;
    for line in &lines {
        let height = rows.place(line, &mut heights);
        for (layer, nodes) in layered.layers_of(line) {
            let (left, _) = columns[line.column_of(layer)];
            for node in nodes {
                let at = CanvasPoint::new(left, (top + heights[*node]).round());
                places.insert(wiring.ids[*node].clone(), at);
            }
        }
        top += height + spacing.line_gap;
    }
    places
}

/// The layer of every node of `graph`, as in [`auto_layout_measured`].
pub(crate) fn layers_of(graph: &Graph) -> FastMap<&NodeId, usize> {
    let wiring = Wiring::of(graph);
    let layer = layers(&wiring);
    wiring.ids.into_iter().zip(layer).collect()
}

/// The graph as numbers: node `i` is `ids[i]` (the first of a repeated id).
struct Wiring<'a> {
    ids: Vec<&'a NodeId>,
    index: FastMap<&'a NodeId, usize>,
    /// The distinct nodes each node reads, without itself.
    sources: Vec<Vec<usize>>,
    /// The distinct nodes that read each node, without itself.
    readers: Vec<Vec<usize>>,
}

/// A wire between two nodes, or into the model output node.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Link {
    /// The node it reads.
    pub(crate) from: usize,
    /// The output of that node, by its number.
    pub(crate) port: usize,
    /// The node that reads it.
    pub(crate) to: usize,
    /// How far below the top of its node it leaves.
    pub(crate) leaves: f32,
    /// How far below the top of its node it enters.
    pub(crate) enters: f32,
}

/// The graph in layers. Nodes are numbers; the number after the last one is the model output
/// node, which has no place of its own here: it stands beside what it reads.
pub(crate) struct Layered {
    /// The shape of every node, at the origin of the canvas.
    pub(crate) shapes: Vec<NodeGeometry>,
    /// The shape of the model output node, at the origin as well.
    pub(crate) output_shape: OutputGeometry,
    /// Every wire between two nodes and into the model output.
    pub(crate) links: Vec<Link>,
    /// The layer of every node and, as the last one, of the model output.
    pub(crate) layer: Vec<usize>,
    /// The nodes of every layer, from top to bottom.
    pub(crate) members: Vec<Vec<usize>>,
}

impl Layered {
    /// The number of the model output node.
    pub(crate) fn output(&self) -> usize {
        self.shapes.len()
    }

    /// The layers of `line` that hold nodes, each with its nodes.
    pub(crate) fn layers_of(&self, line: &Line) -> impl Iterator<Item = (usize, &[usize])> {
        let layers = line.layers.clone();
        layers.filter_map(move |layer| Some((layer, self.members.get(layer)?.as_slice())))
    }
}

impl<'a> Wiring<'a> {
    fn of(graph: &'a Graph) -> Self {
        let mut index: FastMap<&NodeId, usize> = FastMap::default();
        let mut ids = Vec::with_capacity(graph.nodes.len());
        for node in &graph.nodes {
            if !index.contains_key(&node.id) {
                index.insert(&node.id, ids.len());
                ids.push(&node.id);
            }
        }
        let mut sources = vec![Vec::new(); ids.len()];
        let mut readers = vec![Vec::new(); ids.len()];
        for node in &graph.nodes {
            let Some(&target) = index.get(&node.id) else {
                continue;
            };
            for source in node.inputs.values() {
                if let Some(&from) = index.get(&source.node)
                    && from != target
                    && !sources[target].contains(&from)
                {
                    sources[target].push(from);
                    readers[from].push(target);
                }
            }
        }
        Self {
            ids,
            index,
            sources,
            readers,
        }
    }

    /// The nodes in their layers, with their shapes and the wires between them.
    fn layered(
        &self,
        graph: &Graph,
        catalog: &PortCatalog,
        metrics: &NodeMetrics,
        sizes: &MeasuredSizes,
    ) -> Layered {
        let mut layer = layers(self);
        let mut members: Vec<Vec<usize>> = Vec::new();
        for (node, layer) in layer.iter().enumerate() {
            if members.len() <= *layer {
                members.resize_with(*layer + 1, Vec::new);
            }
            members[*layer].push(node);
        }
        for nodes in &mut members {
            nodes.sort_by(|a, b| self.ids[*a].cmp(self.ids[*b]));
        }
        order_layers(self, &mut members);
        let shapes = self.shapes(graph, catalog, metrics, sizes);
        let links = self.links(graph, &shapes);
        let output = shapes.len();
        let read = links.iter().filter(|link| link.to == output);
        let behind = read.map(|link| layer[link.from] + 1).max();
        layer.push(behind.unwrap_or(members.len()));
        let output_shape =
            layout_output_node(graph.outputs.len(), CanvasPoint::default(), 0.0, metrics);
        Layered {
            shapes,
            output_shape,
            links,
            layer,
            members,
        }
    }

    fn shapes(
        &self,
        graph: &Graph,
        catalog: &PortCatalog,
        metrics: &NodeMetrics,
        sizes: &MeasuredSizes,
    ) -> Vec<NodeGeometry> {
        let mut shapes = Vec::with_capacity(self.ids.len());
        for node in &graph.nodes {
            // Only the first of a repeated id.
            if self.index.get(&node.id) != Some(&shapes.len()) {
                continue;
            }
            let width = sizes.widths.get(&node.id).copied();
            let footer = sizes.footer_rows.get(&node.id).copied().unwrap_or(0);
            shapes.push(layout_node_with_footer(
                &catalog.ports_of(node, graph),
                CanvasPoint::default(),
                width.unwrap_or(metrics.min_width),
                footer,
                metrics,
            ));
        }
        shapes
    }

    fn links(&self, graph: &Graph, shapes: &[NodeGeometry]) -> Vec<Link> {
        // A port the block does not have is drawn at the title bar.
        let output_at = |node: usize, port: &str| {
            let shape = &shapes[node];
            let found = shape.outputs.iter().position(|(name, _)| name == port);
            found.map_or((shape.outputs.len(), shape.header.center().y), |row| {
                (row, shape.outputs[row].1.y)
            })
        };
        let mut links = Vec::new();
        for node in &graph.nodes {
            let Some(&to) = self.index.get(&node.id) else {
                continue;
            };
            for (input, source) in &node.inputs {
                let Some(&from) = self.index.get(&source.node) else {
                    continue;
                };
                if from == to {
                    continue;
                }
                let shape = &shapes[to];
                let enters = shape.input(input).unwrap_or(shape.header.center()).y;
                let (port, leaves) = output_at(from, &source.port);
                links.push(Link {
                    from,
                    port,
                    to,
                    leaves,
                    enters,
                });
            }
        }
        for source in &graph.outputs {
            if let Some(&from) = self.index.get(&source.node) {
                let (port, leaves) = output_at(from, &source.port);
                links.push(Link {
                    from,
                    port,
                    to: shapes.len(),
                    leaves,
                    enters: leaves,
                });
            }
        }
        links
    }
}

/// The layer of every node by longest path; see [`auto_layout_measured`] for cycles.
fn layers(wiring: &Wiring<'_>) -> Vec<usize> {
    let count = wiring.ids.len();
    let mut layer = vec![0usize; count];
    let mut waiting: Vec<usize> = wiring.sources.iter().map(Vec::len).collect();
    let mut placed = vec![false; count];
    let mut ready: Vec<usize> = (0..count).filter(|node| waiting[*node] == 0).collect();
    while let Some(node) = ready.pop() {
        placed[node] = true;
        for &reader in &wiring.readers[node] {
            layer[reader] = layer[reader].max(layer[node] + 1);
            waiting[reader] -= 1;
            if waiting[reader] == 0 {
                ready.push(reader);
            }
        }
    }
    for node in 0..count {
        if !placed[node] {
            layer[node] = wiring.sources[node]
                .iter()
                .filter(|source| placed[**source])
                .map(|source| layer[*source] + 1)
                .max()
                .unwrap_or(0);
            placed[node] = true;
        }
    }
    layer
}

/// Sorts every layer by the mean position of the neighbours in the other layers.
fn order_layers(wiring: &Wiring<'_>, columns: &mut [Vec<usize>]) {
    let mut row = vec![0usize; wiring.ids.len()];
    for column in columns.iter() {
        for (place, node) in column.iter().enumerate() {
            row[*node] = place;
        }
    }
    for pass in 0..ORDER_PASSES {
        let downward = pass.is_multiple_of(2);
        let neighbours = if downward {
            &wiring.sources
        } else {
            &wiring.readers
        };
        let order: Vec<usize> = if downward {
            (1..columns.len()).collect()
        } else {
            (0..columns.len().saturating_sub(1)).rev().collect()
        };
        for index in order {
            let column = &mut columns[index];
            let key = |node: usize| {
                let around = &neighbours[node];
                if around.is_empty() {
                    row[node] as f32
                } else {
                    around.iter().map(|other| row[*other] as f32).sum::<f32>() / around.len() as f32
                }
            };
            let mut keyed: Vec<(f32, usize)> =
                column.iter().map(|node| (key(*node), *node)).collect();
            keyed.sort_by(|a, b| {
                a.0.total_cmp(&b.0)
                    .then_with(|| wiring.ids[a.1].cmp(wiring.ids[b.1]))
            });
            *column = keyed.into_iter().map(|(_, node)| node).collect();
            for (place, node) in column.iter().enumerate() {
                row[*node] = place;
            }
        }
    }
}

impl GraphDoc {
    /// Gives every node without a place one; returns how many nodes were placed. No step of
    /// the history: meant for opening a document (see [`GraphDoc::place_unrecorded`]).
    ///
    /// Without any placed node, the whole graph is arranged by [`auto_layout`]. Otherwise
    /// the nodes without a place keep their arrangement among each other from
    /// [`auto_layout`] and are moved as a block one column gap right of the placed nodes;
    /// placed nodes stay where they are.
    pub fn place_unplaced(
        &mut self,
        catalog: &PortCatalog,
        metrics: &NodeMetrics,
        spacing: &LayoutSpacing,
    ) -> usize {
        let unplaced: Vec<NodeId> = self
            .graph()
            .nodes
            .iter()
            .filter(|node| self.position(&node.id).is_none())
            .map(|node| node.id.clone())
            .collect();
        if unplaced.is_empty() {
            return 0;
        }
        let rect_of = |doc: &GraphDoc, id: &NodeId| {
            let node = doc.node(id)?;
            let at = doc.position(id)?;
            let ports = catalog.ports_of(node, doc.graph());
            Some(layout_node(&ports, at, metrics.min_width, metrics).rect)
        };
        let placed_bounds = self
            .graph()
            .nodes
            .iter()
            .filter_map(|node| rect_of(self, &node.id))
            .reduce(|all, rect| all.union(rect));
        let arranged = auto_layout(self.graph(), catalog, metrics, spacing);
        let picked: Vec<(NodeId, CanvasPoint)> = unplaced
            .iter()
            .filter_map(|id| arranged.get(id).map(|place| (id.clone(), *place)))
            .collect();
        let offset = match (
            placed_bounds,
            CanvasRect::around(picked.iter().map(|(_, place)| *place)),
        ) {
            (Some(content), Some(block)) => CanvasVec::new(
                content.max.x + spacing.column_gap - block.min.x,
                content.min.y - block.min.y,
            ),
            _ => CanvasVec::default(),
        };
        let count = picked.len();
        self.place_unrecorded(
            picked.into_iter().map(|(id, place)| (id, place + offset)),
            None,
        );
        count
    }
}
