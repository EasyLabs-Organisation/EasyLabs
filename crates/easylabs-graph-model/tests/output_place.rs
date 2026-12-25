//! Where the model output stands while nobody gave it a place: beside what it reads.

mod common;

use common::space::*;
use common::*;
use easylabs_graph_model::{
    CanvasRect, Edit, GeometryCache, GraphDoc, GraphLayout, NodeGroup, OutputGeometry,
};
use easylabs_ir::{Graph, NodeId};

/// `graph` with its nodes at `places`, in the order of the list, and its geometry.
fn standing(graph: Graph, places: &[[f32; 2]]) -> (GraphDoc, GeometryCache) {
    let mut layout = GraphLayout::empty();
    for (node, place) in graph.nodes.iter().zip(places) {
        layout.positions.insert(node.id.clone(), *place);
    }
    let (doc, _) = GraphDoc::new(graph, layout).expect("a valid document");
    let cache = synced_cache(&doc, &catalog());
    (doc, cache)
}

fn output(cache: &GeometryCache) -> &OutputGeometry {
    cache.output_node().expect("it always stands somewhere")
}

fn rect(cache: &GeometryCache, node: &str) -> CanvasRect {
    let shape = cache.node(&NodeId::new(node));
    shape.expect("the node has a place").rect
}

/// The second output of the graph is the one read further right: the node stands behind both.
#[test]
fn it_stands_right_of_what_it_reads_and_level_with_the_first_port() {
    let places = [[0.0, 0.0], [240.0, 500.0], [100.0, 200.0]];
    let (_, cache) = standing(sample_graph(), &places);
    let last = cache.node(&NodeId::new("linear_1")).expect("placed");
    let place = output(&cache);
    assert_eq!(place.rect.min.x, last.rect.max.x + 80.0);
    assert_eq!(place.slots[0].y, last.outputs[0].1.y, "a straight wire");

    let mut graph = sample_graph();
    graph.outputs.push(port("embedding_1", "out"));
    let (_, cache) = standing(graph, &places);
    let place = output(&cache);
    assert_eq!(place.rect.min.x, rect(&cache, "embedding_1").max.x + 80.0);
    let first = cache.node(&NodeId::new("linear_1")).expect("placed");
    assert_eq!(place.slots[0].y, first.outputs[0].1.y);
}

/// Right of the nodes in its way its wire would run behind them, as if they belonged to it.
#[test]
fn it_makes_way_downwards_for_nodes_where_it_would_stand() {
    // `input_ids_1` stands right behind `linear_1`, and `embedding_1` right behind that.
    let places = [[240.0, 10.0], [480.0, 20.0], [0.0, 0.0]];
    let (doc, cache) = standing(sample_graph(), &places);
    let place = output(&cache).rect.min;
    assert_eq!(place.x, rect(&cache, "linear_1").max.x + 80.0);
    assert_eq!(place.y, rect(&cache, "input_ids_1").max.y + 32.0);
    let wires = covered_wires(&doc, &cache);
    assert!(
        !wires.iter().any(|wire| wire.contains("GraphOutput")),
        "{wires:?}"
    );

    // A node far below is not in the way.
    let places = [[240.0, 400.0], [480.0, 600.0], [0.0, 0.0]];
    let (_, cache) = standing(sample_graph(), &places);
    assert_eq!(output(&cache).rect.min, point(240.0, 0.0));
}

/// Behind more nodes than it makes way for one by one it goes below all of them.
#[test]
fn behind_a_long_column_it_stands_at_the_bottom() {
    let mut lines = vec!["first:".to_owned()];
    lines.extend((1..=30).map(|index| format!("other_{index}:")));
    let graph = wired(&lines, &["first"]);
    // So near below each other that nothing fits between them.
    let others = (0..30).map(|index| [240.0, index as f32 * 70.0]);
    let places: Vec<[f32; 2]> = std::iter::once([0.0, 0.0]).chain(others).collect();
    let (_, cache) = standing(graph, &places);
    let last = rect(&cache, "other_30").max.y;
    assert_eq!(output(&cache).rect.min, point(240.0, last + 32.0));
}

/// Where the last step of the model is, somebody looks for its output, also before it is wired.
#[test]
fn without_a_wire_it_stands_beside_the_last_node_nobody_reads() {
    let mut graph = sample_graph();
    graph.outputs.clear();
    let places = [[0.0, 0.0], [240.0, 0.0], [0.0, 114.0]];
    let (_, cache) = standing(graph, &places);
    let place = output(&cache).rect.min;
    assert_eq!([place.x, place.y], [240.0, 114.0]);
}

#[test]
fn an_empty_graph_and_a_ring_have_a_model_output_too() {
    let (_, cache) = standing(wired(&[] as &[&str], &[]), &[]);
    let place = output(&cache).rect.min;
    assert_eq!([place.x, place.y], [0.0, 0.0]);

    let ring = wired(&["one: two", "two: one"], &[]);
    let (_, cache) = standing(ring, &[[0.0, 30.0], [240.0, 10.0]]);
    let place = output(&cache).rect.min;
    assert_eq!([place.x, place.y], [480.0, 10.0]);
}

#[test]
fn a_place_somebody_gave_it_stays_its_place() {
    let graph = sample_graph();
    let mut layout = layout_for(&graph);
    layout.output_anchor = Some([-300.0, 700.0]);
    let (doc, _) = GraphDoc::new(graph, layout).expect("a valid document");
    let cache = synced_cache(&doc, &catalog());
    let place = output(&cache).rect.min;
    assert_eq!([place.x, place.y], [-300.0, 700.0]);
}

/// It follows the node it reads, and it stays where it is when a group closes around that.
#[test]
fn it_follows_its_node_and_not_the_box_of_a_group() {
    let places = [[0.0, 0.0], [240.0, 0.0], [480.0, 0.0]];
    let (mut doc, mut cache) = standing(sample_graph(), &places);
    let linear = NodeId::new("linear_1");
    let edit = doc.plan_move(&[(linear.clone(), point(480.0, 300.0))]);
    let edit = edit.expect("it can be moved");
    doc.apply(&edit).expect("the move fits");
    cache.sync(&doc, &catalog());
    let before = output(&cache).rect;
    assert_eq!([before.min.x, before.min.y], [720.0, 300.0]);

    let mut group = NodeGroup::new("body", "body", [NodeId::new("embedding_1"), linear]);
    group.collapsed = true;
    let edit = Edit::SetGroups {
        before: Vec::new(),
        after: vec![group],
    };
    doc.apply(&edit).expect("the group fits");
    cache.sync(&doc, &catalog());
    assert_eq!(output(&cache).rect, before);
}
