//! Places for the nodes an arrangement does not know, among those it does.

use crate::autolayout::layers_of;
use crate::fast_hash::FastMap;
use crate::{
    CanvasPoint, CanvasRect, GeometryCache, GraphDoc, LayoutSpacing, MeasuredSizes, NodeMetrics,
    PortCatalog, auto_layout_sized, layout_node,
};
use easylabs_ir::{Graph, NodeId};
use std::collections::BTreeMap;

/// A free place for every node of `graph` that has none in `placed`, for a graph that was
/// changed without its arrangement. The nodes in `placed` stay where they are.
///
/// If `placed` knows no node of the graph, the whole graph is arranged as
/// [`auto_layout_sized`] does. Otherwise a node goes right of the first node it reads that
/// has a place, else left of the first that reads it, else where the automatic arrangement
/// would put it; and from there down until it covers no other node. Every node counts as
/// wide as `metrics.min_width`. The same graph and places always give the same result.
pub fn free_places(
    graph: &Graph,
    catalog: &PortCatalog,
    metrics: &NodeMetrics,
    spacing: &LayoutSpacing,
    placed: &BTreeMap<NodeId, [f32; 2]>,
) -> Vec<(NodeId, CanvasPoint)> {
    let arranged = auto_layout_sized(graph, catalog, metrics, spacing, &MeasuredSizes::default());
    let rect_at = |node: &easylabs_ir::Node, at: CanvasPoint| {
        let ports = catalog.ports_of(node, graph);
        layout_node(&ports, at, metrics.min_width, metrics).rect
    };
    let mut rects: FastMap<&NodeId, CanvasRect> = FastMap::default();
    for node in &graph.nodes {
        if let Some([x, y]) = placed.get(&node.id) {
            rects.insert(&node.id, rect_at(node, CanvasPoint::new(*x, *y)));
        }
    }
    if rects.is_empty() {
        return arranged.into_iter().collect();
    }
    // From the top down, so that one pass over them finds the first gap.
    let mut taken: Vec<CanvasRect> = rects.values().copied().collect();
    taken.sort_by(|a, b| a.min.y.total_cmp(&b.min.y));
    // The first node with a place that reads each node without one.
    let mut reader: FastMap<&NodeId, &NodeId> = FastMap::default();
    for node in graph
        .nodes
        .iter()
        .filter(|node| rects.contains_key(&node.id))
    {
        for source in node.inputs.values() {
            reader.entry(&source.node).or_insert(&node.id);
        }
    }
    // What a node reads comes before it: in the order of the automatic arrangement.
    let mut missing: Vec<(&easylabs_ir::Node, CanvasPoint)> = graph
        .nodes
        .iter()
        .filter(|node| !rects.contains_key(&node.id))
        .filter_map(|node| arranged.get(&node.id).map(|at| (node, *at)))
        .collect();
    let layers = layers_of(graph);
    let layer = |node: &easylabs_ir::Node| layers.get(&node.id).copied();
    missing.sort_by(|a, b| {
        let along = layer(a.0).cmp(&layer(b.0));
        along.then(a.1.y.total_cmp(&b.1.y))
    });
    let mut found = Vec::with_capacity(missing.len());
    for (node, arranged_at) in missing {
        let source = node.inputs.values().find_map(|port| rects.get(&port.node));
        let wanted = if let Some(source) = source {
            CanvasPoint::new(source.max.x + spacing.column_gap, source.min.y)
        } else if let Some(reads) = reader.get(&node.id).and_then(|reader| rects.get(*reader)) {
            CanvasPoint::new(
                reads.min.x - spacing.column_gap - metrics.min_width,
                reads.min.y,
            )
        } else {
            arranged_at
        };
        let shape = rect_at(node, wanted);
        let height = shape.max.y - shape.min.y;
        let mut y = wanted.y;
        for other in &taken {
            if other.min.y >= y + height + spacing.row_gap {
                break;
            }
            let beside = other.max.x < shape.min.x || other.min.x > shape.max.x;
            if !beside && other.max.y + spacing.row_gap > y {
                y = other.max.y + spacing.row_gap;
            }
        }
        let free = CanvasPoint::new(wanted.x, y);
        // Among places at the edge of the numbers nothing can be reckoned.
        let at = if free.is_finite() { free } else { arranged_at };
        let rect = rect_at(node, at);
        let position = taken.partition_point(|other| other.min.y <= rect.min.y);
        taken.insert(position, rect);
        rects.insert(&node.id, rect);
        found.push((node.id.clone(), at));
    }
    found
}

impl GeometryCache {
    /// Where a node with the box `wanted` goes so that it covers no other, no collapsed group
    /// and no place that a node in such a group takes when the group opens: right there if
    /// nothing is nearer to it than `gap`, else straight down, twice `gap` below what is in
    /// the way. The model output node counts only where `doc`, the document of this geometry,
    /// gives it a place; without one it makes way by itself.
    pub fn free_place(&self, doc: &GraphDoc, wanted: CanvasRect, gap: f32) -> CanvasPoint {
        let output = doc
            .output_anchor()
            .and(self.output_node())
            .map(|output| output.rect);
        let hidden = self.hidden_places();
        let mut place = wanted;
        // Every step leaves one of them above the place, so there are no more steps than nodes
        // and places of hidden nodes.
        for _ in 0..=self.node_count() + hidden.len() {
            let around = place.expand(gap);
            let in_the_way = self
                .nodes_in_rect(around)
                .iter()
                .filter_map(|id| self.node(id).map(|shape| shape.rect))
                .chain(output.filter(|output| output.intersects(&around)))
                .chain(
                    hidden
                        .iter()
                        .copied()
                        .filter(|place| place.intersects(&around)),
                )
                .map(|rect| rect.max.y)
                .reduce(f32::max);
            let Some(bottom) = in_the_way else {
                break;
            };
            let at = CanvasPoint::new(wanted.min.x, bottom + 2.0 * gap);
            place = CanvasRect::from_min_size(at, wanted.size());
        }
        // Among places at the edge of the numbers nothing can be reckoned.
        if place.is_finite() {
            place.min
        } else {
            wanted.min
        }
    }
}
