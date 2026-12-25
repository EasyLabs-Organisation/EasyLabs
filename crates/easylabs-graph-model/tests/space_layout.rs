//! Where the view in space puts the nodes: layers along the flow, places across it in the
//! order of the flat canvas, heights from real shapes (bounded, logarithmic), hulls around
//! groups; and it never changes the document.

mod space_common;

use easylabs_graph_model::space::{
    FOOTPRINT, HEIGHT_PER_DOUBLING, MAX_HEIGHT, MIN_HEIGHT, SpaceLayout, SpaceSize, box_height,
};
use easylabs_graph_model::testing::GraphShape;
use easylabs_graph_model::{
    Annotations, BlockPorts, Edit, GraphDoc, GraphLayout, NodeGroup, PortCatalog,
};
use easylabs_ir::{BlockId, DType, Dim, Graph, Node, NodeId, PortRef, TensorType};
use space_common::{shaped_doc, shapes_for};
use std::collections::BTreeMap;

fn id(name: &str) -> NodeId {
    NodeId::new(name)
}

fn port(node: &str) -> PortRef {
    PortRef {
        node: id(node),
        port: "out".to_owned(),
    }
}

fn node(name: &str, inputs: &[&str]) -> Node {
    Node {
        id: id(name),
        block: BlockId::new("test.block"),
        inputs: inputs
            .iter()
            .enumerate()
            .map(|(index, source)| (format!("in{index}"), port(source)))
            .collect(),
        params: BTreeMap::new(),
    }
}

fn catalog() -> PortCatalog {
    let mut catalog = PortCatalog::new();
    catalog.insert(
        BlockId::new("test.block"),
        BlockPorts {
            title: "Test block".to_owned(),
            inputs: Vec::new(),
            outputs: vec!["out".to_owned(), "extra".to_owned()],
            known: true,
        },
    );
    catalog
}

/// `nodes` placed at `places` (canvas x, y).
fn doc(nodes: Vec<Node>, places: &[(&str, f32, f32)]) -> GraphDoc {
    let graph = Graph {
        schema_version: easylabs_ir::SCHEMA_VERSION,
        name: "test".to_owned(),
        nodes,
        outputs: Vec::new(),
    };
    let mut layout = GraphLayout::empty();
    for (name, x, y) in places {
        layout.positions.insert(id(name), [*x, *y]);
    }
    GraphDoc::new(graph, layout).expect("valid").0
}

fn shape(dims: Vec<Dim>) -> TensorType {
    TensorType {
        dtype: DType::F32,
        shape: dims,
    }
}

#[test]
fn layers_follow_the_longest_chain_and_places_follow_the_flat_canvas() {
    // a -> b -> d, a -> c -> d, a -> d; c stands above b on the flat canvas.
    let doc = doc(
        vec![
            node("d", &["b", "c", "a"]),
            node("b", &["a"]),
            node("c", &["a"]),
            node("a", &[]),
        ],
        &[
            ("a", 0.0, 0.0),
            ("b", 200.0, 100.0),
            ("c", 200.0, -100.0),
            ("d", 400.0, 0.0),
        ],
    );
    let layout = SpaceLayout::build(&doc, &catalog(), None);
    let order: Vec<(&str, usize, usize)> = layout
        .nodes
        .iter()
        .map(|node| (node.id.as_str(), node.layer, node.lane))
        .collect();
    assert_eq!(
        order,
        [("a", 0, 0), ("c", 1, 0), ("b", 1, 1), ("d", 2, 0)],
        "c is above b on the canvas, so it comes first across"
    );
    assert_eq!(layout.layers, 3);
    assert!(layout.nodes.iter().all(|node| !node.on_cycle));
    // Along the flow by layer, across by place; every box stands on the ground.
    let x: Vec<f32> = layout.nodes.iter().map(|node| node.ground.x).collect();
    assert!(x[0] < x[1] && x[1] == x[2] && x[2] < x[3], "{x:?}");
    assert!(layout.nodes[1].ground.z < layout.nodes[2].ground.z);
    assert!(layout.nodes.iter().all(|node| node.ground.y == 0.0));
    // One wire per pair of nodes, between the right boxes.
    let pairs: Vec<(&str, &str)> = layout
        .wires
        .iter()
        .map(|wire| {
            (
                layout.nodes[wire.from].id.as_str(),
                layout.nodes[wire.to].id.as_str(),
            )
        })
        .collect();
    assert_eq!(pairs.len(), 5, "{pairs:?}");
    for pair in [("a", "c"), ("a", "b"), ("a", "d"), ("b", "d"), ("c", "d")] {
        assert!(pairs.contains(&pair), "{pair:?} missing from {pairs:?}");
    }
    assert_eq!(layout.nodes[0].title, "Test block");
}

#[test]
fn nodes_on_a_cycle_come_after_the_last_layer_and_unknown_sources_are_ignored() {
    let doc = doc(
        vec![
            node("a", &[]),
            node("b", &["a", "c"]),
            node("c", &["b"]),
            node("d", &["nowhere", "d"]),
        ],
        &[],
    );
    let layout = SpaceLayout::build(&doc, &catalog(), None);
    let of = |name: &str| &layout.nodes[layout.position_of(&id(name)).expect("placed")];
    assert_eq!(of("a").layer, 0);
    assert_eq!(
        of("d").layer,
        0,
        "an unknown source and the node itself do not count"
    );
    assert!(of("b").on_cycle && of("c").on_cycle);
    assert_eq!(of("b").layer, 1);
    assert_eq!(of("c").layer, 1);
    assert_eq!(layout.layers, 2);
}

#[test]
fn heights_come_from_the_shapes_of_the_check_bounded_and_logarithmic() {
    assert_eq!(box_height(0.0), MIN_HEIGHT);
    assert_eq!(box_height(-5.0), MIN_HEIGHT);
    assert_eq!(box_height(f64::NAN), MIN_HEIGHT);
    assert_eq!(box_height(f64::INFINITY), MIN_HEIGHT);
    assert_eq!(box_height(5.0), MIN_HEIGHT + 5.0 * HEIGHT_PER_DOUBLING);
    assert_eq!(box_height(1e300), MAX_HEIGHT);
    let mut last = 0.0;
    for doublings in 0..100 {
        let height = box_height(f64::from(doublings));
        assert!(height >= last && height <= MAX_HEIGHT);
        last = height;
    }

    let doc = doc(
        vec![
            node("small", &[]),
            node("open", &["small"]),
            node("huge", &["small"]),
            node("zero", &["small"]),
            node("second", &["small"]),
            node("none", &["small"]),
        ],
        &[],
    );
    let mut found = Annotations::new(doc.stamp());
    let put = |found: &mut Annotations, node: &str, output: &str, dims: Vec<Dim>| {
        found.port_types.insert(
            PortRef {
                node: id(node),
                port: output.to_owned(),
            },
            shape(dims),
        );
    };
    put(&mut found, "small", "out", vec![Dim::Fixed(32)]);
    put(
        &mut found,
        "open",
        "out",
        vec![Dim::Symbol("batch".into()), Dim::Fixed(4), Dim::Fixed(8)],
    );
    put(&mut found, "huge", "out", vec![Dim::Fixed(usize::MAX); 16]);
    put(
        &mut found,
        "zero",
        "out",
        vec![Dim::Fixed(0), Dim::Fixed(1)],
    );
    // Only the second output has a shape: it is used.
    put(&mut found, "second", "extra", vec![Dim::Fixed(2)]);
    let layout = SpaceLayout::build(&doc, &catalog(), Some(&found));
    let of = |name: &str| &layout.nodes[layout.position_of(&id(name)).expect("placed")];
    assert_eq!(of("small").height, MIN_HEIGHT + 5.0 * HEIGHT_PER_DOUBLING);
    match &of("open").size {
        SpaceSize::Known {
            log2_values,
            open_axes,
            output,
            ..
        } => {
            assert_eq!((*log2_values, *open_axes, output.as_str()), (5.0, 1, "out"));
        }
        other => panic!("open: {other:?}"),
    }
    assert_eq!(of("huge").height, MAX_HEIGHT);
    assert!(of("huge").height.is_finite());
    assert_eq!(
        of("zero").height,
        MIN_HEIGHT,
        "an axis of length 0 counts as 1"
    );
    assert!(matches!(&of("second").size, SpaceSize::Known { output, .. } if output == "extra"));
    assert_eq!(
        of("none").size,
        SpaceSize::NoShape,
        "the check found nothing for it"
    );
    assert_eq!(of("none").height, MIN_HEIGHT);

    // Shapes of an older revision are not used.
    let mut changed = doc.clone();
    changed
        .apply(&Edit::SetParam {
            node: id("small"),
            name: "width".to_owned(),
            before: None,
            after: Some(easylabs_ir::ParamValue::Int(3)),
        })
        .expect("moves");
    let stale = SpaceLayout::build(&changed, &catalog(), Some(&found));
    assert!(
        stale
            .nodes
            .iter()
            .all(|node| node.size == SpaceSize::Unchecked)
    );
    assert!(!layout.is_current(&changed, &catalog(), Some(&found)));
    assert!(layout.is_current(&doc, &catalog(), Some(&found)));
    assert!(!layout.is_current(&doc, &catalog(), None));
    // In another language the boxes have other titles.
    let mut german = catalog();
    german.set_title(&BlockId::new("test.block"), "Testbaustein".to_owned());
    assert!(!layout.is_current(&doc, &german, Some(&found)));
}

#[test]
fn group_hulls_hold_their_members_and_outer_hulls_hold_inner_ones() {
    let (mut doc, catalog) = shaped_doc(GraphShape::Chain, 12);
    let ids: Vec<NodeId> = doc.graph().nodes.iter().map(|n| n.id.clone()).collect();
    let mut inner = NodeGroup::new("inner", "Inner", [ids[3].clone(), ids[4].clone()]);
    inner.parent = Some("outer".to_owned());
    let outer = NodeGroup::new("outer", "Outer", [ids[2].clone(), ids[5].clone()]);
    doc.apply(&Edit::SetGroups {
        before: Vec::new(),
        after: vec![outer, inner],
    })
    .expect("the groups fit");
    let shapes = shapes_for(&doc);
    let layout = SpaceLayout::build(&doc, &catalog, Some(&shapes));
    assert_eq!(layout.groups.len(), 2);
    let hull = |name: &str| {
        layout
            .groups
            .iter()
            .find(|group| group.id == name)
            .expect("hull")
    };
    let (outer, inner) = (hull("outer"), hull("inner"));
    assert_eq!(outer.members, 4);
    assert_eq!(inner.members, 2);
    assert_eq!((outer.inner_levels, inner.inner_levels), (1, 0));
    let holds = |min: easylabs_graph_model::space::Vec3,
                 max: easylabs_graph_model::space::Vec3,
                 low: easylabs_graph_model::space::Vec3,
                 high: easylabs_graph_model::space::Vec3| {
        min.x < low.x && min.z < low.z && max.x > high.x && max.y > high.y && max.z > high.z
    };
    for member in [&ids[2], &ids[3], &ids[4], &ids[5]] {
        let node = &layout.nodes[layout.position_of(member).expect("placed")];
        assert!(
            holds(outer.min, outer.max, node.min(), node.max()),
            "{member}"
        );
    }
    assert!(holds(outer.min, outer.max, inner.min, inner.max));
    // The hull of a group is no wider than its members need.
    assert!(inner.max.z - inner.min.z < FOOTPRINT * 2.0);
}

#[test]
fn building_the_layout_leaves_the_document_as_it_was() {
    let (doc, catalog) = shaped_doc(GraphShape::Dense, 300);
    let before = doc.clone();
    let revision = doc.revision();
    let shapes = shapes_for(&doc);
    let first = SpaceLayout::build(&doc, &catalog, Some(&shapes));
    let second = SpaceLayout::build(&doc, &catalog, Some(&shapes));
    assert_eq!(first, second, "the same document gives the same layout");
    assert_eq!(doc.revision(), revision);
    assert_eq!(doc.graph(), before.graph());
    assert_eq!(doc.layout(), before.layout());
}

#[test]
fn an_empty_graph_and_a_single_node_give_a_layout() {
    let empty = doc(Vec::new(), &[]);
    let layout = SpaceLayout::build(&empty, &catalog(), None);
    assert!(layout.nodes.is_empty() && layout.wires.is_empty());
    assert_eq!(layout.layers, 0);
    assert_eq!(layout.radius, 1.0);
    assert!(layout.center.is_finite());
    assert_eq!(layout.step(None, true), None);

    let single = doc(vec![node("only", &[])], &[]);
    let layout = SpaceLayout::build(&single, &catalog(), None);
    assert_eq!(layout.layers, 1);
    assert!(layout.radius >= 1.0 && layout.radius.is_finite());
    assert_eq!(layout.step(None, true), Some(0));
    assert_eq!(layout.step(Some(0), true), Some(0));
    assert_eq!(layout.step(Some(0), false), Some(0));
}

#[test]
fn stepping_runs_through_the_nodes_in_the_order_of_the_flow_and_wraps() {
    let (doc, catalog) = shaped_doc(GraphShape::Chain, 5);
    let layout = SpaceLayout::build(&doc, &catalog, None);
    assert_eq!(layout.step(None, true), Some(0));
    assert_eq!(layout.step(None, false), Some(4));
    assert_eq!(layout.step(Some(4), true), Some(0));
    assert_eq!(layout.step(Some(0), false), Some(4));
    assert_eq!(layout.step(Some(2), true), Some(3));
    assert_eq!(
        layout.step(Some(99), true),
        Some(0),
        "a stale index starts over"
    );
    let layers: Vec<usize> = layout.nodes.iter().map(|node| node.layer).collect();
    assert_eq!(layers, [0, 1, 2, 3, 4]);
}

#[test]
fn a_long_chain_is_laid_out_without_deep_recursion() {
    // A small stack: a recursion whose depth grows with the graph would overflow it.
    let worker = std::thread::Builder::new()
        .stack_size(256 * 1024)
        .spawn(|| {
            let (doc, catalog) = shaped_doc(GraphShape::Chain, 60_000);
            let layout = SpaceLayout::build(&doc, &catalog, None);
            (layout.layers, layout.nodes.len())
        })
        .expect("a thread starts");
    assert_eq!(worker.join().expect("no overflow"), (60_000, 60_000));
}
