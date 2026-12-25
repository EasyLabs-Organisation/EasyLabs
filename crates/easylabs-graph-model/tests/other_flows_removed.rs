//! The stored places of the other flow directions follow removing, renaming and undoing:
//! a removed node leaves no place behind, and undo brings its place back.

mod common;

use common::space::*;
use common::*;
use easylabs_graph_model::{Edit, FlowDirection, GraphDoc, LayoutSpacing, MeasuredSizes};
use easylabs_ir::NodeId;
use std::collections::BTreeSet;

fn switch(doc: &GraphDoc, to: FlowDirection) -> Edit {
    doc.plan_switch_flow(
        to,
        &catalog(),
        &metrics(),
        &LayoutSpacing::default(),
        &MeasuredSizes::default(),
    )
    .expect("the direction changes")
}

fn stored_anywhere(doc: &GraphDoc, node: &NodeId) -> bool {
    doc.layout()
        .other_flows
        .values()
        .any(|stored| stored.positions.contains_key(node))
}

#[test]
fn a_removed_node_leaves_no_stored_place_and_undo_brings_it_back() {
    let mut doc = sample_doc();
    let left_to_right = doc.layout().positions.clone();
    let to_top = switch(&doc, FlowDirection::TopToBottom);
    doc.apply(&to_top).expect("switches");
    let removed = NodeId::new("linear_1");
    assert!(stored_anywhere(&doc, &removed));

    let remove = doc
        .plan_remove(&BTreeSet::from([removed.clone()]))
        .expect("removable");
    doc.apply(&remove).expect("removes");
    assert!(
        !stored_anywhere(&doc, &removed),
        "a saved layout names no removed node"
    );

    // Another node takes the free name and gives it back.
    let rename = Edit::RenameNode {
        from: NodeId::new("embedding_1"),
        to: removed.clone(),
    };
    doc.apply(&rename).expect("renames");
    doc.apply(&rename.inverse()).expect("undoes the rename");
    doc.apply(&remove.inverse()).expect("undoes the removal");

    let back = switch(&doc, FlowDirection::LeftToRight);
    doc.apply(&back).expect("switches back");
    assert_eq!(doc.layout().positions, left_to_right);
}

#[test]
fn a_reopened_layout_keeps_only_places_of_its_nodes() {
    let mut doc = sample_doc();
    let to_top = switch(&doc, FlowDirection::TopToBottom);
    doc.apply(&to_top).expect("switches");
    let remove = doc
        .plan_remove(&BTreeSet::from([NodeId::new("linear_1")]))
        .expect("removable");
    doc.apply(&remove).expect("removes");
    let (graph, layout) = doc.clone().into_parts();
    let saved = layout.clone();
    let (reopened, report) = GraphDoc::new(graph, layout).expect("valid");
    assert!(report.dropped.is_empty(), "{report:?}");
    assert_eq!(reopened.layout(), &saved);
}
