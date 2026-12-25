//! A save takes the point of the document when it starts and marks exactly that point as
//! saved when it has written it; "modified" is then said exactly when the document differs
//! from what the last save that worked wrote. Tried for every sequence of up to six events
//! (edit, merged edit, undo, redo, start a save, the oldest save ends with success or with
//! a failure), with a small and a large limit.

mod common;

use common::*;
use easylabs_graph_model::{EditLabel, Entry, GraphDoc, History, HistoryPoint, MergeKey};
use easylabs_ir::{NodeId, ParamValue};
use std::collections::VecDeque;

#[derive(Debug, Clone, Copy)]
enum Event {
    Edit,
    MergedEdit,
    Undo,
    Redo,
    SaveStart,
    SaveWorks,
    SaveFails,
}

const EVENTS: [Event; 7] = [
    Event::Edit,
    Event::MergedEdit,
    Event::Undo,
    Event::Redo,
    Event::SaveStart,
    Event::SaveWorks,
    Event::SaveFails,
];

const LENGTH: usize = 6;

fn dim(doc: &GraphDoc) -> Option<ParamValue> {
    doc.node(&NodeId::new("linear_1"))
        .unwrap()
        .params
        .get("dim")
        .cloned()
}

/// The document, its history, the saves under way (oldest first, each with the point and
/// the value it writes) and what is on disk.
struct World {
    doc: GraphDoc,
    history: History,
    saves: VecDeque<(HistoryPoint, Option<ParamValue>)>,
    disk: Option<ParamValue>,
    /// Every value set is new, so that two equal values are the same state.
    next_value: i64,
}

impl World {
    fn play(&mut self, event: Event) {
        match event {
            Event::Edit | Event::MergedEdit => {
                self.next_value += 1;
                let edit = self
                    .doc
                    .plan_set_param(
                        &NodeId::new("linear_1"),
                        "dim",
                        Some(ParamValue::Int(self.next_value)),
                    )
                    .unwrap();
                let merge = matches!(event, Event::MergedEdit).then_some(MergeKey::Drag(1));
                let entry = Entry {
                    edit,
                    label: EditLabel::SetParam {
                        name: "dim".to_owned(),
                    },
                    merge,
                };
                self.history.commit(&mut self.doc, entry).unwrap();
            }
            Event::Undo => {
                self.history.undo(&mut self.doc).unwrap();
            }
            Event::Redo => {
                self.history.redo(&mut self.doc).unwrap();
            }
            Event::SaveStart => {
                self.saves.push_back((self.history.point(), dim(&self.doc)));
            }
            Event::SaveWorks => {
                if let Some((point, value)) = self.saves.pop_front() {
                    self.disk = value;
                    self.history.mark_saved_at(point);
                }
            }
            Event::SaveFails => {
                self.saves.pop_front();
            }
        }
    }
}

fn fresh(limit: usize) -> World {
    let doc = sample_doc();
    let disk = dim(&doc);
    World {
        doc,
        history: History::new(limit),
        saves: VecDeque::new(),
        disk,
        next_value: 100,
    }
}

/// Plays `story` on a fresh document (the document cannot be copied), checks the rule and
/// goes on with every event.
fn walk(limit: usize, story: &mut Vec<Event>, checked: &mut usize) {
    let mut world = fresh(limit);
    for event in story.iter() {
        world.play(*event);
    }
    let differs = dim(&world.doc) != world.disk;
    assert_eq!(
        world.history.is_modified(),
        differs,
        "\"modified\" is wrong after {story:?}"
    );
    *checked += 1;
    if story.len() == LENGTH {
        return;
    }
    for event in EVENTS {
        story.push(event);
        walk(limit, story, checked);
        story.pop();
    }
}

#[test]
fn modified_is_said_exactly_when_the_document_differs_from_the_last_save_that_worked() {
    for limit in [2, 100] {
        let mut checked = 0;
        walk(limit, &mut Vec::new(), &mut checked);
        // 1 + 7 + 7² + … + 7⁶ states.
        assert_eq!(checked, 137_257);
    }
}
