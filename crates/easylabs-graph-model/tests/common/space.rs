//! Fixtures for the spatial tests: sizes, a config and a synced cache.
#![allow(dead_code)]

use super::catalog;
use easylabs_graph_model::{
    CanvasRect, EditorConfig, EditorSizing, GeometryCache, GraphDoc, GraphLayout, LayoutSpacing,
    NodeMetrics, PortCatalog, WireEnd, path_touches, wire_path_in,
};
use easylabs_ir::Graph;

pub fn sizing() -> EditorSizing {
    EditorSizing {
        node_min_width: 160.0,
        node_header_height: 28.0,
        node_row_height: 22.0,
        port_radius: 5.0,
        port_hit_radius: 10.0,
        wire_width: 2.0,
        wire_hit_tolerance: 6.0,
        grid_step: 16.0,
    }
}

pub fn config() -> EditorConfig {
    EditorConfig::from_sizing(&sizing())
}

pub fn metrics() -> NodeMetrics {
    config().metrics
}

pub fn synced_cache(doc: &GraphDoc, catalog: &PortCatalog) -> GeometryCache {
    let mut cache = GeometryCache::new(metrics(), 256.0);
    cache.sync(doc, catalog);
    cache
}

/// `graph` as it opens without an arrangement, and its geometry.
pub fn arranged(graph: Graph) -> (GraphDoc, GeometryCache) {
    let catalog = catalog();
    let (mut doc, _) = GraphDoc::new(graph, GraphLayout::empty()).expect("a valid document");
    doc.place_unplaced(&catalog, &metrics(), &LayoutSpacing::default());
    let cache = synced_cache(&doc, &catalog);
    (doc, cache)
}

/// What the wires of `doc` run behind: nodes and the model output they do not end at, and,
/// for a wire that runs back, its own two ends, which it has to go around.
pub fn covered_wires(doc: &GraphDoc, cache: &GeometryCache) -> Vec<String> {
    let mut found = Vec::new();
    for wire in doc.wires() {
        let Some(shape) = cache.wire(&wire.id) else {
            continue;
        };
        let path = wire_path_in(cache.wire_shape(), shape.from, shape.to, shape.lane);
        let mut check = |rect: CanvasRect, is_end: bool, name: &str| {
            if is_end && shape.lane.is_none() {
                return;
            }
            let inside = rect.expand(if is_end { -1.0 } else { 0.0 });
            if path_touches(&path, &inside) {
                found.push(format!("{} to {:?} at {name}", wire.from.node, wire.id.0));
            }
        };
        for node in &doc.graph().nodes {
            if let Some(shape) = cache.node(&node.id) {
                let is_end = node.id == wire.from.node || wire.id.0.node() == Some(&node.id);
                check(shape.rect, is_end, node.id.as_str());
            }
        }
        if let Some(output) = cache.output_node() {
            let is_end = matches!(wire.id.0, WireEnd::GraphOutput { .. });
            check(output.rect, is_end, "the model output");
        }
    }
    found
}

/// Whether `a` and `b` are equal up to a relative error of 1e-5.
pub fn close(a: f32, b: f32) -> bool {
    (a - b).abs() <= 1e-5 * a.abs().max(b.abs()).max(1.0)
}
