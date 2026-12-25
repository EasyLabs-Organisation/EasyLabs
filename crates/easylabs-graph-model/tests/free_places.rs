//! Places for the nodes an arrangement does not know and for new nodes: beside what they
//! belong to, and never on another node.

mod common;

use common::space::*;
use common::*;
use easylabs_graph_model::testing::synthetic_graph;
use easylabs_graph_model::{
    CanvasPoint, CanvasRect, CanvasVec, GeometryCache, GraphDoc, GraphLayout, LayoutSpacing,
    NodeMetrics, PortCatalog, auto_layout, free_places, layout_node,
};
use easylabs_ir::{Graph, NodeId};
use std::collections::BTreeMap;

type Placed = BTreeMap<NodeId, [f32; 2]>;

fn free(graph: &Graph, catalog: &PortCatalog, placed: &Placed) -> BTreeMap<NodeId, CanvasPoint> {
    let spacing = LayoutSpacing::default();
    free_places(graph, catalog, &metrics(), &spacing, placed)
        .into_iter()
        .collect()
}

/// The boxes of all nodes, placed before or now.
fn boxes(
    graph: &Graph,
    catalog: &PortCatalog,
    metrics: &NodeMetrics,
    placed: &Placed,
    found: &BTreeMap<NodeId, CanvasPoint>,
) -> Vec<CanvasRect> {
    graph
        .nodes
        .iter()
        .map(|node| {
            let at = match placed.get(&node.id) {
                Some([x, y]) => CanvasPoint::new(*x, *y),
                None => found[&node.id],
            };
            let ports = catalog.ports_of(node, graph);
            layout_node(&ports, at, metrics.min_width, metrics).rect
        })
        .collect()
}

#[test]
fn without_any_known_place_the_whole_graph_is_arranged() {
    let graph = sample_graph();
    let mut placed = Placed::new();
    // A node the graph does not have places nothing.
    placed.insert(NodeId::new("gone"), [5.0, 5.0]);
    let arranged = auto_layout(&graph, &catalog(), &metrics(), &LayoutSpacing::default());
    assert_eq!(free(&graph, &catalog(), &placed), arranged);
}

#[test]
fn a_known_node_stays_and_nothing_is_returned_for_it() {
    let graph = sample_graph();
    let placed: Placed = graph
        .nodes
        .iter()
        .map(|node| (node.id.clone(), [1.0, 2.0]))
        .collect();
    assert!(free(&graph, &catalog(), &placed).is_empty());
}

#[test]
fn a_node_goes_beside_what_it_reads_or_what_reads_it() {
    let graph = sample_graph();
    let (input, middle, last) = (
        NodeId::new("input_ids_1"),
        NodeId::new("embedding_1"),
        NodeId::new("linear_1"),
    );
    // Far from where the automatic arrangement starts.
    let placed = Placed::from([(middle, [5_000.0, -700.0])]);
    let found = free(&graph, &catalog(), &placed);
    assert_eq!(found.len(), 2);
    let gap = LayoutSpacing::default().column_gap;
    let width = metrics().min_width;
    assert_eq!(
        found[&last],
        CanvasPoint::new(5_000.0 + width + gap, -700.0)
    );
    assert_eq!(
        found[&input],
        CanvasPoint::new(5_000.0 - gap - width, -700.0)
    );
}

#[test]
fn a_taken_place_moves_the_node_down_to_the_next_free_one() {
    let graph = sample_graph();
    let gap = LayoutSpacing::default().column_gap;
    let right = metrics().min_width + gap;
    // `linear_1` belongs right of `embedding_1`, where `input_ids_1` stands.
    let placed = Placed::from([
        (NodeId::new("embedding_1"), [0.0, 0.0]),
        (NodeId::new("input_ids_1"), [right + 10.0, 5.0]),
    ]);
    let found = free(&graph, &catalog(), &placed);
    let last = found[&NodeId::new("linear_1")];
    assert!((last.x - right).abs() < 0.01, "{last:?}");
    let all = boxes(&graph, &catalog(), &metrics(), &placed, &found);
    assert!(!all[2].intersects(&all[0]), "{all:?}");
    assert!(last.y > all[0].max.y, "{all:?}");
}

#[test]
fn no_found_place_covers_another_node() {
    for (nodes, fan_in, seed) in [(30, 1, 2), (120, 2, 3), (200, 3, 4)] {
        let synthetic = synthetic_graph(nodes, fan_in, seed);
        let (graph, catalog) = (&synthetic.graph, &synthetic.catalog);
        let arranged = auto_layout(graph, catalog, &metrics(), &LayoutSpacing::default());
        for keep in [2, 3, 7] {
            let placed: Placed = arranged
                .iter()
                .enumerate()
                .filter(|(index, _)| index % keep == 0)
                .map(|(_, (node, at))| (node.clone(), [at.x, at.y]))
                .collect();
            let found = free(graph, catalog, &placed);
            assert_eq!(found.len() + placed.len(), graph.nodes.len());
            let all = boxes(graph, catalog, &metrics(), &placed, &found);
            for (index, a) in all.iter().enumerate() {
                for b in &all[index + 1..] {
                    assert!(!a.intersects(b), "{nodes}/{keep}: {a:?} {b:?}");
                }
            }
            assert_eq!(free(graph, catalog, &placed), found, "deterministic");
        }
    }
}

#[test]
fn places_at_the_edge_of_the_numbers_give_usable_ones() {
    let graph = sample_graph();
    let placed = Placed::from([(NodeId::new("embedding_1"), [f32::MAX, f32::MAX])]);
    for (node, at) in free(&graph, &catalog(), &placed) {
        assert!(at.is_finite(), "{node}: {at:?}");
    }
}

/// The size of a node with one row of ports.
const ONE_ROW: CanvasVec = CanvasVec::new(160.0, 50.0);

/// The sample with its nodes at `places` and the model output at `output`, and its geometry.
fn standing(places: [[f32; 2]; 3], output: Option<[f32; 2]>) -> (GraphDoc, GeometryCache) {
    let graph = sample_graph();
    let mut layout = GraphLayout::empty();
    for (node, place) in graph.nodes.iter().zip(places) {
        layout.positions.insert(node.id.clone(), place);
    }
    layout.output_anchor = output;
    let (doc, _) = GraphDoc::new(graph, layout).expect("a valid document");
    let cache = synced_cache(&doc, &catalog());
    (doc, cache)
}

#[test]
fn a_new_node_goes_below_everything_that_stands_where_it_is_wanted() {
    // Each so near below the one before that nothing fits between them.
    let (doc, cache) = standing([[0.0, 0.0], [20.0, 100.0], [-20.0, 200.0]], None);
    let wanted = CanvasRect::from_min_size(CanvasPoint::new(0.0, 10.0), ONE_ROW);
    let found = cache.free_place(&doc, wanted, 16.0);
    assert_eq!(found, CanvasPoint::new(0.0, 282.0), "below the last one");
    for free in [[0.0, 282.0], [190.0, 10.0], [0.0, -70.0]] {
        let wanted = CanvasRect::from_min_size(CanvasPoint::from_array(free), ONE_ROW);
        let found = cache.free_place(&doc, wanted, 16.0);
        assert_eq!(found, wanted.min, "a free place is taken as it is");
    }
}

#[test]
fn the_model_output_is_in_the_way_only_where_it_was_put() {
    for anchor in [None, Some([300.0, 0.0])] {
        let (doc, cache) = standing([[0.0, 0.0], [0.0, 500.0], [0.0, 1000.0]], anchor);
        let output = cache.output_node().expect("it always stands somewhere");
        let (there, bottom) = (output.rect.min, output.rect.max.y);
        let expected = match anchor {
            None => there,
            Some(_) => CanvasPoint::new(there.x, bottom + 32.0),
        };
        let found = cache.free_place(&doc, output.rect, 16.0);
        assert_eq!(found, expected, "{anchor:?}");
    }
}

#[test]
fn a_new_node_at_the_edge_of_the_numbers_gets_a_usable_place() {
    let edge = [0.0, f32::MAX];
    let (doc, cache) = standing([edge, [0.0, 0.0], [0.0, 500.0]], None);
    let wanted = CanvasRect::from_min_size(CanvasPoint::from_array(edge), ONE_ROW);
    for gap in [16.0, 1e35] {
        let found = cache.free_place(&doc, wanted, gap);
        assert!(found.is_finite(), "{gap}: {found:?}");
    }
}
