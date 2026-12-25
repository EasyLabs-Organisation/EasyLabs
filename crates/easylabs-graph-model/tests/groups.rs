//! Groups of nodes: made, nested, dissolved, collapsed, renamed and moved, all undoable.

mod common;

use common::*;
use easylabs_graph_model::{
    CanvasVec, Edit, EditError, EditLabel, Entry, GraphDoc, GraphLayout, History, NodeGroup,
    check_groups,
};
use easylabs_ir::NodeId;
use std::collections::BTreeSet;

fn ids(names: &[&str]) -> BTreeSet<NodeId> {
    names.iter().map(|name| NodeId::new(*name)).collect()
}

fn commit(history: &mut History, doc: &mut GraphDoc, edit: Edit, label: EditLabel) {
    history
        .commit(
            doc,
            Entry {
                edit,
                label,
                merge: None,
            },
        )
        .unwrap();
}

#[test]
fn a_group_is_made_nested_and_dissolved_and_undo_restores_each_step() {
    let mut doc = sample_doc();
    let mut history = History::new(64);
    let start = snapshot(&doc);

    let edit = doc
        .plan_group(&ids(&["embedding_1", "linear_1"]), "Body")
        .unwrap();
    commit(&mut history, &mut doc, edit, EditLabel::MakeGroup);
    let outer = doc.groups()[0].clone();
    assert_eq!(outer.id, "group_1");
    assert_eq!(outer.title, "Body");
    assert_eq!(outer.members, ids(&["embedding_1", "linear_1"]));
    assert_eq!(
        doc.group_of(&NodeId::new("linear_1"))
            .map(|group| group.id.as_str()),
        Some("group_1")
    );
    let one_group = snapshot(&doc);

    // A part of the group becomes an inner group.
    let edit = doc.plan_group(&ids(&["linear_1"]), "Head").unwrap();
    commit(&mut history, &mut doc, edit, EditLabel::MakeGroup);
    let inner = doc.group("group_2").unwrap().clone();
    assert_eq!(inner.parent.as_deref(), Some("group_1"));
    assert_eq!(inner.members, ids(&["linear_1"]));
    assert_eq!(doc.group("group_1").unwrap().members, ids(&["embedding_1"]));
    assert_eq!(
        doc.group_nodes("group_1"),
        vec![NodeId::new("embedding_1"), NodeId::new("linear_1")]
    );
    let nested = snapshot(&doc);

    // Grouping the whole outer group with one more node wraps it.
    let edit = doc
        .plan_group(&ids(&["input_ids_1", "embedding_1", "linear_1"]), "All")
        .unwrap();
    commit(&mut history, &mut doc, edit, EditLabel::MakeGroup);
    let all = doc.group("group_3").unwrap().clone();
    assert_eq!(all.parent, None);
    assert_eq!(all.members, ids(&["input_ids_1"]));
    assert_eq!(
        doc.group("group_1").unwrap().parent.as_deref(),
        Some("group_3")
    );
    check_groups(doc.groups()).unwrap();

    // Dissolving the outer group hands its content to the group around it.
    let edit = doc.plan_ungroup("group_1").unwrap();
    commit(&mut history, &mut doc, edit, EditLabel::Ungroup);
    assert!(doc.group("group_1").is_none());
    assert_eq!(
        doc.group("group_3").unwrap().members,
        ids(&["input_ids_1", "embedding_1"])
    );
    assert_eq!(
        doc.group("group_2").unwrap().parent.as_deref(),
        Some("group_3")
    );

    history.undo(&mut doc).unwrap();
    history.undo(&mut doc).unwrap();
    assert_eq!(snapshot(&doc), nested);
    history.undo(&mut doc).unwrap();
    assert_eq!(snapshot(&doc), one_group);
    history.undo(&mut doc).unwrap();
    assert_eq!(snapshot(&doc), start);
    for _ in 0..4 {
        history.redo(&mut doc).unwrap();
    }
    assert!(doc.group("group_1").is_none());
    assert_eq!(doc.groups().len(), 2);
}

#[test]
fn a_collapsed_group_hides_its_nodes_and_inner_groups() {
    let mut doc = sample_doc();
    let edit = doc
        .plan_group(&ids(&["embedding_1", "linear_1"]), "Body")
        .unwrap();
    doc.apply(&edit).unwrap();
    let edit = doc.plan_group(&ids(&["linear_1"]), "Head").unwrap();
    doc.apply(&edit).unwrap();
    assert_eq!(doc.hidden_by(&NodeId::new("linear_1")), None);

    let edit = doc.plan_collapse("group_2", true).unwrap().unwrap();
    doc.apply(&edit).unwrap();
    assert_eq!(
        doc.hidden_by(&NodeId::new("linear_1"))
            .map(|group| group.id.as_str()),
        Some("group_2")
    );
    let edit = doc.plan_collapse("group_1", true).unwrap().unwrap();
    doc.apply(&edit).unwrap();
    // The outermost collapsed group is the box that is drawn.
    assert_eq!(
        doc.hidden_by(&NodeId::new("linear_1"))
            .map(|group| group.id.as_str()),
        Some("group_1")
    );
    assert_eq!(
        doc.group_hidden_by("group_2")
            .map(|group| group.id.as_str()),
        Some("group_1")
    );
    assert_eq!(doc.hidden_by(&NodeId::new("input_ids_1")), None);
    assert_eq!(doc.plan_collapse("group_1", true), Ok(None));
    let edit = doc.plan_collapse("group_1", false).unwrap().unwrap();
    doc.apply(&edit).unwrap();
    assert_eq!(
        doc.hidden_by(&NodeId::new("linear_1"))
            .map(|group| group.id.as_str()),
        Some("group_2")
    );
}

#[test]
fn a_group_is_renamed_and_moved_with_everything_in_it() {
    let mut doc = sample_doc();
    let edit = doc
        .plan_group(&ids(&["embedding_1", "linear_1"]), "Body")
        .unwrap();
    doc.apply(&edit).unwrap();
    let edit = doc.plan_group(&ids(&["linear_1"]), "Head").unwrap();
    doc.apply(&edit).unwrap();

    let edit = doc
        .plan_retitle_group("group_1", "Trunk", Some("2 layers"))
        .unwrap()
        .unwrap();
    doc.apply(&edit).unwrap();
    let group = doc.group("group_1").unwrap();
    assert_eq!(group.title, "Trunk");
    assert_eq!(group.note.as_deref(), Some("2 layers"));
    assert_eq!(
        doc.plan_retitle_group("group_1", "Trunk", Some("2 layers")),
        Ok(None)
    );

    let before: Vec<_> = ["input_ids_1", "embedding_1", "linear_1"]
        .iter()
        .map(|id| doc.position(&NodeId::new(*id)).unwrap())
        .collect();
    let edit = doc
        .plan_move_group("group_1", CanvasVec::new(15.0, -5.0))
        .unwrap();
    doc.apply(&edit).unwrap();
    assert_eq!(doc.position(&NodeId::new("input_ids_1")), Some(before[0]));
    assert_eq!(
        doc.position(&NodeId::new("embedding_1")),
        Some(before[1] + CanvasVec::new(15.0, -5.0))
    );
    assert_eq!(
        doc.position(&NodeId::new("linear_1")),
        Some(before[2] + CanvasVec::new(15.0, -5.0))
    );
}

#[test]
fn removing_grouped_nodes_dissolves_empty_groups_and_undo_brings_them_back() {
    let mut doc = sample_doc();
    let mut history = History::new(16);
    let edit = doc
        .plan_group(&ids(&["embedding_1", "linear_1"]), "Body")
        .unwrap();
    commit(&mut history, &mut doc, edit, EditLabel::MakeGroup);
    let edit = doc.plan_group(&ids(&["linear_1"]), "Head").unwrap();
    commit(&mut history, &mut doc, edit, EditLabel::MakeGroup);
    let grouped = snapshot(&doc);

    let edit = doc.plan_remove(&ids(&["linear_1"])).unwrap();
    commit(
        &mut history,
        &mut doc,
        edit,
        EditLabel::RemoveNodes { count: 1 },
    );
    assert!(
        doc.group("group_2").is_none(),
        "the empty inner group is gone"
    );
    assert_eq!(doc.group("group_1").unwrap().members, ids(&["embedding_1"]));
    history.undo(&mut doc).unwrap();
    assert_eq!(snapshot(&doc), grouped);

    // A grouped node cannot be removed by a bare edit that ignores its group.
    let bare = Edit::RemoveNode {
        node: doc.node(&NodeId::new("linear_1")).unwrap().clone(),
        at: doc.position(&NodeId::new("linear_1")),
        index: 2,
        cut: vec![(
            easylabs_graph_model::WireEnd::GraphOutput { position: 0 },
            port("linear_1", "out"),
        )],
    };
    assert!(matches!(doc.apply(&bare), Err(EditError::Stale { .. })));
    assert_eq!(snapshot(&doc), grouped);
}

#[test]
fn renaming_a_node_keeps_it_in_its_group() {
    let mut doc = sample_doc();
    let edit = doc.plan_group(&ids(&["linear_1"]), "Head").unwrap();
    doc.apply(&edit).unwrap();
    let edit = doc
        .plan_rename(&NodeId::new("linear_1"), &NodeId::new("head_1"), &limits())
        .unwrap();
    doc.apply(&edit).unwrap();
    assert_eq!(doc.group("group_1").unwrap().members, ids(&["head_1"]));
    assert_eq!(
        doc.group_of(&NodeId::new("head_1"))
            .map(|group| group.id.as_str()),
        Some("group_1")
    );
    doc.apply(&edit.inverse()).unwrap();
    assert_eq!(doc.group("group_1").unwrap().members, ids(&["linear_1"]));
}

#[test]
fn broken_groups_are_refused_with_their_codes() {
    let doc = sample_doc();
    assert_eq!(
        doc.plan_group(&BTreeSet::new(), "x"),
        Err(EditError::NothingToGroup)
    );
    assert_eq!(EditError::NothingToGroup.code(), "EL-GRAPH-008");
    let unknown = doc.plan_ungroup("nope").unwrap_err();
    assert_eq!(unknown.code(), "EL-GRAPH-009");
    assert!(doc.plan_group(&ids(&["ghost"]), "x").is_err());

    let a = NodeGroup::new("a", "A", [NodeId::new("linear_1")]);
    let twice = NodeGroup::new("b", "B", [NodeId::new("linear_1")]);
    let empty = NodeGroup::new("c", "C", []);
    let mut cycle_a = NodeGroup::new("x", "X", [NodeId::new("input_ids_1")]);
    cycle_a.parent = Some("y".to_owned());
    let mut cycle_b = NodeGroup::new("y", "Y", [NodeId::new("embedding_1")]);
    cycle_b.parent = Some("x".to_owned());
    let mut orphan = NodeGroup::new("o", "O", [NodeId::new("input_ids_1")]);
    orphan.parent = Some("missing".to_owned());
    for broken in [
        vec![a.clone(), a.clone()],
        vec![a.clone(), twice],
        vec![empty],
        vec![cycle_a, cycle_b],
        vec![orphan],
        vec![NodeGroup::new("", "", [NodeId::new("linear_1")])],
    ] {
        assert!(check_groups(&broken).is_err(), "{broken:?}");
        let mut probe = sample_doc();
        let edit = Edit::SetGroups {
            before: Vec::new(),
            after: broken.clone(),
        };
        let refused = probe.apply(&edit).unwrap_err();
        assert_eq!(refused.code(), "EL-GRAPH-010", "{broken:?}");
        assert!(probe.groups().is_empty());
    }
    let mut probe = sample_doc();
    let ghost = Edit::SetGroups {
        before: Vec::new(),
        after: vec![NodeGroup::new("g", "G", [NodeId::new("ghost")])],
    };
    assert_eq!(probe.apply(&ghost).unwrap_err().code(), "EL-GRAPH-010");
}

#[test]
fn opening_a_document_drops_members_that_are_gone() {
    let graph = sample_graph();
    let mut layout = layout_for(&graph);
    let mut outer = NodeGroup::new("outer", "Outer", [NodeId::new("linear_1")]);
    outer.collapsed = true;
    let mut gone = NodeGroup::new("gone", "Gone", [NodeId::new("ghost_1")]);
    gone.parent = Some("outer".to_owned());
    layout.groups = vec![outer, gone];
    let (doc, report) = GraphDoc::new(graph, layout).unwrap();
    assert_eq!(report.dropped, vec![NodeId::new("ghost_1")]);
    assert_eq!(doc.groups().len(), 1);
    assert_eq!(doc.groups()[0].id, "outer");

    let mut broken = GraphLayout::empty();
    broken.groups = vec![NodeGroup::new("e", "E", [])];
    let refused = GraphDoc::new(sample_graph(), broken).unwrap_err();
    assert_eq!(refused.code(), "EL-GRAPH-010");
}
