//! The history knows whether undo and redo have led back to the saved document.

mod common;

use common::*;
use easylabs_graph_model::{EditLabel, Entry, GraphDoc, History, MergeKey};
use easylabs_ir::{NodeId, ParamValue};

fn set_dim(doc: &GraphDoc, value: i64, merge: Option<MergeKey>) -> Entry {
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
        merge,
    }
}

#[test]
fn undo_back_to_the_saved_state_is_not_a_change() {
    let mut doc = sample_doc();
    let mut history = History::new(100);
    assert!(!history.is_modified());

    let entry = set_dim(&doc, 16, None);
    history.commit(&mut doc, entry).unwrap();
    assert!(history.is_modified());
    history.mark_saved();
    assert!(!history.is_modified());

    let entry = set_dim(&doc, 32, None);
    history.commit(&mut doc, entry).unwrap();
    assert!(history.is_modified());
    history.undo(&mut doc).unwrap();
    assert!(!history.is_modified(), "back at the saved document");
    history.undo(&mut doc).unwrap();
    assert!(history.is_modified(), "before the saved document");
    history.redo(&mut doc).unwrap();
    assert!(!history.is_modified());
}

#[test]
fn a_merged_step_after_the_save_is_a_change() {
    let mut doc = sample_doc();
    let mut history = History::new(100);
    let entry = set_dim(&doc, 16, Some(MergeKey::Drag(7)));
    history.commit(&mut doc, entry).unwrap();
    history.mark_saved();
    let entry = set_dim(&doc, 17, Some(MergeKey::Drag(7)));
    history.commit(&mut doc, entry).unwrap();
    assert!(history.is_modified());
    history.undo(&mut doc).unwrap();
    assert!(!history.is_modified(), "the saved step was not merged into");
}

#[test]
fn a_dropped_old_step_keeps_the_saved_state_known() {
    let mut doc = sample_doc();
    let mut history = History::new(1);
    let entry = set_dim(&doc, 16, None);
    history.commit(&mut doc, entry).unwrap();
    history.mark_saved();
    let entry = set_dim(&doc, 32, None);
    history.commit(&mut doc, entry).unwrap();
    assert!(history.is_modified());
    history.undo(&mut doc).unwrap();
    assert!(!history.is_modified());
}
