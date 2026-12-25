//! What may be wired, the keyboard connect session, and copy, paste and duplicate.

mod common;

use common::space::*;
use common::*;
use easylabs_graph_model::{
    CanvasPoint, ConnectPreview, ConnectRefusal, ConnectSession, GraphDoc, LayoutSpacing,
    PasteError, WireEnd, can_connect, copy_fragment, plan_duplicate, plan_paste,
};
use easylabs_ir::{Graph, NodeId};
use std::collections::BTreeSet;

fn id(name: &str) -> NodeId {
    NodeId::new(name)
}

fn end(node: &str, input: &str) -> WireEnd {
    WireEnd::Input {
        node: id(node),
        input: input.to_owned(),
    }
}

#[test]
fn can_connect_refuses_the_same_node_inputs_from_the_data_and_unknown_ports() {
    let doc = sample_doc();
    let catalog = catalog();
    let check =
        |from: (&str, &str), to: &WireEnd| can_connect(&doc, &catalog, &port(from.0, from.1), to);
    assert_eq!(
        check(("linear_1", "out"), &end("linear_1", "x")),
        Err(ConnectRefusal::SameNode)
    );
    assert_eq!(
        check(("embedding_1", "out"), &end("input_ids_1", "ids")),
        Err(ConnectRefusal::BatchInput {
            input: "ids".to_owned()
        })
    );
    assert!(matches!(
        check(("embedding_1", "nope"), &end("linear_1", "x")),
        Err(ConnectRefusal::UnknownOutput { .. })
    ));
    assert!(matches!(
        check(("ghost", "out"), &end("linear_1", "x")),
        Err(ConnectRefusal::UnknownOutput { .. })
    ));
    assert!(matches!(
        check(("embedding_1", "out"), &end("linear_1", "nope")),
        Err(ConnectRefusal::UnknownInput { .. })
    ));
    assert!(matches!(
        check(
            ("embedding_1", "out"),
            &WireEnd::GraphOutput { position: 2 }
        ),
        Err(ConnectRefusal::UnknownInput { .. })
    ));
    assert_eq!(
        check(("embedding_1", "out"), &end("linear_1", "x")),
        Err(ConnectRefusal::AlreadyConnected)
    );
}

#[test]
fn can_connect_refuses_a_cycle_and_names_its_path() {
    let doc = sample_doc();
    let refusal = can_connect(
        &doc,
        &catalog(),
        &port("linear_1", "out"),
        &end("embedding_1", "x"),
    );
    assert_eq!(
        refusal,
        Err(ConnectRefusal::WouldCycle {
            path: vec![id("embedding_1"), id("linear_1")]
        })
    );
    let refusal = can_connect(
        &doc,
        &catalog(),
        &port("linear_1", "out"),
        &end("embedding_1", "x"),
    );
    assert_eq!(refusal.unwrap_err().code(), "EL-GRAPH-303");
}

#[test]
fn can_connect_tells_what_a_wire_replaces() {
    let doc = sample_doc();
    let catalog = catalog();
    assert_eq!(
        can_connect(
            &doc,
            &catalog,
            &port("input_ids_1", "out"),
            &end("linear_1", "x")
        ),
        Ok(ConnectPreview {
            replaces: Some(port("embedding_1", "out"))
        })
    );
    assert_eq!(
        can_connect(
            &doc,
            &catalog,
            &port("embedding_1", "out"),
            &WireEnd::GraphOutput { position: 0 }
        ),
        Ok(ConnectPreview {
            replaces: Some(port("linear_1", "out"))
        })
    );
    assert_eq!(
        can_connect(
            &doc,
            &catalog,
            &port("embedding_1", "out"),
            &WireEnd::GraphOutput { position: 1 }
        ),
        Ok(ConnectPreview { replaces: None }),
        "the free slot appends"
    );
}

#[test]
fn every_refusal_has_a_code_and_a_message() {
    let refusals = [
        ConnectRefusal::SameNode,
        ConnectRefusal::BatchInput {
            input: "ids".to_owned(),
        },
        ConnectRefusal::WouldCycle {
            path: vec![id("a"), id("b")],
        },
        ConnectRefusal::UnknownOutput {
            port: port("a", "out"),
        },
        ConnectRefusal::UnknownInput { end: end("a", "x") },
        ConnectRefusal::AlreadyConnected,
    ];
    let codes: BTreeSet<&str> = refusals.iter().map(ConnectRefusal::code).collect();
    assert_eq!(codes.len(), refusals.len());
    assert!(codes.iter().all(|code| code.starts_with("EL-GRAPH-3")));
    for refusal in &refusals {
        assert!(refusal.message().key.starts_with("graph.connect.refused."));
    }
}

#[test]
fn a_connect_session_offers_what_fits_nearest_first() {
    let mut graph = sample_graph();
    graph.nodes.push(node("relu_1", "std.relu", &[], &[]));
    graph.nodes.push(node("relu_2", "std.relu", &[], &[]));
    let mut layout = layout_for(&graph);
    layout.positions.insert(id("relu_1"), [400.0, 600.0]);
    layout.positions.insert(id("relu_2"), [200.0, 200.0]);
    let (doc, _) = GraphDoc::new(graph, layout).unwrap();
    let catalog = catalog();
    let cache = synced_cache(&doc, &catalog);
    let session = ConnectSession::start(&doc, &catalog, &cache, port("embedding_1", "out"));
    let targets: Vec<&WireEnd> = session
        .candidates
        .iter()
        .map(|candidate| &candidate.to)
        .collect();
    // Not embedding_1.x (same node), not linear_1.x (wired from here already), not
    // input_ids_1.ids (from the data).
    assert_eq!(targets[0], &end("relu_2", "x"), "{targets:?}");
    assert!(targets.contains(&&end("relu_1", "x")));
    assert!(targets.contains(&&WireEnd::GraphOutput { position: 1 }));
    assert!(!targets.contains(&&end("linear_1", "x")));
    assert!(!targets.contains(&&end("embedding_1", "x")));
    let from = cache.port_position(&easylabs_graph_model::PortAddr::Output {
        node: id("embedding_1"),
        port: "out".to_owned(),
    });
    let distance = |to: &WireEnd| {
        let at = match to {
            WireEnd::Input { node, input } => cache.node(node).and_then(|shape| shape.input(input)),
            WireEnd::GraphOutput { position } => cache.slot_position(*position),
        };
        at.unwrap().distance(from.unwrap())
    };
    assert!(
        targets
            .windows(2)
            .all(|pair| distance(pair[0]) <= distance(pair[1]))
    );
    let mut walking = session.clone();
    walking.step(false);
    assert_eq!(
        walking.index,
        session.candidates.len() - 1,
        "back from the first wraps"
    );
}

#[test]
fn a_session_offers_exactly_the_ends_can_connect_allows() {
    for seed in [4, 9] {
        let synthetic = easylabs_graph_model::testing::synthetic_graph(60, 2, seed);
        let (doc, _) = GraphDoc::new(synthetic.graph, synthetic.layout).unwrap();
        let cache = synced_cache(&doc, &synthetic.catalog);
        let mut ends: Vec<WireEnd> = (0..=doc.graph().outputs.len())
            .map(|position| WireEnd::GraphOutput { position })
            .collect();
        for node in &doc.graph().nodes {
            for input in &synthetic.catalog.ports_of(node, doc.graph()).inputs {
                ends.push(end(node.id.as_str(), &input.name));
            }
        }
        for node in doc.graph().nodes.iter().step_by(7) {
            for output in &synthetic.catalog.ports_of(node, doc.graph()).outputs {
                let from = port(node.id.as_str(), output);
                let session = ConnectSession::start(&doc, &synthetic.catalog, &cache, from.clone());
                let offered: BTreeSet<(WireEnd, Option<easylabs_ir::PortRef>)> = session
                    .candidates
                    .into_iter()
                    .map(|candidate| (candidate.to, candidate.replaces))
                    .collect();
                let allowed: BTreeSet<(WireEnd, Option<easylabs_ir::PortRef>)> = ends
                    .iter()
                    .filter_map(|to| {
                        let preview = can_connect(&doc, &synthetic.catalog, &from, to).ok()?;
                        Some((to.clone(), preview.replaces))
                    })
                    .collect();
                assert_eq!(offered, allowed, "from {from:?}");
            }
        }
    }
}

#[test]
fn a_copied_fragment_holds_the_nodes_and_their_inner_wires() {
    let doc = sample_doc();
    let text = copy_fragment(&doc, &BTreeSet::from([id("linear_1"), id("embedding_1")])).unwrap();
    let fragment = Graph::from_json(text.as_bytes()).unwrap();
    let ids: Vec<&str> = fragment.nodes.iter().map(|node| node.id.as_str()).collect();
    assert_eq!(
        ids,
        ["embedding_1", "linear_1"],
        "in the order of the node list"
    );
    assert!(
        fragment.nodes[0].inputs.is_empty(),
        "the wire from outside is left out"
    );
    assert_eq!(fragment.nodes[1].inputs["x"], port("embedding_1", "out"));
    assert!(fragment.outputs.is_empty());
}

#[test]
fn pasting_renames_ids_that_exist_and_keeps_the_rest() {
    let doc = sample_doc();
    let mut fragment = Graph {
        schema_version: 1,
        name: "fragment".to_owned(),
        nodes: vec![
            node(
                "linear_1",
                "std.linear",
                &[("x", port("outside", "out"))],
                &[],
            ),
            node("fresh", "std.relu", &[("x", port("linear_1", "out"))], &[]),
            node(
                "linear_2",
                "std.linear",
                &[("x", port("fresh", "out"))],
                &[],
            ),
        ],
        outputs: vec![],
    };
    let text = String::from_utf8(fragment.to_json().unwrap()).unwrap();
    let at = CanvasPoint::new(1000.0, 500.0);
    let (edit, added) = plan_paste(
        &doc,
        &text,
        at,
        &catalog(),
        &metrics(),
        &LayoutSpacing::default(),
        &limits(),
    )
    .unwrap();
    // linear_1 exists, so it becomes linear_2; the pasted linear_2 then becomes linear_3.
    assert_eq!(added, [id("linear_2"), id("fresh"), id("linear_3")]);
    let mut pasted = doc.clone();
    pasted.apply(&edit).unwrap();
    let node = |name: &str| pasted.node(&id(name)).unwrap();
    assert!(
        node("linear_2").inputs.is_empty(),
        "a wire to a node outside the fragment is dropped"
    );
    assert_eq!(node("fresh").inputs["x"], port("linear_2", "out"));
    assert_eq!(node("linear_3").inputs["x"], port("fresh", "out"));
    let corner = added
        .iter()
        .map(|added| pasted.position(added).unwrap())
        .fold(CanvasPoint::new(f32::MAX, f32::MAX), |low, p| {
            CanvasPoint::new(low.x.min(p.x), low.y.min(p.y))
        });
    assert_eq!(corner, at, "the fragment starts at the paste point");
    fragment.nodes.clear();
    let empty = String::from_utf8(fragment.to_json().unwrap()).unwrap();
    assert!(
        plan_paste(
            &doc,
            &empty,
            at,
            &catalog(),
            &metrics(),
            &LayoutSpacing::default(),
            &limits()
        )
        .is_err()
    );
}

#[test]
fn pasting_keeps_to_the_node_limit_and_refuses_text_that_is_no_graph() {
    let doc = sample_doc();
    let mut small = limits();
    small.max_nodes = 4;
    let text = copy_fragment(&doc, &BTreeSet::from([id("linear_1"), id("embedding_1")])).unwrap();
    let refused = plan_paste(
        &doc,
        &text,
        CanvasPoint::new(0.0, 0.0),
        &catalog(),
        &metrics(),
        &LayoutSpacing::default(),
        &small,
    );
    assert!(matches!(
        refused,
        Err(PasteError::Edit(
            easylabs_graph_model::EditError::TooManyNodes { maximum: 4 }
        ))
    ));
    let refused = plan_paste(
        &doc,
        "{",
        CanvasPoint::new(0.0, 0.0),
        &catalog(),
        &metrics(),
        &LayoutSpacing::default(),
        &limits(),
    );
    let error = refused.unwrap_err();
    assert!(matches!(error, PasteError::Graph(_)));
    assert!(error.code().starts_with("EL-"));
}

#[test]
fn duplicating_keeps_wires_from_outside_and_offsets_the_places() {
    let doc = sample_doc();
    let offset = easylabs_graph_model::CanvasVec::new(32.0, 32.0);
    let set = BTreeSet::from([id("embedding_1"), id("linear_1")]);
    let (edit, added) = plan_duplicate(&doc, &set, offset, &limits()).unwrap();
    assert_eq!(added, [id("embedding_2"), id("linear_2")]);
    let mut copy = doc.clone();
    copy.apply(&edit).unwrap();
    assert_eq!(
        copy.node(&id("embedding_2")).unwrap().inputs["x"],
        port("input_ids_1", "out")
    );
    assert_eq!(
        copy.node(&id("linear_2")).unwrap().inputs["x"],
        port("embedding_2", "out")
    );
    assert_eq!(
        copy.position(&id("linear_2")).unwrap(),
        doc.position(&id("linear_1")).unwrap() + offset
    );
    assert_eq!(
        copy.node(&id("linear_2")).unwrap().params,
        doc.node(&id("linear_1")).unwrap().params
    );
}

/// Two nodes at one place look like one: the second copy would seem not to have come, and be
/// found only by the problems it has.
#[test]
fn copies_never_stand_on_each_other() {
    let mut doc = sample_doc();
    let both = BTreeSet::from([id("linear_1"), id("embedding_1")]);
    let text = copy_fragment(&doc, &both).unwrap();
    let step = easylabs_graph_model::CanvasVec::new(32.0, 32.0);
    for _ in 0..3 {
        let (edit, _) = plan_duplicate(&doc, &both, step, &limits()).unwrap();
        doc.apply(&edit).unwrap();
        let (edit, _) = plan_paste(
            &doc,
            &text,
            CanvasPoint::new(640.0, 400.0),
            &catalog(),
            &metrics(),
            &LayoutSpacing::default(),
            &limits(),
        )
        .unwrap();
        doc.apply(&edit).unwrap();
    }
    let places = doc.layout().positions.values();
    let places: Vec<_> = places.map(|at| CanvasPoint::from_array(*at)).collect();
    assert_eq!(places.len(), 15);
    for (index, place) in places.iter().enumerate() {
        for other in &places[index + 1..] {
            assert!(place.distance(*other) > 16.0, "{place:?}: {places:?}");
        }
    }
}
