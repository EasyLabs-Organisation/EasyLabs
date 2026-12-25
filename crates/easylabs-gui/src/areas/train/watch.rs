//! What other programs do to the runs of the project, such as the command line.
//!
//! The area reads the list of the runs when a project opens and after each run of its own. What
//! another program did since then it looks for when the person comes to the area or back to the
//! window: it asks for the marks of the runs, which is cheap, and reads only the runs again whose
//! mark differs. That of a run another program computes differs every time, and all that is new
//! about it are some steps. What depends on all runs, such as what a run can start from, is looked
//! up again only if there is more to it: a run came, went or ended, or one that rests changed.
//!
//! While the person stays, nothing is asked for. A look under way goes on when they come once
//! more, and the next one follows it: whoever goes and comes back faster than the runs are read
//! would never see them otherwise. No row in the status bar tells of a look: it would move the
//! start button just when the person goes for it.

use super::source::{RunEntry, RunPhase};
use super::state::{TrainState, Underway, project_of};
use crate::AreaContext;
use easylabs_workbench::{Area, Msg, RunId, TaskPoll};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, PoisonError};

/// A mark of every run, by its name.
type RunMarks = BTreeMap<RunId, String>;

/// Where the reading of a list leaves the marks the runs had right before it.
#[derive(Clone, Default)]
pub(super) struct MarksOfList(Arc<Mutex<Option<RunMarks>>>);

impl MarksOfList {
    pub(super) fn keep(&self, marks: Option<RunMarks>) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = marks;
    }

    fn get(&self) -> Option<RunMarks> {
        let marks = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        marks.clone()
    }
}

/// What another program did to the runs.
pub(super) struct Found {
    /// The runs that came, went or changed.
    pub(super) changed: BTreeSet<RunId>,
    /// Those of them that are there, as they are now.
    pub(super) read: Vec<RunEntry>,
    marks: RunMarks,
}

/// What came of putting the runs a look found into the list.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Taken {
    /// The runs of the list that are not there any more.
    pub(super) gone: Vec<RunId>,
    /// Whether there is more to it than some steps of runs that compute all the while.
    pub(super) is_news: bool,
}

/// Puts the runs `read` into `listed`, which is in the order of their names, as the core lists
/// the runs. The runs of `changed` that are not among them go; every other line stays as it is.
pub(super) fn put_into(
    listed: &mut Vec<RunEntry>,
    changed: &BTreeSet<RunId>,
    read: Vec<RunEntry>,
) -> Taken {
    let mut read: BTreeMap<RunId, RunEntry> = read
        .into_iter()
        .map(|entry| (entry.run.clone(), entry))
        .collect();
    let mut gone = Vec::new();
    let mut is_news = false;
    listed.retain_mut(|entry| {
        if !changed.contains(&entry.run) {
            return true;
        }
        let Some(now) = read.remove(&entry.run) else {
            gone.push(entry.run.clone());
            return false;
        };
        // Whatever changed about a run that rests is news, such as checkpoints that are gone.
        is_news |= [entry.phase, now.phase] != [RunPhase::Running; 2];
        *entry = now;
        true
    });
    is_news |= !gone.is_empty() || !read.is_empty();
    for entry in read.into_values() {
        let place = listed.partition_point(|before| before.run < entry.run);
        listed.insert(place, entry);
    }
    Taken { gone, is_news }
}

/// See the head of this file.
#[derive(Default)]
pub(super) struct RunsWatch {
    /// The marks that belong to the list on screen; none from a source that has no marks. That of
    /// the run this window computes may be newer than its line, which is read again when its job
    /// ends.
    listed: MarksOfList,
    /// Whether the area was on screen at the last frame, in a window with the focus.
    was_here: bool,
    /// Whether the person came since the last look.
    due: bool,
    look: Option<Underway<Option<Found>>>,
}

impl RunsWatch {
    /// The list is read again now, so a look under way is not waited for. The reading leaves the
    /// marks where this says.
    pub(super) fn list_is_read(&mut self) -> MarksOfList {
        self.look = None;
        self.listed = MarksOfList::default();
        self.listed.clone()
    }

    /// Forgets everything of the project before.
    pub(super) fn forget(&mut self) {
        *self = Self {
            was_here: self.was_here,
            ..Self::default()
        };
    }

    /// What the look under way found, once it ended. The list on screen has its marks from then
    /// on. A look that failed found nothing: the next one comes with the person.
    fn found(&mut self) -> Option<Found> {
        let found = match self.look.as_ref()?.poll() {
            TaskPoll::Running(_) => return None,
            TaskPoll::Done(found) => found.ok().flatten(),
            TaskPoll::Cancelled | TaskPoll::Collected => None,
        };
        self.look = None;
        if let Some(found) = &found {
            self.listed.keep(Some(found.marks.clone()));
        }
        found
    }
}

/// The runs that came, went or changed from the marks `before` to `now`. Those of `own` change all
/// the time while this window computes it, and the window follows it without them.
fn changed_runs(before: &RunMarks, now: &RunMarks, own: Option<&RunId>) -> BTreeSet<RunId> {
    let every = before.keys().chain(now.keys());
    every
        .filter(|run| Some(*run) != own && before.get(*run) != now.get(*run))
        .cloned()
        .collect()
}

impl TrainState {
    /// Looks for what other programs did to the runs when the person comes, and takes over what
    /// was found. Called once per frame, whichever area is on screen; `focused` says whether the
    /// window has the focus.
    pub(super) fn watch_runs(&mut self, focused: bool, ctx: &mut AreaContext<'_>) {
        let here = focused && ctx.state.area == Area::Train;
        self.watch.due |= here && !self.watch.was_here;
        self.watch.was_here = here;
        if let Some(found) = self.watch.found() {
            self.take_runs(found, ctx);
        }
        // A list that is being read is looked at once it is there, and so are the runs a look
        // under way still reads.
        if self.watch.due && self.watch.look.is_none() && self.runs.ready().is_some() {
            self.watch.due = false;
            self.look_at_runs(ctx);
        }
    }

    fn look_at_runs(&mut self, ctx: &mut AreaContext<'_>) {
        let (Some(project), Some(before)) = (project_of(ctx), self.watch.listed.get()) else {
            return;
        };
        let source = self.source(ctx);
        let own = self.job.as_ref().map(|job| job.run.clone());
        let task = ctx
            .tasks
            .spawn(Msg::new("train.task.other_runs"), true, move |task| {
                let marks = source.run_marks(&project)?;
                let changed = changed_runs(&before, &marks, own.as_ref());
                if changed.is_empty() {
                    return Ok(None);
                }
                let read = source.runs_among(&project, &changed, task)?;
                Ok(Some(Found {
                    changed,
                    read,
                    marks,
                }))
            });
        self.watch.look = Some(Underway(task));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn marks(runs: &[(&str, &str)]) -> RunMarks {
        let marks = runs.iter();
        marks
            .map(|(run, mark)| (RunId::new(*run), (*mark).to_owned()))
            .collect()
    }

    #[test]
    fn a_run_that_came_went_or_changed_differs_unless_it_is_the_own_one() {
        let before = marks(&[("gone", "1"), ("own", "1"), ("same", "1"), ("went-on", "1")]);
        let now = marks(&[("new", "1"), ("own", "2"), ("same", "1"), ("went-on", "2")]);
        let names = |own: Option<&str>| -> Vec<String> {
            let own = own.map(RunId::new);
            let changed = changed_runs(&before, &now, own.as_ref());
            changed.iter().map(RunId::to_string).collect()
        };
        assert_eq!(names(Some("own")), ["gone", "new", "went-on"]);
        assert_eq!(names(None), ["gone", "new", "own", "went-on"]);
        assert!(changed_runs(&before, &before, None).is_empty());
    }

    fn entry(run: &str, phase: RunPhase, step: u64) -> RunEntry {
        RunEntry {
            run: RunId::new(run),
            phase,
            last_step: Some(step),
            last_loss: None,
            has_checkpoint: false,
            problem: None,
            resumable: false,
            place: None,
        }
    }

    #[test]
    fn a_look_changes_only_the_lines_of_the_runs_it_read() {
        let mut listed = vec![
            entry("a", RunPhase::Finished, 1),
            entry("c", RunPhase::Finished, 3),
            entry("d", RunPhase::Running, 4),
        ];
        // The folder "e" holds no run yet.
        let changed = BTreeSet::from(["b", "c", "d", "e"].map(RunId::new));
        let read = vec![
            entry("b", RunPhase::Finished, 2),
            entry("d", RunPhase::Finished, 40),
        ];
        let taken = put_into(&mut listed, &changed, read);
        let expected = [
            entry("a", RunPhase::Finished, 1),
            entry("b", RunPhase::Finished, 2),
            entry("d", RunPhase::Finished, 40),
        ];
        assert_eq!(listed, expected);
        let expected = Taken {
            gone: vec![RunId::new("c")],
            is_news: true,
        };
        assert_eq!(taken, expected);
    }

    #[test]
    fn only_a_run_that_computes_all_the_while_is_no_news() {
        let (running, rests) = (Some(RunPhase::Running), Some(RunPhase::Interrupted));
        for (before, now, is_news) in [
            (running, running, false),
            (running, rests, true),
            (rests, running, true),
            // It went on and stopped again, or its older checkpoints were deleted.
            (rests, rests, true),
            (None, running, true),
            (running, None, true),
            // A folder that holds no run yet.
            (None, None, false),
        ] {
            let line = |phase: Option<RunPhase>, step| -> Vec<RunEntry> {
                let line = phase.map(|phase| entry("a", phase, step));
                line.into_iter().collect()
            };
            let mut listed = line(before, 1);
            let changed = BTreeSet::from([RunId::new("a")]);
            let taken = put_into(&mut listed, &changed, line(now, 2));
            assert_eq!(taken.is_news, is_news, "{before:?} {now:?}");
            assert_eq!(listed, line(now, 2), "{before:?} {now:?}");
        }
    }
}
