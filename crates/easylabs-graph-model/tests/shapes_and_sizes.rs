//! Orthogonal wires in the hit test, the footer row for problems, measured sizes for the
//! automatic arrangement and new sizes for an existing cache.

mod common;

use common::space::*;
use common::*;
use easylabs_graph_model::{
    CanvasPoint, GeometryCache, GraphDoc, HitTarget, LayoutSpacing, MeasuredSizes, NodeMetrics,
    WireEnd, WireId, WireShape, auto_layout_sized, layout_node, layout_node_with_footer,
    orthogonal_points, wire_point,
};
use easylabs_ir::NodeId;

fn embedding_wire() -> WireId {
    WireId(WireEnd::Input {
        node: NodeId::new("linear_1"),
        input: "x".to_owned(),
    })
}

/// The sample with `linear_1` far down and to the right, so that the curve and the
/// orthogonal path of the wire into it take different ways.
fn spread_doc() -> GraphDoc {
    let mut doc = sample_doc();
    let edit = doc
        .plan_move(&[(NodeId::new("linear_1"), point(900.0, 400.0))])
        .unwrap();
    doc.apply(&edit).unwrap();
    doc
}

fn is_wire(target: &HitTarget, wire: &WireId) -> bool {
    matches!(target, HitTarget::Wire(found) if found == wire)
}

#[test]
fn orthogonal_wires_are_hit_where_they_are_drawn() {
    let doc = spread_doc();
    let catalog = catalog();
    let mut cache = synced_cache(&doc, &catalog);
    let wire = embedding_wire();
    let geometry = cache.wire(&wire).unwrap().clone();
    let corners = orthogonal_points(geometry.from, geometry.to);
    assert_eq!(corners.len(), 4, "{corners:?}");
    // A quarter down the vertical run: far from the curve.
    let on_corner_run = corners[1] + (corners[2] - corners[1]) * 0.25;
    let on_curve = wire_point(geometry.from, geometry.to, 0.25);

    assert_eq!(cache.wire_shape(), WireShape::Curved);
    assert!(is_wire(&cache.hit_test(on_curve, 0.0), &wire));
    assert!(!is_wire(&cache.hit_test(on_corner_run, 0.0), &wire));

    cache.set_wire_shape(WireShape::Orthogonal);
    assert!(is_wire(&cache.hit_test(on_corner_run, 0.0), &wire));
    assert!(!is_wire(&cache.hit_test(on_curve, 0.0), &wire));
    let bounds = cache.wire(&wire).unwrap().bounds;
    assert!(corners.iter().all(|corner| bounds.contains(*corner)));

    // The shape stays for wires that are built later.
    let mut moved = spread_doc();
    let edit = moved
        .plan_move(&[(NodeId::new("linear_1"), point(900.0, 500.0))])
        .unwrap();
    moved.apply(&edit).unwrap();
    cache.sync(&moved, &catalog);
    let geometry = cache.wire(&wire).unwrap().clone();
    let corners = orthogonal_points(geometry.from, geometry.to);
    let later = corners[1] + (corners[2] - corners[1]) * 0.25;
    assert!(is_wire(&cache.hit_test(later, 0.0), &wire));

    cache.set_wire_shape(WireShape::Curved);
    assert!(!is_wire(&cache.hit_test(later, 0.0), &wire));
}

#[test]
fn a_backward_orthogonal_wire_leaves_right_and_enters_from_the_left() {
    let corners = orthogonal_points(point(500.0, 100.0), point(100.0, 300.0));
    assert_eq!(corners.len(), 6);
    assert!(corners[1].x > 500.0, "leaves to the right: {corners:?}");
    assert!(corners[4].x < 100.0, "enters from the left: {corners:?}");
    for pair in corners.windows(2) {
        assert!(pair[0].x == pair[1].x || pair[0].y == pair[1].y, "{pair:?}");
    }
}

#[test]
fn the_wires_at_a_node_are_known_without_a_search() {
    let doc = sample_doc();
    let cache = synced_cache(&doc, &catalog());
    assert_eq!(cache.wires_at(&NodeId::new("embedding_1")).len(), 2);
    assert_eq!(cache.wires_at(&NodeId::new("input_ids_1")).len(), 1);
    assert!(cache.wires_at(&NodeId::new("unknown")).is_empty());
}

#[test]
fn a_footer_row_holds_the_problem_below_the_ports() {
    let doc = sample_doc();
    let catalog = catalog();
    let mut cache = synced_cache(&doc, &catalog);
    let linear = NodeId::new("linear_1");
    let plain = cache.node(&linear).unwrap().clone();
    assert_eq!(plain.footer, None);

    cache.set_footer_rows(&linear, 2);
    cache.sync(&doc, &catalog);
    let with = cache.node(&linear).unwrap().clone();
    let row = metrics().row_height;
    assert!(close(with.rect.height(), plain.rect.height() + 2.0 * row));
    assert_eq!(with.inputs, plain.inputs, "the ports stay where they were");
    let footer = with.footer.unwrap();
    assert!(close(footer.height(), 2.0 * row));
    assert!(close(footer.max.y, with.rect.max.y));
    assert!(close(footer.min.y, plain.rect.max.y));
    assert_eq!(
        cache.hit_test(footer.center(), 0.0),
        HitTarget::NodeBody(linear.clone())
    );
    assert_eq!(cache.footer_rows(&linear), 2);
    assert_eq!(cache.nodes_with_footer().count(), 1);

    cache.set_footer_rows(&linear, 0);
    cache.sync(&doc, &catalog);
    assert_eq!(cache.node(&linear).unwrap(), &plain);
    assert_eq!(cache.nodes_with_footer().count(), 0);

    let ports = catalog.ports_of(doc.node(&linear).unwrap(), doc.graph());
    let at = point(3.0, 4.0);
    assert_eq!(
        layout_node_with_footer(&ports, at, 170.0, 0, &metrics()),
        layout_node(&ports, at, 170.0, &metrics())
    );
}

#[test]
fn the_gap_after_a_layer_makes_room_for_the_texts_at_its_wires() {
    let graph = sample_graph();
    let catalog = catalog();
    let spacing = LayoutSpacing::default();
    let gap = |sizes: &MeasuredSizes| {
        let places = auto_layout_sized(&graph, &catalog, &metrics(), &spacing, sizes);
        let embedding = places[&NodeId::new("embedding_1")];
        let linear = places[&NodeId::new("linear_1")];
        let width = sizes
            .widths
            .get(&NodeId::new("embedding_1"))
            .copied()
            .unwrap_or(metrics().min_width);
        linear.x - embedding.x - width
    };
    let plain = MeasuredSizes::default();
    assert!(close(gap(&plain), spacing.column_gap));

    let mut labelled = MeasuredSizes::default();
    labelled
        .label_widths
        .insert(NodeId::new("embedding_1"), 300.0);
    assert!(close(gap(&labelled), 300.0));
    // A text narrower than the gap changes nothing.
    labelled
        .label_widths
        .insert(NodeId::new("embedding_1"), 20.0);
    assert!(close(gap(&labelled), spacing.column_gap));

    labelled.widths.insert(NodeId::new("embedding_1"), 240.0);
    assert!(close(gap(&labelled), spacing.column_gap));
}

#[test]
fn a_footer_makes_the_arranged_node_taller() {
    let catalog = catalog();
    let spacing = LayoutSpacing::default();
    let mut graph = sample_graph();
    graph.nodes.push(node("wide_1", "std.input_ids", &[], &[]));
    let first = NodeId::new("input_ids_1");
    let mut sizes = MeasuredSizes::default();
    let before = auto_layout_sized(&graph, &catalog, &metrics(), &spacing, &sizes);
    sizes.footer_rows.insert(first.clone(), 3);
    let after = auto_layout_sized(&graph, &catalog, &metrics(), &spacing, &sizes);
    let below = |places: &std::collections::BTreeMap<NodeId, CanvasPoint>| {
        places
            .iter()
            .filter(|(id, at)| **id != first && at.x == places[&first].x)
            .map(|(_, at)| (at.y - places[&first].y).abs())
            .fold(0.0, f32::max)
    };
    assert!(close(
        below(&after),
        below(&before) + 3.0 * metrics().row_height
    ));
}

#[test]
fn the_cache_reports_what_was_measured() {
    let doc = sample_doc();
    let catalog = catalog();
    let mut cache = synced_cache(&doc, &catalog);
    let linear = NodeId::new("linear_1");
    cache.set_width(&linear, 230.0);
    cache.set_footer_rows(&linear, 1);
    cache.set_label_width(&linear, 120.0);
    cache.set_label_width(&NodeId::new("embedding_1"), -1.0);
    let sizes = cache.measured_sizes();
    assert_eq!(sizes.widths.get(&linear), Some(&230.0));
    assert_eq!(sizes.footer_rows.get(&linear), Some(&1));
    assert_eq!(sizes.label_widths.len(), 1);
    assert_eq!(cache.width_of(&linear), Some(230.0));
    cache.clear_label_widths();
    assert!(cache.measured_sizes().label_widths.is_empty());
}

#[test]
fn new_sizes_keep_the_measured_data_and_the_wire_shape() {
    let doc = spread_doc();
    let catalog = catalog();
    let mut cache = GeometryCache::new(metrics(), 128.0);
    let linear = NodeId::new("linear_1");
    cache.set_width(&linear, 250.0);
    cache.set_footer_rows(&linear, 1);
    cache.set_wire_shape(WireShape::Orthogonal);
    cache.sync(&doc, &catalog);
    let before = cache.node(&linear).unwrap().rect;

    let taller = NodeMetrics {
        header_height: metrics().header_height + 10.0,
        ..metrics()
    };
    cache.set_metrics(taller);
    cache.sync(&doc, &catalog);
    let after = cache.node(&linear).unwrap().rect;
    assert_eq!(cache.metrics(), &taller);
    assert_eq!(cache.cell_size(), 128.0);
    assert_eq!(cache.wire_shape(), WireShape::Orthogonal);
    assert!(close(after.width(), 250.0));
    assert!(close(after.height(), before.height() + 10.0));
    assert!(cache.node(&linear).unwrap().footer.is_some());
    assert_eq!(cache.node_count(), doc.graph().nodes.len());
}

#[test]
fn an_empty_copy_keeps_the_measured_data_and_builds_the_same_geometry() {
    let doc = spread_doc();
    let catalog = catalog();
    let mut cache = GeometryCache::new(metrics(), 128.0);
    let linear = NodeId::new("linear_1");
    cache.set_width(&linear, 250.0);
    cache.set_footer_rows(&linear, 1);
    cache.set_label_width(&linear, 90.0);
    cache.set_output_width(180.0);
    cache.set_wire_shape(WireShape::Orthogonal);
    cache.sync(&doc, &catalog);

    let mut empty = cache.empty_like();
    assert_eq!(empty.node_count(), 0, "no geometry is copied");
    assert_eq!(empty.metrics(), cache.metrics());
    assert_eq!(empty.cell_size(), 128.0);
    assert_eq!(empty.wire_shape(), WireShape::Orthogonal);
    assert_eq!(empty.measured_sizes(), cache.measured_sizes());
    empty.sync(&doc, &catalog);
    for node in &doc.graph().nodes {
        let a = cache.node(&node.id).map(|geometry| geometry.rect);
        let b = empty.node(&node.id).map(|geometry| geometry.rect);
        assert_eq!(a, b, "{}", node.id);
    }
    let output = |cache: &GeometryCache| cache.output_node().map(|output| output.rect);
    assert_eq!(output(&empty), output(&cache));
    assert_eq!(empty.wire(&embedding_wire()), cache.wire(&embedding_wire()));
}
