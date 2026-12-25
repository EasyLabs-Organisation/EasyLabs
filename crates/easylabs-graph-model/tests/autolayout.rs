//! Automatic arrangement: layers by longest path, no overlap, wires point right or lead into a
//! line below.

mod common;

use common::space::*;
use common::*;
use easylabs_graph_model::testing::synthetic_graph;
use easylabs_graph_model::{
    CanvasRect, CanvasVec, GraphDoc, GraphLayout, LayoutSpacing, NodeMetrics, PortCatalog,
    auto_layout, layout_node,
};
use easylabs_ir::{Graph, NodeId};
use std::collections::BTreeMap;

fn rects(
    graph: &Graph,
    catalog: &PortCatalog,
    metrics: &NodeMetrics,
    places: &BTreeMap<NodeId, easylabs_graph_model::CanvasPoint>,
) -> BTreeMap<NodeId, CanvasRect> {
    graph
        .nodes
        .iter()
        .map(|node| {
            let ports = catalog.ports_of(node, graph);
            let shape = layout_node(&ports, places[&node.id], metrics.min_width, metrics);
            (node.id.clone(), shape.rect)
        })
        .collect()
}

fn check_layout(graph: &Graph, catalog: &PortCatalog, cyclic: bool) {
    let metrics = metrics();
    let places = auto_layout(graph, catalog, &metrics, &LayoutSpacing::default());
    assert_eq!(places.len(), graph.nodes.len(), "every node is placed");
    let rects = rects(graph, catalog, &metrics, &places);
    let all: Vec<&CanvasRect> = rects.values().collect();
    for (index, a) in all.iter().enumerate() {
        for b in &all[index + 1..] {
            assert!(!a.intersects(b), "overlap: {a:?} {b:?}");
        }
    }
    if !cyclic {
        for node in &graph.nodes {
            for source in node.inputs.values() {
                let from = rects[&source.node];
                let to = rects[&node.id];
                assert!(
                    from.max.x < to.min.x || from.max.y < to.min.y,
                    "{} -> {} points neither right nor down",
                    source.node,
                    node.id
                );
            }
        }
    }
    assert_eq!(
        auto_layout(graph, catalog, &metrics, &LayoutSpacing::default()),
        places,
        "deterministic"
    );
}

#[test]
fn the_sample_graph_is_laid_out_left_to_right() {
    let graph = sample_graph();
    check_layout(&graph, &catalog(), false);
    let places = auto_layout(&graph, &catalog(), &metrics(), &LayoutSpacing::default());
    let x = |id: &str| places[&NodeId::new(id)].x;
    assert!(x("input_ids_1") < x("embedding_1") && x("embedding_1") < x("linear_1"));
}

#[test]
fn synthetic_graphs_have_no_overlap_and_wires_point_right_or_down() {
    for (nodes, fan_in, seed) in [(1, 2, 1), (30, 1, 2), (120, 2, 3), (200, 3, 4)] {
        let synthetic = synthetic_graph(nodes, fan_in, seed);
        check_layout(&synthetic.graph, &synthetic.catalog, false);
    }
}

#[test]
fn the_list_order_does_not_change_the_result() {
    let synthetic = synthetic_graph(80, 2, 9);
    let metrics = metrics();
    let spacing = LayoutSpacing::default();
    let places = auto_layout(&synthetic.graph, &synthetic.catalog, &metrics, &spacing);
    let mut reversed = synthetic.graph.clone();
    reversed.nodes.reverse();
    assert_eq!(
        auto_layout(&reversed, &synthetic.catalog, &metrics, &spacing),
        places
    );
}

#[test]
fn nodes_fed_only_by_data_start_the_first_layer() {
    let graph = sample_graph();
    let places = auto_layout(&graph, &catalog(), &metrics(), &LayoutSpacing::default());
    let first = places[&NodeId::new("input_ids_1")].x;
    assert!(places.values().all(|place| place.x >= first));
}

#[test]
fn the_order_within_a_layer_follows_the_nodes_read() {
    // By id, `o` would stand above `p`; but `p` reads `a1` and `o` reads `a2`, so the
    // ordering passes put `p` on top and the wires do not cross.
    let graph = Graph {
        schema_version: 1,
        name: "cross".to_owned(),
        nodes: vec![
            node("a1", "std.input_ids", &[], &[]),
            node("a2", "std.input_ids", &[], &[]),
            node("o", "std.relu", &[("x", port("a2", "out"))], &[]),
            node("p", "std.relu", &[("x", port("a1", "out"))], &[]),
        ],
        outputs: vec![],
    };
    let places = auto_layout(&graph, &catalog(), &metrics(), &LayoutSpacing::default());
    let y = |id: &str| places[&NodeId::new(id)].y;
    assert!(y("a1") < y("a2"));
    assert!(y("p") < y("o"), "{places:?}");
}

#[test]
fn a_cycle_does_not_stop_the_layout() {
    let mut graph = sample_graph();
    graph.nodes[1]
        .inputs
        .insert("loop".to_owned(), port("linear_1", "out"));
    graph.nodes[2]
        .inputs
        .insert("self".to_owned(), port("linear_1", "out"));
    check_layout(&graph, &catalog(), true);
}

#[test]
fn opening_a_document_places_the_nodes_without_a_place() {
    let graph = sample_graph();
    let (mut doc, report) = GraphDoc::new(graph.clone(), GraphLayout::empty()).unwrap();
    assert_eq!(report.unplaced.len(), 3);
    let placed = doc.place_unplaced(&catalog(), &metrics(), &LayoutSpacing::default());
    assert_eq!(placed, 3);
    assert!(
        graph
            .nodes
            .iter()
            .all(|node| doc.position(&node.id).is_some())
    );
    // The model output has no place of its own: it stands beside what it reads.
    assert_eq!(doc.output_anchor(), None);
    let cache = synced_cache(&doc, &catalog());
    let output = cache.output_node().expect("it always stands somewhere");
    let last = cache.node(&NodeId::new("linear_1")).expect("it was placed");
    assert!(output.rect.min.x > last.rect.max.x);
    assert_eq!(output.slots[0].y, last.outputs[0].1.y);

    // A node without a place in an arranged graph goes to the right of the others and
    // the others stay where they are.
    let mut layout = layout_for(&graph);
    layout.positions.remove(&NodeId::new("linear_1"));
    let kept = layout.positions.clone();
    let (mut doc, _) = GraphDoc::new(graph, layout).unwrap();
    assert_eq!(
        doc.place_unplaced(&catalog(), &metrics(), &LayoutSpacing::default()),
        1
    );
    for (node, place) in kept {
        assert_eq!(doc.layout().positions[&node], place);
    }
    let new = doc.position(&NodeId::new("linear_1")).unwrap();
    let right_edge =
        doc.position(&NodeId::new("embedding_1")).unwrap() + CanvasVec::new(160.0, 0.0);
    assert!(new.x > right_edge.x);
}
