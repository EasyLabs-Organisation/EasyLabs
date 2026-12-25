//! "Not modified" is only ever said of the document that was saved, whatever way the
//! history went: new steps, merged steps (also one that merges back to where it began and
//! is dropped), undo, redo, sealing, a smaller or larger limit, saving again. And the number
//! of steps kept never exceeds the limit, also after a redo.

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

fn dim(doc: &GraphDoc) -> Option<ParamValue> {
    doc.node(&NodeId::new("linear_1"))
        .unwrap()
        .params
        .get("dim")
        .cloned()
}

#[test]
fn a_merge_that_comes_back_to_the_saved_value_does_not_open_the_saved_step() {
    let mut doc = sample_doc();
    let mut history = History::new(100);
    let key = Some(MergeKey::Drag(7));
    let entry = set_dim(&doc, 16, key.clone());
    history.commit(&mut doc, entry).unwrap();
    history.mark_saved();
    for value in [32, 16, 48] {
        let entry = set_dim(&doc, value, key.clone());
        history.commit(&mut doc, entry).unwrap();
    }
    assert_eq!(dim(&doc), Some(ParamValue::Int(48)));
    assert!(history.is_modified(), "48 is not what was saved");
    history.undo(&mut doc).unwrap();
    assert_eq!(
        dim(&doc),
        Some(ParamValue::Int(16)),
        "undo goes back to the save"
    );
    assert!(!history.is_modified());
}

#[test]
fn a_smaller_limit_holds_after_redo() {
    let mut doc = sample_doc();
    let mut history = History::new(10);
    for value in [16, 32] {
        let entry = set_dim(&doc, value, None);
        history.commit(&mut doc, entry).unwrap();
    }
    history.mark_saved();
    history.undo(&mut doc).unwrap();
    history.set_limit(0);
    history.redo(&mut doc).unwrap();
    assert_eq!(history.undo_len(), 0, "the limit holds after redo");
    assert_eq!(dim(&doc), Some(ParamValue::Int(32)));
    assert!(!history.is_modified(), "redo led back to the save");
}

/// A small generator of numbers, the same in every run.
struct Numbers(u64);

impl Numbers {
    fn next(&mut self, below: u64) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) % below
    }
}

#[test]
fn not_modified_is_only_said_of_the_saved_document() {
    for seed in [1_u64, 7, 42, 2026, 20_261_220] {
        let mut numbers = Numbers(seed);
        let mut doc = sample_doc();
        let mut history = History::new(4);
        // The document counts as saved at the start.
        let mut saved = Some(dim(&doc));
        for round in 0..4_000 {
            let what = numbers.next(9);
            match what {
                0..=3 => {
                    let value = [8, 16, 32, 48][numbers.next(4) as usize];
                    let merge = match numbers.next(3) {
                        0 => None,
                        1 => Some(MergeKey::Drag(1)),
                        _ => Some(MergeKey::Drag(2)),
                    };
                    let entry = set_dim(&doc, value, merge);
                    history.commit(&mut doc, entry).unwrap();
                }
                4 => {
                    history.undo(&mut doc).unwrap();
                }
                5 => {
                    history.redo(&mut doc).unwrap();
                }
                6 => {
                    history.mark_saved();
                    saved = Some(dim(&doc));
                    assert!(!history.is_modified());
                }
                7 => history.set_limit(numbers.next(6) as usize),
                _ => history.seal(),
            }
            if !history.is_modified() {
                assert_eq!(
                    Some(dim(&doc)),
                    saved,
                    "seed {seed}, round {round}: 'not modified' said of another document"
                );
            }
            assert!(
                history.undo_len() <= history.limit(),
                "seed {seed}, round {round}: {} steps kept, limit {}",
                history.undo_len(),
                history.limit()
            );
        }
    }
}
