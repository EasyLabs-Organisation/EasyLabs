//! Undo and redo: lossless, merged where one gesture is one step.

mod common;

use common::*;
use easylabs_api::Generator;
use easylabs_graph_model::testing::{random_edit, synthetic_graph};
use easylabs_graph_model::{EditLabel, Entry, GraphDoc, History, MergeKey};
use easylabs_ir::{NodeId, ParamValue};

fn move_entry(doc: &GraphDoc, node: &str, x: f32, drag: u64) -> Entry {
    Entry {
        edit: doc
            .plan_move(&[(NodeId::new(node), point(x, 0.0))])
            .unwrap(),
        label: EditLabel::MoveNodes { count: 1 },
        merge: Some(MergeKey::Drag(drag)),
    }
}

fn param_entry(doc: &GraphDoc, value: i64, focus: u64) -> Entry {
    Entry {
        edit: doc
            .plan_set_param(
                &NodeId::new("linear_1"),
                "dim",
                Some(ParamValue::Int(value)),
            )
            .unwrap(),
        label: EditLabel::SetParam {
            name: "dim".to_owned(),
        },
        merge: Some(MergeKey::Param {
            node: NodeId::new("linear_1"),
            name: "dim".to_owned(),
            focus,
        }),
    }
}

#[test]
fn undo_and_redo_walk_the_list_and_name_the_step() {
    let mut doc = sample_doc();
    let mut history = History::new(100);
    let start = snapshot(&doc);
    assert!(!history.can_undo() && !history.can_redo());

    let entry = param_entry(&doc, 64, 1);
    history.commit(&mut doc, entry).unwrap();
    let after_param = snapshot(&doc);
    let entry = move_entry(&doc, "linear_1", 99.0, 2);
    history.commit(&mut doc, entry).unwrap();
    let end = snapshot(&doc);

    assert_eq!(
        history.undo_label(),
        Some(&EditLabel::MoveNodes { count: 1 })
    );
    assert_eq!(
        history.undo(&mut doc).unwrap(),
        Some(EditLabel::MoveNodes { count: 1 })
    );
    assert_eq!(snapshot(&doc), after_param);
    history.undo(&mut doc).unwrap();
    assert_eq!(snapshot(&doc), start);
    assert_eq!(history.undo(&mut doc).unwrap(), None, "nothing left");
    assert_eq!(snapshot(&doc), start);

    history.redo(&mut doc).unwrap();
    history.redo(&mut doc).unwrap();
    assert_eq!(snapshot(&doc), end);
    assert_eq!(history.redo(&mut doc).unwrap(), None);
}

#[test]
fn a_new_edit_empties_the_redo_list() {
    let mut doc = sample_doc();
    let mut history = History::new(100);
    let entry = param_entry(&doc, 64, 1);
    history.commit(&mut doc, entry).unwrap();
    history.undo(&mut doc).unwrap();
    assert!(history.can_redo());
    let entry = move_entry(&doc, "linear_1", 5.0, 9);
    history.commit(&mut doc, entry).unwrap();
    assert!(!history.can_redo());
}

#[test]
fn one_drag_is_one_step() {
    let mut doc = sample_doc();
    let mut history = History::new(100);
    let start = snapshot(&doc);
    for step in 1..=100 {
        let entry = move_entry(&doc, "linear_1", step as f32, 7);
        history.commit(&mut doc, entry).unwrap();
    }
    assert_eq!(history.undo_len(), 1);
    assert_eq!(
        doc.position(&NodeId::new("linear_1")),
        Some(point(100.0, 0.0))
    );
    history.undo(&mut doc).unwrap();
    assert_eq!(snapshot(&doc), start);
    history.redo(&mut doc).unwrap();
    assert_eq!(
        doc.position(&NodeId::new("linear_1")),
        Some(point(100.0, 0.0))
    );
}

#[test]
fn one_field_focus_is_one_step_and_another_key_is_another_step() {
    let mut doc = sample_doc();
    let mut history = History::new(100);
    for value in [1, 12, 128] {
        let entry = param_entry(&doc, value, 3);
        history.commit(&mut doc, entry).unwrap();
    }
    assert_eq!(history.undo_len(), 1);
    let entry = param_entry(&doc, 7, 4);
    history.commit(&mut doc, entry).unwrap();
    let entry = move_entry(&doc, "linear_1", 1.0, 3);
    history.commit(&mut doc, entry).unwrap();
    assert_eq!(history.undo_len(), 3);
    history.undo(&mut doc).unwrap();
    history.undo(&mut doc).unwrap();
    assert_eq!(
        doc.graph().nodes[2].params["dim"],
        ParamValue::Int(128),
        "the first focus ended at 128"
    );
    history.undo(&mut doc).unwrap();
    assert_eq!(doc.graph().nodes[2].params["dim"], ParamValue::Int(8));
}

#[test]
fn sealing_and_undo_end_a_merge() {
    let mut doc = sample_doc();
    let mut history = History::new(100);
    let entry = move_entry(&doc, "linear_1", 1.0, 5);
    history.commit(&mut doc, entry).unwrap();
    history.seal();
    let entry = move_entry(&doc, "linear_1", 2.0, 5);
    history.commit(&mut doc, entry).unwrap();
    assert_eq!(history.undo_len(), 2);

    history.undo(&mut doc).unwrap();
    let entry = move_entry(&doc, "linear_1", 3.0, 5);
    history.commit(&mut doc, entry).unwrap();
    assert_eq!(
        history.undo_len(),
        2,
        "no merge into the step before an undo"
    );
}

#[test]
fn a_drag_back_to_its_start_leaves_no_step() {
    let mut doc = sample_doc();
    let mut history = History::new(100);
    let start = doc.position(&NodeId::new("linear_1")).unwrap();
    let entry = move_entry(&doc, "linear_1", 50.0, 1);
    history.commit(&mut doc, entry).unwrap();
    let entry = Entry {
        edit: doc.plan_move(&[(NodeId::new("linear_1"), start)]).unwrap(),
        label: EditLabel::MoveNodes { count: 1 },
        merge: Some(MergeKey::Drag(1)),
    };
    history.commit(&mut doc, entry).unwrap();
    assert_eq!(history.undo_len(), 0);
}

#[test]
fn the_limit_drops_the_oldest_step() {
    let mut doc = sample_doc();
    let mut history = History::new(2);
    for (value, focus) in [(1, 1), (2, 2), (3, 3)] {
        let entry = param_entry(&doc, value, focus);
        history.commit(&mut doc, entry).unwrap();
    }
    assert_eq!(history.undo_len(), 2);
    history.undo(&mut doc).unwrap();
    history.undo(&mut doc).unwrap();
    assert_eq!(doc.graph().nodes[2].params["dim"], ParamValue::Int(1));
    assert!(!history.can_undo());
}

fn random_walk(seed: u64, steps: usize) {
    let synthetic = synthetic_graph(40, 2, seed);
    let (mut doc, _) = GraphDoc::new(synthetic.graph, synthetic.layout).unwrap();
    let mut limits = limits();
    limits.max_nodes = 80;
    let mut history = History::new(steps);
    let mut generator = Generator::new(seed);
    let start = snapshot(&doc);
    let mut applied = 0;
    let mut attempts = 0;
    while applied < steps {
        attempts += 1;
        assert!(attempts < steps * 20, "random_edit found too few edits");
        let Some((edit, label)) = random_edit(&doc, &synthetic.catalog, &mut generator, &limits)
        else {
            continue;
        };
        let entry = Entry {
            edit,
            label,
            merge: None,
        };
        history.commit(&mut doc, entry).unwrap();
        applied += 1;
    }
    let end = snapshot(&doc);
    assert_ne!(start, end);
    while history.can_undo() {
        history.undo(&mut doc).unwrap();
    }
    assert_eq!(snapshot(&doc), start, "seed {seed}: undo to the start");
    while history.can_redo() {
        history.redo(&mut doc).unwrap();
    }
    assert_eq!(snapshot(&doc), end, "seed {seed}: redo to the end");
}

#[test]
fn five_hundred_random_edits_undo_to_the_start_and_redo_to_the_end() {
    for seed in [1, 2, 3, 2026] {
        random_walk(seed, 500);
    }
}
