//! Node shapes, wires, the grid of the geometry cache and hit testing.

mod common;

use common::space::*;
use common::*;
use easylabs_api::Generator;
use easylabs_graph_model::testing::{random_edit, synthetic_graph};
use easylabs_graph_model::{
    BlockPorts, CanvasPoint, CanvasRect, CanvasVec, GeometryCache, GraphDoc, HitTarget, InputPort,
    ItemRef, SpatialGrid, WireEnd, WireId, WireShape, distance_to_path, layout_node, path_touches,
    wire_bounds, wire_path, wire_path_in, wire_point,
};
use easylabs_ir::{BlockId, NodeId};

fn ports(inputs: &[&str], outputs: &[&str]) -> BlockPorts {
    BlockPorts {
        title: "Block".to_owned(),
        inputs: inputs
            .iter()
            .map(|name| InputPort {
                name: (*name).to_owned(),
                from_batch: false,
            })
            .collect(),
        outputs: outputs.iter().map(|name| (*name).to_owned()).collect(),
        known: true,
    }
}

#[test]
fn a_node_has_its_inputs_left_its_outputs_right_one_row_each() {
    let metrics = metrics();
    let at = CanvasPoint::new(100.0, 50.0);
    let shape = layout_node(&ports(&["a", "b", "c"], &["out"]), at, 120.0, &metrics);
    assert_eq!(shape.rect.min, at);
    assert_eq!(shape.rect.width(), 160.0, "never narrower than the minimum");
    assert_eq!(shape.rect.height(), 28.0 + 3.0 * 22.0);
    assert_eq!(shape.header.height(), 28.0);
    let ys: Vec<f32> = shape.inputs.iter().map(|(_, point)| point.y).collect();
    assert_eq!(
        ys,
        vec![50.0 + 28.0 + 11.0, 50.0 + 28.0 + 33.0, 50.0 + 28.0 + 55.0]
    );
    assert!(shape.inputs.iter().all(|(_, point)| point.x == 100.0));
    assert_eq!(
        shape.outputs,
        vec![("out".to_owned(), CanvasPoint::new(260.0, 89.0))]
    );

    let wide = layout_node(&ports(&[], &[]), at, 300.0, &metrics);
    assert_eq!(wide.rect.width(), 300.0, "a measured width wins");
    assert_eq!(wide.rect.height(), 28.0 + 22.0, "at least one row");
}

#[test]
fn a_wire_is_a_curve_with_level_ends() {
    let from = CanvasPoint::new(0.0, 0.0);
    let to = CanvasPoint::new(200.0, 100.0);
    assert_eq!(wire_point(from, to, 0.0), from);
    assert_eq!(wire_point(from, to, 1.0), to);
    // Level tangents: just after the start the curve has hardly risen.
    let early = wire_point(from, to, 0.05);
    assert!(early.y.abs() < early.x * 0.2, "{early:?}");
    let bounds = wire_bounds(from, to);
    for step in 0..=50 {
        assert!(bounds.contains(wire_point(from, to, step as f32 / 50.0)));
    }
    // Backwards wires bulge out to both sides by at least 40 units.
    let back = wire_bounds(CanvasPoint::new(100.0, 0.0), CanvasPoint::new(0.0, 0.0));
    assert!(back.max.x >= 100.0 + 40.0 * 0.75 - 1e-3);
}

#[test]
fn a_hit_on_a_wire_needs_the_curve_not_the_chord() {
    let from = CanvasPoint::new(0.0, 0.0);
    let to = CanvasPoint::new(300.0, 200.0);
    let path = wire_path(from, to);
    let on_curve = wire_point(from, to, 0.3);
    assert!(distance_to_path(on_curve, &path) < 0.5);
    let on_chord = CanvasPoint::new(90.0, 60.0);
    let curve_there = wire_point(from, to, 0.3);
    assert!(
        curve_there.distance(on_chord) > 10.0,
        "test setup: chord and curve differ"
    );
    assert!(distance_to_path(on_chord, &path) > 6.0);
}

#[test]
fn the_grid_finds_what_overlaps_and_forgets_what_was_removed() {
    let mut grid = SpatialGrid::new(100.0);
    let a = ItemRef::Node(NodeId::new("a"));
    let rect = |x: f32, y: f32, w: f32, h: f32| {
        CanvasRect::from_min_size(CanvasPoint::new(x, y), CanvasVec::new(w, h))
    };
    grid.insert(a.clone(), rect(-50.0, -50.0, 120.0, 30.0));
    let huge = ItemRef::Wire(WireId(WireEnd::GraphOutput { position: 0 }));
    grid.insert(huge.clone(), rect(-1e9, -1e9, 2e9, 2e9));
    let found = grid.query(rect(60.0, -40.0, 5.0, 5.0));
    assert!(found.contains(&&a) && found.contains(&&huge));
    assert!(!grid.query(rect(500.0, 500.0, 5.0, 5.0)).contains(&&a));
    grid.remove(&a, rect(-50.0, -50.0, 120.0, 30.0));
    assert!(!grid.query(rect(60.0, -40.0, 5.0, 5.0)).contains(&&a));
    // A query over an enormous area finishes and finds the large item once.
    let all = grid.query(rect(-1e30, -1e30, 2e30, 2e30));
    assert_eq!(all.iter().filter(|item| ***item == huge).count(), 1);
}

fn brute_force(cache: &GeometryCache, doc: &GraphDoc, rect: CanvasRect) -> Vec<NodeId> {
    doc.graph()
        .nodes
        .iter()
        .filter(|node| {
            cache
                .node(&node.id)
                .is_some_and(|shape| shape.rect.intersects(&rect))
        })
        .map(|node| node.id.clone())
        .collect()
}

#[test]
fn the_grid_agrees_with_a_full_search() {
    for seed in [3, 8, 21] {
        let synthetic = synthetic_graph(300, 2, seed);
        let (doc, _) = GraphDoc::new(synthetic.graph, synthetic.layout).unwrap();
        let cache = synced_cache(&doc, &synthetic.catalog);
        let mut generator = Generator::new(seed);
        for _ in 0..200 {
            let min = CanvasPoint::new(
                generator.uniform(-500.0, 4500.0),
                generator.uniform(-500.0, 3500.0),
            );
            let size = CanvasVec::new(
                generator.uniform(0.0, 1500.0),
                generator.uniform(0.0, 1500.0),
            );
            let rect = CanvasRect::from_min_size(min, size);
            let expected = brute_force(&cache, &doc, rect);
            assert_eq!(cache.nodes_in_rect(rect), expected);
            assert_eq!(cache.visible_nodes(rect), expected);
            let mut wires: Vec<WireId> = doc
                .wires()
                .into_iter()
                .map(|wire| wire.id)
                .filter(|id| {
                    cache.wire(id).is_some_and(|wire| {
                        let shape = WireShape::Curved;
                        path_touches(&wire_path_in(shape, wire.from, wire.to, wire.lane), &rect)
                    })
                })
                .collect();
            wires.sort();
            let mut visible = cache.visible_wires(rect);
            visible.sort();
            assert_eq!(visible, wires);
        }
    }
}

#[test]
fn the_grid_follows_a_moved_node_and_rebuilds_only_that_node() {
    let mut doc = sample_doc();
    let catalog = catalog();
    let mut cache = synced_cache(&doc, &catalog);
    let linear = NodeId::new("linear_1");
    let old = cache.node(&linear).unwrap().rect.center();
    let before = cache.recomputed_nodes();
    let edit = doc
        .plan_move(&[(linear.clone(), point(5000.0, 5000.0))])
        .unwrap();
    doc.apply(&edit).unwrap();
    cache.sync(&doc, &catalog);
    assert_eq!(cache.recomputed_nodes() - before, 1, "only the moved node");
    assert!(!matches!(
        cache.hit_test(old, 0.0),
        HitTarget::NodeBody(_) | HitTarget::NodeHeader(_)
    ));
    let shape = cache.node(&linear).unwrap();
    let body = CanvasPoint::new(shape.rect.center().x, shape.rect.max.y - 2.0);
    assert_eq!(
        cache.hit_test(body, 0.0),
        HitTarget::NodeBody(linear.clone())
    );
    let header = CanvasPoint::new(shape.rect.center().x, shape.rect.min.y + 2.0);
    assert_eq!(
        cache.hit_test(header, 0.0),
        HitTarget::NodeHeader(linear.clone())
    );
    // The wire into the moved node follows it.
    let wire = cache
        .wire(&WireId(WireEnd::Input {
            node: linear,
            input: "x".to_owned(),
        }))
        .unwrap();
    assert!(wire.to.x >= 5000.0 - 1e-3);
    // Syncing again without a change rebuilds nothing.
    let before = cache.recomputed_nodes();
    cache.sync(&doc, &catalog);
    assert_eq!(cache.recomputed_nodes(), before);
}

#[test]
fn a_reported_width_rebuilds_the_node() {
    let doc = sample_doc();
    let catalog = catalog();
    let mut cache = synced_cache(&doc, &catalog);
    let linear = NodeId::new("linear_1");
    cache.set_width(&linear, 400.0);
    cache.sync(&doc, &catalog);
    assert_eq!(cache.node(&linear).unwrap().rect.width(), 400.0);
    let before = cache.recomputed_nodes();
    cache.set_width(&linear, 400.0);
    cache.sync(&doc, &catalog);
    assert_eq!(
        cache.recomputed_nodes(),
        before,
        "the same width changes nothing"
    );
}

#[test]
fn the_incremental_cache_equals_a_fresh_one_after_random_edits() {
    let synthetic = synthetic_graph(60, 2, 5);
    let (mut doc, _) = GraphDoc::new(synthetic.graph, synthetic.layout).unwrap();
    let catalog = synthetic.catalog;
    let mut cache = synced_cache(&doc, &catalog);
    let mut limits = limits();
    limits.max_nodes = 200;
    let mut generator = Generator::new(77);
    let mut applied = 0;
    while applied < 300 {
        let Some((edit, _)) = random_edit(&doc, &catalog, &mut generator, &limits) else {
            continue;
        };
        doc.apply(&edit).unwrap();
        applied += 1;
        if applied % 3 == 0 {
            cache.sync(&doc, &catalog);
        }
    }
    cache.sync(&doc, &catalog);
    let fresh = synced_cache(&doc, &catalog);
    for node in &doc.graph().nodes {
        assert_eq!(
            cache.node(&node.id),
            fresh.node(&node.id),
            "node {}",
            node.id
        );
    }
    assert_eq!(cache.node_count(), fresh.node_count());
    for wire in doc.wires() {
        assert_eq!(
            cache.wire(&wire.id),
            fresh.wire(&wire.id),
            "wire {:?}",
            wire.id
        );
    }
    assert_eq!(cache.wire_count(), fresh.wire_count());
    assert_eq!(cache.output_node(), fresh.output_node());
    let everywhere =
        CanvasRect::from_min_size(CanvasPoint::new(-1e6, -1e6), CanvasVec::new(2e6, 2e6));
    assert_eq!(
        cache.nodes_in_rect(everywhere),
        fresh.nodes_in_rect(everywhere)
    );
}

#[test]
fn placing_nodes_on_opening_brings_their_wires() {
    let graph = sample_graph();
    let (mut doc, _) = GraphDoc::new(graph, easylabs_graph_model::GraphLayout::empty()).unwrap();
    let catalog = catalog();
    let mut cache = synced_cache(&doc, &catalog);
    assert_eq!(cache.node_count(), 0);
    assert_eq!(cache.wire_count(), 0);
    doc.place_unplaced(
        &catalog,
        &metrics(),
        &easylabs_graph_model::LayoutSpacing::default(),
    );
    cache.sync(&doc, &catalog);
    let fresh = synced_cache(&doc, &catalog);
    assert_eq!(cache.node_count(), 3);
    assert_eq!(cache.wire_count(), 3);
    for wire in doc.wires() {
        assert_eq!(cache.wire(&wire.id), fresh.wire(&wire.id));
    }
    assert_eq!(cache.output_node(), fresh.output_node());
}

#[test]
fn unknown_blocks_get_ports_from_their_wires() {
    let mut graph = sample_graph();
    graph.nodes[1].block = BlockId::new("lab.mystery");
    let doc = doc_of(graph);
    let catalog = catalog();
    let cache = synced_cache(&doc, &catalog);
    let shape = cache.node(&NodeId::new("embedding_1")).unwrap();
    assert_eq!(shape.inputs.len(), 1);
    assert_eq!(shape.outputs.len(), 1, "linear_1 reads its output out");
    assert!(
        cache
            .wire(&WireId(WireEnd::Input {
                node: NodeId::new("linear_1"),
                input: "x".to_owned()
            }))
            .is_some()
    );
}
