//! Undo and redo for forms, by keeping the state before and after each change.

/// One undoable change.
#[derive(Debug, Clone, PartialEq)]
struct Step<T> {
    /// Names the state after the change, for the saved marker.
    id: u64,
    before: T,
    after: T,
    merge: Option<u64>,
}

/// Undo and redo for a value that is small enough to copy, such as the content of a form.
///
/// Each change is kept as the value before and after it. Changes with the same merge key
/// that follow each other directly are one step (typing in one field is one step, not one
/// per letter). A new change drops what could be redone. When more than `limit` steps are
/// kept, the oldest goes.
///
/// [`SnapshotHistory::mark_saved`] remembers the state that was saved;
/// [`SnapshotHistory::is_modified`] says whether undo and redo have led away from it.
#[derive(Debug, Clone, PartialEq)]
pub struct SnapshotHistory<T> {
    done: Vec<Step<T>>,
    undone: Vec<Step<T>>,
    limit: usize,
    can_merge: bool,
    next_id: u64,
    /// Names the state below the oldest kept step.
    floor: u64,
    /// Names the state that was saved last.
    saved: u64,
}

impl<T: Clone + PartialEq> SnapshotHistory<T> {
    /// An empty history that keeps at most `limit` steps; `0` keeps none. The value as it
    /// is counts as saved.
    pub fn new(limit: usize) -> Self {
        Self {
            done: Vec::new(),
            undone: Vec::new(),
            limit,
            can_merge: false,
            next_id: 1,
            floor: 0,
            saved: 0,
        }
    }

    /// Records a change from `before` to `after`. A change that changes nothing is not
    /// recorded and keeps what can be redone. With a `merge` key equal to the one of the
    /// change just recorded, both are one step.
    pub fn commit(&mut self, before: T, after: T, merge: Option<u64>) {
        // Nothing changed: what can be redone stays.
        if before == after {
            return;
        }
        self.undone.clear();
        if self.can_merge
            && merge.is_some()
            && self.done.last().is_some_and(|last| last.merge == merge)
            && let Some(mut last) = self.done.pop()
        {
            last.after = after;
            if last.before != last.after {
                // The merged step leads to a new state.
                last.id = self.fresh_id();
                self.done.push(last);
            } else {
                self.can_merge = false;
            }
            return;
        }
        let id = self.fresh_id();
        self.done.push(Step {
            id,
            before,
            after,
            merge,
        });
        self.can_merge = true;
        if self.done.len() > self.limit {
            let excess = self.done.len() - self.limit;
            if let Some(last_dropped) = self.done.drain(..excess).last() {
                self.floor = last_dropped.id;
            }
        }
    }

    /// Takes back the last step and returns the value to restore.
    pub fn undo(&mut self) -> Option<T> {
        let step = self.done.pop()?;
        let value = step.before.clone();
        self.undone.push(step);
        self.can_merge = false;
        Some(value)
    }

    /// Repeats the step taken back last and returns the value to restore.
    pub fn redo(&mut self) -> Option<T> {
        let step = self.undone.pop()?;
        let value = step.after.clone();
        self.done.push(step);
        self.can_merge = false;
        Some(value)
    }

    /// Whether there is a step to take back.
    pub fn can_undo(&self) -> bool {
        !self.done.is_empty()
    }

    /// Whether there is a step to repeat.
    pub fn can_redo(&self) -> bool {
        !self.undone.is_empty()
    }

    /// The number of steps that can be taken back.
    pub fn len(&self) -> usize {
        self.done.len()
    }

    /// Whether no step can be taken back.
    pub fn is_empty(&self) -> bool {
        self.done.is_empty()
    }

    /// Remembers that the value as it stands now is saved. The next change stands on its
    /// own, so that it cannot merge into the saved step.
    pub fn mark_saved(&mut self) {
        self.saved = self.current();
        self.can_merge = false;
    }

    /// Whether the value differs from the state of the last [`mark_saved`]
    /// (or of [`new`] if nothing was saved since).
    ///
    /// [`mark_saved`]: SnapshotHistory::mark_saved
    /// [`new`]: SnapshotHistory::new
    pub fn is_modified(&self) -> bool {
        self.current() != self.saved
    }

    /// Forgets every step, for example after the value was replaced. Whether the value
    /// counts as saved is not known then: it counts as modified until the next
    /// [`SnapshotHistory::mark_saved`].
    pub fn clear(&mut self) {
        self.done.clear();
        self.undone.clear();
        self.can_merge = false;
        self.floor = self.fresh_id();
    }

    /// Names the state the value stands on now.
    fn current(&self) -> u64 {
        self.done.last().map_or(self.floor, |step| step.id)
    }

    fn fresh_id(&mut self) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        id
    }
}
