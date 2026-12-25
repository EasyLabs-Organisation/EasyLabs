//! The places of the nodes per flow direction.

mod common;

use common::space::*;
use common::*;
use easylabs_graph_model::{
    Edit, FlowDirection, GraphDoc, GraphLayout, LayoutSpacing, MeasuredSizes, auto_layout_sized,
};
use easylabs_ir::NodeId;

fn switch(doc: &GraphDoc, to: FlowDirection) -> Option<Edit> {
    doc.plan_switch_flow(
        to,
        &catalog(),
        &metrics(),
        &LayoutSpacing::default(),
        &MeasuredSizes::default(),
    )
}

#[test]
fn each_direction_keeps_its_own_places() {
    let mut doc = sample_doc();
    assert_eq!(doc.flow(), FlowDirection::LeftToRight);
    assert_eq!(switch(&doc, FlowDirection::LeftToRight), None);
    let left_to_right = snapshot(&doc);

    // The first switch arranges the graph anew and keeps the old places.
    let edit = switch(&doc, FlowDirection::TopToBottom).unwrap();
    doc.apply(&edit).unwrap();
    assert_eq!(doc.flow(), FlowDirection::TopToBottom);
    let arranged = auto_layout_sized(
        doc.graph(),
        &catalog(),
        &metrics(),
        &LayoutSpacing::default(),
        &MeasuredSizes::default(),
    );
    for (node, at) in &arranged {
        assert_eq!(doc.position(node), Some(*at), "{node}");
    }
    let stored = &doc.layout().other_flows[&FlowDirection::LeftToRight];
    assert_eq!(stored.positions, left_to_right.layout.positions);
    assert_eq!(doc.output_anchor(), None, "it stands beside what it reads");

    // Moved in this direction, the node keeps the new place only here.
    let linear = NodeId::new("linear_1");
    let edit = doc
        .plan_move(&[(linear.clone(), point(-300.0, 900.0))])
        .unwrap();
    doc.apply(&edit).unwrap();

    let edit = switch(&doc, FlowDirection::LeftToRight).unwrap();
    doc.apply(&edit).unwrap();
    assert_eq!(doc.layout().positions, left_to_right.layout.positions);
    assert_eq!(
        doc.layout().other_flows[&FlowDirection::TopToBottom].positions[&linear],
        [-300.0, 900.0]
    );

    let edit = switch(&doc, FlowDirection::TopToBottom).unwrap();
    doc.apply(&edit).unwrap();
    assert_eq!(doc.position(&linear), Some(point(-300.0, 900.0)));
}

#[test]
fn a_switch_is_undone_exactly() {
    let mut doc = sample_doc();
    let before = snapshot(&doc);
    let revision = doc.revision();
    let edit = switch(&doc, FlowDirection::TopToBottom).unwrap();
    doc.apply(&edit).unwrap();
    assert_ne!(snapshot(&doc), before);
    doc.apply(&edit.inverse()).unwrap();
    assert_eq!(snapshot(&doc), before);
    assert_eq!(doc.revision(), revision + 2);
    // A stale switch changes nothing.
    assert!(doc.apply(&edit.inverse()).is_err());
    assert_eq!(snapshot(&doc), before);
}

#[test]
fn nodes_added_in_the_other_direction_get_a_place_beside_the_stored_ones() {
    let mut doc = sample_doc();
    let edit = switch(&doc, FlowDirection::TopToBottom).unwrap();
    doc.apply(&edit).unwrap();
    let edit = doc
        .plan_add_node(
            &easylabs_ir::BlockId::new("std.input_ids"),
            point(5.0, 5.0),
            &limits(),
        )
        .unwrap();
    doc.apply(&edit).unwrap();
    let added = doc.graph().nodes.last().unwrap().id.clone();

    let edit = switch(&doc, FlowDirection::LeftToRight).unwrap();
    doc.apply(&edit).unwrap();
    let stored_right = ["input_ids_1", "embedding_1", "linear_1"]
        .iter()
        .map(|id| doc.position(&NodeId::new(*id)).unwrap().x + metrics().min_width)
        .fold(f32::MIN, f32::max);
    let place = doc.position(&added).unwrap();
    assert!(place.x >= stored_right, "{place:?} right of {stored_right}");
}

#[test]
fn renaming_moves_the_stored_places_along() {
    let mut doc = sample_doc();
    let edit = switch(&doc, FlowDirection::TopToBottom).unwrap();
    doc.apply(&edit).unwrap();
    let edit = doc
        .plan_rename(&NodeId::new("linear_1"), &NodeId::new("head_1"), &limits())
        .unwrap();
    doc.apply(&edit).unwrap();
    let stored = &doc.layout().other_flows[&FlowDirection::LeftToRight];
    assert!(stored.positions.contains_key(&NodeId::new("head_1")));
    assert!(!stored.positions.contains_key(&NodeId::new("linear_1")));
}

#[test]
fn the_places_of_every_direction_survive_the_file() {
    let mut doc = sample_doc();
    let edit = switch(&doc, FlowDirection::TopToBottom).unwrap();
    doc.apply(&edit).unwrap();
    let layout = doc.layout().clone();
    let bytes = layout.to_json().unwrap();
    let text = String::from_utf8(bytes.clone()).unwrap();
    assert!(text.contains("\"top_to_bottom\""), "{text}");
    assert!(text.contains("\"left_to_right\""), "{text}");
    let read = GraphLayout::from_json(&bytes).unwrap();
    assert_eq!(read, layout);
    let (reopened, report) = GraphDoc::new(sample_graph(), read).unwrap();
    assert!(report.dropped.is_empty());
    assert_eq!(reopened.flow(), FlowDirection::TopToBottom);
}
