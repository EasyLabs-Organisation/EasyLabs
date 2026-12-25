//! Edits on the document: every edit carries what its inverse needs.

mod common;

use common::*;
use easylabs_graph_model::{Edit, EditError, GraphDoc, WireEnd, WireId};
use easylabs_ir::{BlockId, NodeId, ParamValue};
use std::collections::BTreeSet;

fn input(node: &str, input: &str) -> WireEnd {
    WireEnd::Input {
        node: NodeId::new(node),
        input: input.to_owned(),
    }
}

fn ids(names: &[&str]) -> BTreeSet<NodeId> {
    names.iter().map(|name| NodeId::new(*name)).collect()
}

/// Applies `edit`, checks that it changed something, applies its inverse and checks that
/// the document is exactly as before.
fn round_trip(doc: &mut GraphDoc, edit: &Edit) {
    let before = snapshot(doc);
    doc.apply(edit).expect("the edit applies");
    assert_ne!(snapshot(doc), before, "the edit changed nothing: {edit:?}");
    doc.apply(&edit.inverse()).expect("the inverse applies");
    assert_eq!(
        snapshot(doc),
        before,
        "the inverse did not restore: {edit:?}"
    );
}

#[test]
fn every_edit_and_its_inverse_restore_the_document() {
    let mut doc = sample_doc();
    let limits = limits();
    let ids_out = port("input_ids_1", "out");
    let edits = vec![
        doc.plan_add_node(&BlockId::new("std.relu"), point(5.0, 6.0), &limits)
            .unwrap(),
        doc.plan_remove(&ids(&["embedding_1"])).unwrap(),
        doc.plan_remove(&ids(&["input_ids_1", "linear_1"])).unwrap(),
        doc.plan_connect(ids_out.clone(), input("linear_1", "x"))
            .unwrap(),
        doc.plan_connect(ids_out.clone(), WireEnd::GraphOutput { position: 1 })
            .unwrap(),
        doc.plan_connect(ids_out, WireEnd::GraphOutput { position: 0 })
            .unwrap(),
        doc.plan_disconnect(&input("embedding_1", "x")).unwrap(),
        doc.plan_disconnect(&WireEnd::GraphOutput { position: 0 })
            .unwrap(),
        doc.plan_move(&[
            (NodeId::new("linear_1"), point(-3.5, 7.25)),
            (NodeId::new("embedding_1"), point(1.0, 2.0)),
        ])
        .unwrap(),
        doc.plan_set_param(&NodeId::new("linear_1"), "dim", Some(ParamValue::Int(16)))
            .unwrap(),
        doc.plan_set_param(&NodeId::new("linear_1"), "dim", None)
            .unwrap(),
        doc.plan_set_param(
            &NodeId::new("linear_1"),
            "bias",
            Some(ParamValue::Bool(false)),
        )
        .unwrap(),
        doc.plan_rename(&NodeId::new("embedding_1"), &NodeId::new("tokens"), &limits)
            .unwrap(),
        doc.plan_replace_block(
            &NodeId::new("linear_1"),
            BlockId::new("std.relu"),
            params(&[]),
            &catalog(),
        )
        .unwrap(),
        doc.plan_add_output(port("embedding_1", "out"), &limits)
            .unwrap(),
        doc.plan_remove_output(0).unwrap(),
    ];
    for edit in &edits {
        round_trip(&mut doc, edit);
    }
}

#[test]
fn removing_a_node_cuts_its_wires_and_undo_restores_them_in_place() {
    let mut graph = sample_graph();
    graph.outputs = vec![
        port("embedding_1", "out"),
        port("linear_1", "out"),
        port("embedding_1", "out"),
    ];
    let mut doc = doc_of(graph);
    let before = snapshot(&doc);
    let edit = doc.plan_remove(&ids(&["embedding_1"])).unwrap();
    doc.apply(&edit).unwrap();

    let graph = doc.graph();
    assert_eq!(graph.nodes.len(), 2);
    let linear = graph
        .nodes
        .iter()
        .find(|node| node.id.as_str() == "linear_1");
    assert!(
        linear.unwrap().inputs.is_empty(),
        "the wire into linear_1 is cut"
    );
    assert_eq!(graph.outputs, vec![port("linear_1", "out")]);
    assert!(doc.position(&NodeId::new("embedding_1")).is_none());

    doc.apply(&edit.inverse()).unwrap();
    assert_eq!(snapshot(&doc), before);
    assert_eq!(
        doc.graph().nodes[1].id.as_str(),
        "embedding_1",
        "same place"
    );
}

#[test]
fn removing_nodes_that_are_wired_to_each_other_undoes_exactly() {
    let mut graph = sample_graph();
    // A wire against the list order, so that removal order matters.
    graph.nodes[0]
        .inputs
        .insert("extra".to_owned(), port("linear_1", "out"));
    let mut doc = doc_of(graph);
    let before = snapshot(&doc);
    let edit = doc
        .plan_remove(&ids(&["input_ids_1", "embedding_1", "linear_1"]))
        .unwrap();
    doc.apply(&edit).unwrap();
    assert!(doc.graph().nodes.is_empty());
    assert!(doc.graph().outputs.is_empty());
    assert!(doc.layout().positions.is_empty());
    doc.apply(&edit.inverse()).unwrap();
    assert_eq!(snapshot(&doc), before);
}

#[test]
fn renaming_carries_references_outputs_and_layout() {
    let mut doc = sample_doc();
    let position = doc.position(&NodeId::new("linear_1"));
    let edit = doc
        .plan_rename(&NodeId::new("linear_1"), &NodeId::new("head"), &limits())
        .unwrap();
    doc.apply(&edit).unwrap();
    assert_eq!(doc.graph().nodes[2].id.as_str(), "head");
    assert_eq!(doc.graph().outputs, vec![port("head", "out")]);
    assert_eq!(doc.position(&NodeId::new("head")), position);
    assert!(doc.position(&NodeId::new("linear_1")).is_none());

    let edit = doc
        .plan_rename(
            &NodeId::new("embedding_1"),
            &NodeId::new("tokens"),
            &limits(),
        )
        .unwrap();
    doc.apply(&edit).unwrap();
    assert_eq!(doc.graph().nodes[2].inputs["x"], port("tokens", "out"));
}

#[test]
fn renaming_refuses_taken_and_invalid_names() {
    let doc = sample_doc();
    let limits = limits();
    let taken = doc.plan_rename(
        &NodeId::new("linear_1"),
        &NodeId::new("embedding_1"),
        &limits,
    );
    assert!(matches!(taken, Err(EditError::NodeExists { .. })));
    let invalid = doc.plan_rename(&NodeId::new("linear_1"), &NodeId::new("1st"), &limits);
    assert!(matches!(invalid, Err(EditError::InvalidName { .. })));
    let long = "a".repeat(limits.max_identifier_bytes + 1);
    let too_long = doc.plan_rename(&NodeId::new("linear_1"), &NodeId::new(long), &limits);
    assert!(matches!(too_long, Err(EditError::InvalidName { .. })));
    let unknown = doc.plan_rename(&NodeId::new("nobody"), &NodeId::new("x"), &limits);
    assert!(matches!(unknown, Err(EditError::UnknownNode { .. })));
}

#[test]
fn new_nodes_are_named_after_their_block() {
    let mut doc = sample_doc();
    let limits = limits();
    let edit = doc
        .plan_add_node(&BlockId::new("std.linear"), point(0.0, 0.0), &limits)
        .unwrap();
    let Edit::AddNode { node, index, at } = &edit else {
        panic!("expected AddNode, got {edit:?}");
    };
    assert_eq!(node.id.as_str(), "linear_2");
    assert_eq!(*index, 3, "appended");
    assert_eq!(*at, Some(point(0.0, 0.0)));
    doc.apply(&edit).unwrap();
    let next = doc
        .plan_add_node(&BlockId::new("std.linear"), point(0.0, 0.0), &limits)
        .unwrap();
    assert!(matches!(&next, Edit::AddNode { node, .. } if node.id.as_str() == "linear_3"));

    let odd = doc
        .plan_add_node(&BlockId::new("lab.2d-conv"), point(0.0, 0.0), &limits)
        .unwrap();
    assert!(matches!(&odd, Edit::AddNode { node, .. } if node.id.as_str() == "_2d-conv_1"));
}

#[test]
fn adding_nodes_keeps_to_max_nodes() {
    let doc = sample_doc();
    let mut limits = limits();
    limits.max_nodes = 3;
    let refused = doc.plan_add_node(&BlockId::new("std.relu"), point(0.0, 0.0), &limits);
    assert_eq!(refused, Err(EditError::TooManyNodes { maximum: 3 }));
    limits.max_nodes = 4;
    assert!(
        doc.plan_add_node(&BlockId::new("std.relu"), point(0.0, 0.0), &limits)
            .is_ok()
    );
}

#[test]
fn adding_outputs_keeps_to_max_outputs() {
    let doc = sample_doc();
    let mut limits = limits();
    limits.max_outputs = 1;
    let refused = doc.plan_add_output(port("linear_1", "out"), &limits);
    assert_eq!(refused, Err(EditError::TooManyOutputs { maximum: 1 }));
}

#[test]
fn a_stale_edit_is_refused_and_changes_nothing() {
    let mut doc = sample_doc();
    let before = snapshot(&doc);
    let revision = doc.revision();
    let stale = Edit::SetParam {
        node: NodeId::new("linear_1"),
        name: "dim".to_owned(),
        before: Some(ParamValue::Int(99)),
        after: Some(ParamValue::Int(1)),
    };
    assert!(matches!(doc.apply(&stale), Err(EditError::Stale { .. })));
    // The first part of the group is fine, the second is stale: nothing may stay applied.
    let good = doc
        .plan_set_param(&NodeId::new("linear_1"), "dim", Some(ParamValue::Int(5)))
        .unwrap();
    let group = Edit::Group(vec![good, stale]);
    assert!(doc.apply(&group).is_err());
    assert_eq!(snapshot(&doc), before);
    assert_eq!(doc.revision(), revision);

    let gone = Edit::Disconnect {
        to: input("linear_1", "x"),
        was: port("input_ids_1", "out"),
    };
    assert!(matches!(doc.apply(&gone), Err(EditError::Stale { .. })));
    let unknown = Edit::RenameNode {
        from: NodeId::new("nobody"),
        to: NodeId::new("somebody"),
    };
    assert!(matches!(
        doc.apply(&unknown),
        Err(EditError::UnknownNode { .. })
    ));
}

#[test]
fn the_revision_counts_applied_edits() {
    let mut doc = sample_doc();
    assert_eq!(doc.revision(), 0);
    let edit = doc
        .plan_move(&[(NodeId::new("linear_1"), point(1.0, 1.0))])
        .unwrap();
    doc.apply(&edit).unwrap();
    assert_eq!(doc.revision(), 1);
    doc.apply(&edit.inverse()).unwrap();
    assert_eq!(doc.revision(), 2);
}

#[test]
fn moves_to_a_point_that_is_not_finite_are_refused() {
    let doc = sample_doc();
    let refused = doc.plan_move(&[(NodeId::new("linear_1"), point(f32::NAN, 0.0))]);
    assert!(matches!(refused, Err(EditError::NotFinite { .. })));
    let refused = doc.plan_set_param(
        &NodeId::new("linear_1"),
        "rate",
        Some(ParamValue::Float(f64::INFINITY)),
    );
    assert!(matches!(refused, Err(EditError::NotFinite { .. })));
}

#[test]
fn wires_list_every_input_and_every_graph_output() {
    let doc = sample_doc();
    let wires = doc.wires();
    let ends: Vec<&WireId> = wires.iter().map(|wire| &wire.id).collect();
    assert_eq!(
        ends,
        vec![
            &WireId(input("embedding_1", "x")),
            &WireId(input("linear_1", "x")),
            &WireId(WireEnd::GraphOutput { position: 0 }),
        ]
    );
    assert_eq!(wires[2].from, port("linear_1", "out"));
}

#[test]
fn replacing_a_block_cuts_inputs_the_new_block_does_not_have() {
    let mut doc = sample_doc();
    let edit = doc
        .plan_replace_block(
            &NodeId::new("embedding_1"),
            BlockId::new("std.add"),
            params(&[]),
            &catalog(),
        )
        .unwrap();
    doc.apply(&edit).unwrap();
    let embedding = &doc.graph().nodes[1];
    assert_eq!(embedding.block.as_str(), "std.add");
    assert!(embedding.params.is_empty());
    assert!(embedding.inputs.is_empty(), "std.add has no input x");
    // Its output `out` still exists on std.add, so linear_1 keeps reading it.
    assert_eq!(doc.graph().nodes[2].inputs["x"], port("embedding_1", "out"));
}

#[test]
fn a_document_with_a_repeated_node_id_is_refused() {
    let mut graph = sample_graph();
    graph.nodes.push(node("linear_1", "std.linear", &[], &[]));
    let layout = layout_for(&graph);
    assert!(matches!(
        GraphDoc::new(graph, layout),
        Err(EditError::NodeExists { .. })
    ));
}

#[test]
fn error_codes_are_stable_and_distinct() {
    let errors = [
        EditError::UnknownNode {
            node: NodeId::new("a"),
        },
        EditError::NodeExists {
            node: NodeId::new("a"),
        },
        EditError::InvalidName {
            name: "1".to_owned(),
            fault: easylabs_ir::check_identifier("1", 8).unwrap_err(),
        },
        EditError::TooManyNodes { maximum: 1 },
        EditError::Stale {
            detail: "x".to_owned(),
        },
        EditError::NotFinite {
            what: "x".to_owned(),
        },
        EditError::TooManyOutputs { maximum: 1 },
    ];
    let codes: Vec<&str> = errors.iter().map(EditError::code).collect();
    assert_eq!(
        codes,
        [
            "EL-GRAPH-001",
            "EL-GRAPH-002",
            "EL-GRAPH-003",
            "EL-GRAPH-004",
            "EL-GRAPH-005",
            "EL-GRAPH-006",
            "EL-GRAPH-007"
        ]
    );
}
