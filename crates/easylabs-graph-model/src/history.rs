//! Undo and redo of edits.

use crate::{Edit, EditError, EditLabel, GraphDoc};
use easylabs_ir::NodeId;
use std::collections::VecDeque;

/// When two steps in a row are one step for the person: the same drag, or the same field
/// during one focus.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum MergeKey {
    /// One drag gesture, by its number.
    Drag(u64),
    /// Typing into one parameter field during one focus.
    Param {
        /// The node.
        node: NodeId,
        /// The parameter.
        name: String,
        /// The number of the focus; a new focus of the same field is a new step.
        focus: u64,
    },
}

/// One step of the history.
#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    /// The edit as it was applied.
    pub edit: Edit,
    /// What kind of step it is, for "Undo: …".
    pub label: EditLabel,
    /// Steps with the same key in a row become one.
    pub merge: Option<MergeKey>,
}

/// An edit as the editor hands it over: the same as a history [`Entry`].
pub type RecordedEdit = Entry;

/// A step of the history with the number that tells it apart from every other step.
#[derive(Debug, Clone)]
struct Step {
    id: u64,
    entry: Entry,
}

/// A state of a document in its [`History`], from [`History::point`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct HistoryPoint(u64);

/// The list of steps that can be undone and redone.
///
/// A new step empties the redo list. Two steps in a row with the same [`MergeKey`] become
/// one, unless the history was sealed in between ([`History::seal`], and every undo or
/// redo seals); the merged step is a new step for [`History::is_modified`]. A merged step
/// that changes nothing any more (a drag back to its start) is dropped and seals. An edit that changes nothing ([`Edit::is_noop`]) is not recorded and keeps the
/// redo list. The list keeps at most `limit` steps and drops the oldest.
///
/// [`History::mark_saved`] remembers the state that was saved; [`History::is_modified`]
/// says whether undo and redo have led away from it.
#[derive(Debug, Clone)]
pub struct History {
    done: VecDeque<Step>,
    undone: Vec<Step>,
    limit: usize,
    sealed: bool,
    next_id: u64,
    /// The step the document stands on when nothing can be undone: 0 at the start, else
    /// the last step dropped because of the limit, or a fresh number after `clear`.
    floor: u64,
    /// The step the document stood on when it was saved last.
    saved: u64,
}

impl History {
    /// An empty history that keeps at most `limit` steps (from `EditorConfig::history_limit`).
    /// The document as it is counts as saved.
    pub fn new(limit: usize) -> Self {
        Self {
            done: VecDeque::new(),
            undone: Vec::new(),
            limit,
            sealed: false,
            next_id: 1,
            floor: 0,
            saved: 0,
        }
    }

    /// Applies the edit of `entry` to `doc` and records it. A refused edit is not recorded
    /// and changes nothing; an edit that changes nothing is neither applied nor recorded.
    pub fn commit(&mut self, doc: &mut GraphDoc, entry: Entry) -> Result<(), EditError> {
        if entry.edit.is_noop() {
            return Ok(());
        }
        doc.apply(&entry.edit)?;
        self.record(entry);
        Ok(())
    }

    /// Records an edit that the caller has already applied. An edit that changes nothing
    /// is not recorded.
    pub fn record(&mut self, entry: Entry) {
        if entry.edit.is_noop() {
            return;
        }
        self.undone.clear();
        let merge_with_last = !self.sealed
            && entry.merge.is_some()
            && self
                .done
                .back()
                .is_some_and(|last| last.entry.merge == entry.merge);
        self.sealed = false;
        if merge_with_last && let Some(mut last) = self.done.pop_back() {
            last.entry.edit = merged(last.entry.edit, entry.edit);
            last.entry.label = entry.label;
            if last.entry.edit.is_noop() {
                // Back where the step began: it goes, and the merge ends with it, so that
                // nothing merges into the step below (which may be the saved one).
                self.sealed = true;
            } else {
                // The merged step leads to another state than before: a new number.
                last.id = self.fresh_id();
                self.done.push_back(last);
            }
            return;
        }
        let id = self.fresh_id();
        self.done.push_back(Step { id, entry });
        self.keep_to_limit();
    }

    /// Ends the current merge: the next step stands on its own even with the same key.
    pub fn seal(&mut self) {
        self.sealed = true;
    }

    /// Remembers that the document as it stands now is saved, and seals: a step merged
    /// after the save would otherwise change what was saved.
    pub fn mark_saved(&mut self) {
        self.saved = self.current();
        self.sealed = true;
    }

    /// The state the document stands on now. Two equal points are the same document;
    /// a new step, an undo or a redo leads to another point, and no point is ever handed
    /// out twice by one history. A save takes the point when it starts and gives it to
    /// [`mark_saved_at`](Self::mark_saved_at) when it has written that state.
    pub fn point(&self) -> HistoryPoint {
        HistoryPoint(self.current())
    }

    /// Remembers that the state `point` is what is saved now, wherever the document
    /// stands: a save that wrote it ended. If the document has moved on, it counts as
    /// modified until undo or redo leads back to `point`.
    pub fn mark_saved_at(&mut self, point: HistoryPoint) {
        self.saved = point.0;
    }

    /// Whether the document differs from the state of the last [`mark_saved`]
    /// (or of the start): after a new step, an undo past the save or a redo up to it.
    ///
    /// [`mark_saved`]: History::mark_saved
    pub fn is_modified(&self) -> bool {
        self.current() != self.saved
    }

    /// Undoes the last step and returns its label, or `None` if there is nothing to undo.
    /// If the document refuses the undo, the step stays where it was.
    pub fn undo(&mut self, doc: &mut GraphDoc) -> Result<Option<EditLabel>, EditError> {
        let Some(step) = self.done.pop_back() else {
            return Ok(None);
        };
        self.sealed = true;
        if let Err(error) = doc.apply(&step.entry.edit.inverse()) {
            self.done.push_back(step);
            return Err(error);
        }
        let label = step.entry.label.clone();
        self.undone.push(step);
        Ok(Some(label))
    }

    /// Redoes the last undone step and returns its label, or `None` if there is nothing to
    /// redo. If the document refuses the redo, the step stays where it was.
    pub fn redo(&mut self, doc: &mut GraphDoc) -> Result<Option<EditLabel>, EditError> {
        let Some(step) = self.undone.pop() else {
            return Ok(None);
        };
        self.sealed = true;
        if let Err(error) = doc.apply(&step.entry.edit) {
            self.undone.push(step);
            return Err(error);
        }
        let label = step.entry.label.clone();
        self.done.push_back(step);
        // A limit made smaller after the undo holds for the redone step too.
        self.keep_to_limit();
        Ok(Some(label))
    }

    /// Whether there is a step to undo.
    pub fn can_undo(&self) -> bool {
        !self.done.is_empty()
    }

    /// Whether there is a step to redo.
    pub fn can_redo(&self) -> bool {
        !self.undone.is_empty()
    }

    /// The label of the step [`History::undo`] would undo.
    pub fn undo_label(&self) -> Option<&EditLabel> {
        self.done.back().map(|step| &step.entry.label)
    }

    /// The label of the step [`History::redo`] would redo.
    pub fn redo_label(&self) -> Option<&EditLabel> {
        self.undone.last().map(|step| &step.entry.label)
    }

    /// The number of steps that can be undone.
    pub fn undo_len(&self) -> usize {
        self.done.len()
    }

    /// The number of steps that can be redone.
    pub fn redo_len(&self) -> usize {
        self.undone.len()
    }

    /// The largest number of steps kept.
    pub fn limit(&self) -> usize {
        self.limit
    }

    /// Changes the largest number of steps kept; drops the oldest steps beyond it.
    pub fn set_limit(&mut self, limit: usize) {
        self.limit = limit;
        self.keep_to_limit();
    }

    /// Forgets every step, for example after the document was replaced. Whether the
    /// document counts as saved is not known then: it counts as modified until the next
    /// [`History::mark_saved`].
    pub fn clear(&mut self) {
        self.done.clear();
        self.undone.clear();
        self.sealed = false;
        self.floor = self.fresh_id();
    }

    /// The step the document stands on now.
    fn current(&self) -> u64 {
        self.done.back().map_or(self.floor, |step| step.id)
    }

    fn fresh_id(&mut self) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        id
    }

    fn keep_to_limit(&mut self) {
        while self.done.len() > self.limit {
            if let Some(dropped) = self.done.pop_front() {
                self.floor = dropped.id;
            }
        }
    }
}

/// One edit that has the effect of `first` followed by `second`.
///
/// Moves and parameter changes fold into one edit, so that a drag over a hundred frames is
/// one small edit; everything else becomes a group.
fn merged(first: Edit, second: Edit) -> Edit {
    match (first, second) {
        (Edit::MoveNodes { mut moves }, Edit::MoveNodes { moves: later }) => {
            for (node, from, to) in later {
                match moves.iter_mut().find(|(moved, _, _)| *moved == node) {
                    Some(earlier) => earlier.2 = to,
                    None => moves.push((node, from, to)),
                }
            }
            Edit::MoveNodes { moves }
        }
        (
            Edit::SetParam {
                node,
                name,
                before,
                after: _,
            },
            Edit::SetParam {
                node: later_node,
                name: later_name,
                after,
                ..
            },
        ) if node == later_node && name == later_name => Edit::SetParam {
            node,
            name,
            before,
            after,
        },
        (Edit::Group(mut edits), second) => {
            edits.push(second);
            Edit::Group(edits)
        }
        (first, second) => Edit::Group(vec![first, second]),
    }
}
