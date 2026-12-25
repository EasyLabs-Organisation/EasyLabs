//! An edit that changes nothing leaves the document and the history as they are, the steps
//! that can be redone included.

mod common;

use common::*;
use easylabs_graph_model::{EditLabel, Entry, History};
use easylabs_ir::{NodeId, ParamValue};

fn set_dim(doc: &easylabs_graph_model::GraphDoc, value: i64) -> Entry {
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
        merge: None,
    }
}

#[test]
fn an_edit_that_changes_nothing_keeps_what_can_be_redone() {
    let mut doc = sample_doc();
    let mut history = History::new(100);
    let entry = set_dim(&doc, 64);
    history.commit(&mut doc, entry).unwrap();
    history.undo(&mut doc).unwrap();
    assert!(history.can_redo());
    let revision = doc.revision();
    let undo_len = history.undo_len();

    // The parameter keeps its value of 8: nothing changes.
    let same = set_dim(&doc, 8);
    assert!(same.edit.is_noop());
    history.commit(&mut doc, same).unwrap();
    let rename = Entry {
        edit: doc
            .plan_rename(
                &NodeId::new("linear_1"),
                &NodeId::new("linear_1"),
                &limits(),
            )
            .unwrap(),
        label: EditLabel::RenameNode,
        merge: None,
    };
    history.commit(&mut doc, rename).unwrap();

    assert!(history.can_redo(), "the redo step is still there");
    assert_eq!(history.undo_len(), undo_len, "no empty step was added");
    assert_eq!(doc.revision(), revision, "the document did not change");
    history.redo(&mut doc).unwrap();
    assert_eq!(
        doc.node(&NodeId::new("linear_1")).unwrap().params["dim"],
        ParamValue::Int(64)
    );
}
