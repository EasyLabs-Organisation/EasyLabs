//! Undo of a duplicate or a paste works whatever the order of the copied nodes in the
//! node list: a node that reads another one may stand before it.

mod common;

use common::space::*;
use common::*;
use easylabs_graph_model::{
    CanvasPoint, CanvasVec, EditLabel, Entry, GraphDoc, History, LayoutSpacing, copy_fragment,
    plan_duplicate, plan_paste,
};
use easylabs_ir::{Graph, NodeId};
use std::collections::BTreeSet;

fn id(name: &str) -> NodeId {
    NodeId::new(name)
}

/// `relu_1` (first in the list) reads `linear_1` (second), as happens when the nodes were
/// added first and wired afterwards.
fn reader_first() -> GraphDoc {
    doc_of(Graph {
        schema_version: 1,
        name: "reader-first".to_owned(),
        nodes: vec![
            node("relu_1", "std.relu", &[("x", port("linear_1", "out"))], &[]),
            node("linear_1", "std.linear", &[], &[]),
        ],
        outputs: vec![],
    })
}

fn both() -> BTreeSet<NodeId> {
    BTreeSet::from([id("relu_1"), id("linear_1")])
}

#[test]
fn undo_of_a_duplicate_of_a_reader_before_its_source_restores_the_document() {
    let mut doc = reader_first();
    let start = snapshot(&doc);
    let (edit, added) =
        plan_duplicate(&doc, &both(), CanvasVec::new(32.0, 32.0), &limits()).unwrap();
    assert_eq!(added.len(), 2);
    let mut history = History::new(100);
    history
        .commit(
            &mut doc,
            Entry {
                edit,
                label: EditLabel::Duplicate { count: 2 },
                merge: None,
            },
        )
        .unwrap();
    let copied = snapshot(&doc);
    assert_eq!(
        doc.node(&id("relu_2")).unwrap().inputs["x"],
        port("linear_2", "out")
    );

    history
        .undo(&mut doc)
        .expect("the copies can be taken back");
    assert_eq!(snapshot(&doc), start);
    history.redo(&mut doc).expect("and put back again");
    assert_eq!(snapshot(&doc), copied);
    history.undo(&mut doc).unwrap();
    assert_eq!(snapshot(&doc), start);
}

#[test]
fn undo_of_a_paste_of_a_reader_before_its_source_restores_the_document() {
    let mut doc = reader_first();
    let start = snapshot(&doc);
    let text = copy_fragment(&doc, &both()).unwrap();
    let (edit, added) = plan_paste(
        &doc,
        &text,
        CanvasPoint::new(600.0, 300.0),
        &catalog(),
        &metrics(),
        &LayoutSpacing::default(),
        &limits(),
    )
    .unwrap();
    assert_eq!(added.len(), 2);
    let mut history = History::new(100);
    history
        .commit(
            &mut doc,
            Entry {
                edit,
                label: EditLabel::Paste { count: 2 },
                merge: None,
            },
        )
        .unwrap();
    assert_eq!(doc.node(&added[0]).unwrap().inputs["x"].node, added[1]);

    history
        .undo(&mut doc)
        .expect("the pasted nodes can be taken back");
    assert_eq!(snapshot(&doc), start);
}

#[test]
fn undo_of_a_duplicate_of_a_cycle_restores_the_document() {
    let mut doc = doc_of(Graph {
        schema_version: 1,
        name: "cycle".to_owned(),
        nodes: vec![
            node("relu_1", "std.relu", &[("x", port("linear_1", "out"))], &[]),
            node(
                "linear_1",
                "std.linear",
                &[("x", port("relu_1", "out"))],
                &[],
            ),
        ],
        outputs: vec![],
    });
    let start = snapshot(&doc);
    let (edit, _) = plan_duplicate(&doc, &both(), CanvasVec::new(32.0, 32.0), &limits()).unwrap();
    let mut history = History::new(100);
    history
        .commit(
            &mut doc,
            Entry {
                edit,
                label: EditLabel::Duplicate { count: 2 },
                merge: None,
            },
        )
        .unwrap();
    history
        .undo(&mut doc)
        .expect("a cycle of copies can be taken back");
    assert_eq!(snapshot(&doc), start);
}
