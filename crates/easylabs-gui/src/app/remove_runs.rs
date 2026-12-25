//! Deleting runs. An area asks for it with the runs that are chosen there
//! ([`ShellRequest::RemoveRuns`](crate::ShellRequest::RemoveRuns)); all the rest is done here, so
//! that a run goes in one way only, wherever that was asked for:
//!
//! 1. What has to do with the runs is looked up in the background. If one of them cannot go,
//!    nothing is asked and nothing goes; the window says which one and why.
//! 2. The person is asked. Only "Delete" goes on.
//! 3. The core deletes one run after the other. That is not stopped once it began, and the
//!    window waits for its end before it closes.
//! 4. Every area and the window "Try it" forget the runs that are gone.

use super::App;
use super::free_space::FreeSpace;
use crate::NamedRun;
use crate::areas::size_text;
use crate::dialogs::{
    KeptRun, RemoveRunsAnswer, RemoveRunsState, bring_forward, remove_runs_ui, run_question_id,
};
use crate::saving::RunQuestion;
use easylabs_egui_kit::Sign;
use easylabs_workbench::{
    ActionId, Area, Core, CoreFailure, Dialog, Msg, ProjectInfo, RunId, RunUse, TaskContext,
    TaskHandle, TaskId, TaskPoll,
};
use std::sync::Arc;

/// The code of a run that is not there. Somebody else deleted it in the meantime then.
const NOT_THERE: &str = "EL-CORE-006";

/// A run that has to stay: its place among those asked for, and why.
type Refusal = (usize, CoreFailure);

/// What the look at the runs found before anybody is asked.
#[derive(Debug)]
enum Found {
    /// All of them can go, and this has to do with them.
    Use(RunUse),
    /// These cannot; never none.
    Refused(Vec<Refusal>),
}

/// What became of the runs.
#[derive(Debug, Default)]
struct Outcome {
    /// The places of those that are gone.
    gone: Vec<usize>,
    /// The bytes that are free again.
    bytes: u64,
    /// Whether something of them stays until another program lets go of it.
    rest: bool,
    /// Those that stayed.
    kept: Vec<Refusal>,
}

/// How far deleting runs is.
#[derive(Debug, Default)]
enum Step {
    /// Nobody asked for it.
    #[default]
    Idle,
    /// What has to do with the runs is looked up.
    Looking {
        runs: Vec<NamedRun>,
        task: TaskHandle<Found>,
    },
    /// The person is asked.
    Asking { runs: Vec<NamedRun>, used: RunUse },
    /// The runs go.
    Removing {
        runs: Vec<NamedRun>,
        used: RunUse,
        task: TaskHandle<Outcome>,
        /// How far it is, from 0 to 1, where there are several.
        done: Option<f32>,
    },
    /// The person reads why some of them stayed.
    Kept {
        kept: Vec<KeptRun>,
        /// What became of the others, if there are any.
        others: Option<(Sign, String)>,
        /// The runs another try is about.
        again: Vec<NamedRun>,
    },
}

/// Deleting runs, or older checkpoints of one, as the window holds it between frames.
#[derive(Debug, Default)]
pub(super) struct Removal {
    step: Step,
    /// Freeing the space of a finished run. Only one of the two is on its way at a time.
    pub(super) space: FreeSpace,
}

impl Removal {
    /// Whether the window shows something about it that waits for the person, or for its end.
    pub(super) fn is_on_screen(&self) -> bool {
        self.question().is_some()
    }

    /// What is on screen about it, if something is.
    pub(super) fn question(&self) -> Option<RunQuestion> {
        if self.space.is_on_screen() {
            return Some(RunQuestion::FreeSpace);
        }
        let of_runs = !matches!(self.step, Step::Idle | Step::Looking { .. });
        of_runs.then_some(RunQuestion::RemoveRuns)
    }

    /// Whether runs or checkpoints are being deleted right now.
    pub(super) fn is_removing(&self) -> bool {
        matches!(self.step, Step::Removing { .. }) || self.space.is_removing()
    }

    /// Cancels the look at the runs if `task` does it. Deleting is not cancelled.
    pub(super) fn cancel_task(&mut self, task: TaskId) -> bool {
        match &self.step {
            Step::Looking { task: looks, .. } if looks.id() == task => looks.cancel(),
            _ => self.space.cancel_task(task),
        }
    }

    /// Another project takes the place of the open one, or none: nothing about its runs is asked
    /// any more. What is being deleted goes on to its end.
    pub(super) fn forget(&mut self) {
        if let Step::Looking { task, .. } = &self.step {
            task.cancel();
        }
        self.step = Step::Idle;
        self.space.forget();
    }
}

/// Asks `core` what has to do with `runs`. If one of them cannot go, each is asked about by
/// itself: only that shows which ones it is about.
fn look(
    core: &dyn Core,
    project: &ProjectInfo,
    runs: &[RunId],
    task: &TaskContext,
) -> Result<Found, CoreFailure> {
    let failure = match core.run_use(project, runs, task) {
        Ok(used) => return Ok(Found::Use(used)),
        Err(failure) => failure,
    };
    if failure.is_cancelled() {
        return Err(failure);
    }
    if runs.len() == 1 {
        return Ok(Found::Refused(vec![(0, failure)]));
    }
    let mut refused = Vec::new();
    for (place, run) in runs.iter().enumerate() {
        match core.run_use(project, std::slice::from_ref(run), task) {
            Ok(_) => {}
            Err(failure) if failure.is_cancelled() => return Err(failure),
            Err(failure) => refused.push((place, failure)),
        }
    }
    if refused.is_empty() {
        // What was in the way is over by now, or it is about the runs together.
        return Err(failure);
    }
    Ok(Found::Refused(refused))
}

/// Lets `core` delete `runs`, one after the other. One that stays keeps none of the others.
fn remove(core: &dyn Core, project: &ProjectInfo, runs: &[RunId], task: &TaskContext) -> Outcome {
    let mut outcome = Outcome::default();
    for (place, run) in runs.iter().enumerate() {
        if runs.len() > 1 {
            task.report(place as u64, Some(runs.len() as u64), None);
        }
        match core.remove_run(project, run, task) {
            Ok(removal) => {
                outcome.gone.push(place);
                outcome.bytes = outcome.bytes.saturating_add(removal.bytes);
                outcome.rest |= !removal.left.is_empty();
            }
            // It is gone, as was asked for.
            Err(failure) if failure.code == NOT_THERE => outcome.gone.push(place),
            Err(failure) => outcome.kept.push((place, failure)),
        }
    }
    outcome
}

/// Those of `runs` that stayed, with the reason of each.
fn kept_of(runs: &[NamedRun], refused: Vec<Refusal>) -> Vec<KeptRun> {
    refused
        .into_iter()
        .filter_map(|(place, failure)| {
            let run = runs.get(place)?.clone();
            Some(KeptRun { run, failure })
        })
        .collect()
}

impl App {
    /// Somebody wants `runs` deleted: what has to do with them is looked up, and then they are
    /// asked. A look that still goes on for other runs is given up.
    pub(super) fn ask_to_remove(&mut self, runs: Vec<NamedRun>) {
        let Some(project) = self.state.project.as_ref().map(|open| open.info.clone()) else {
            return;
        };
        if runs.is_empty() || self.ui.removal.is_on_screen() {
            return;
        }
        self.ui.removal.forget();
        let core = Arc::clone(&self.services.core);
        let asked: Vec<RunId> = runs.iter().map(|named| named.run.clone()).collect();
        let label = Msg::new("remove_runs.task_look");
        let task = self.tasks.spawn(label, true, move |task| {
            look(core.as_ref(), &project, &asked, task)
        });
        self.ui.removal.step = Step::Looking { runs, task };
    }

    /// Looks at the work in the background; once per frame, before anything is drawn.
    pub(super) fn poll_removal(&mut self) {
        self.ui.removal.step = match std::mem::take(&mut self.ui.removal.step) {
            // One question at a time: the answer waits until the one on screen is over.
            Step::Looking { runs, task } if !self.question_open() => self.after_looking(runs, task),
            Step::Removing {
                runs, used, task, ..
            } => self.after_removing(runs, used, task),
            other => other,
        };
    }

    /// The next step once `task`, which looks at `runs`, ended.
    fn after_looking(&mut self, runs: Vec<NamedRun>, task: TaskHandle<Found>) -> Step {
        let refused = match task.poll() {
            TaskPoll::Running(_) => return Step::Looking { runs, task },
            TaskPoll::Done(Ok(Found::Use(used))) => {
                self.bring_removal_forward();
                return Step::Asking { runs, used };
            }
            TaskPoll::Done(Ok(Found::Refused(refused))) => refused,
            TaskPoll::Done(Err(failure)) if failure.is_cancelled() => return Step::Idle,
            TaskPoll::Done(Err(failure)) => (0..runs.len())
                .map(|place| (place, failure.clone()))
                .collect(),
            TaskPoll::Cancelled | TaskPoll::Collected => return Step::Idle,
        };
        // What was shown of the runs did not say this.
        self.tell_removed(&[]);
        let kept = kept_of(&runs, refused);
        let others = (kept.len() < runs.len())
            .then(|| (Sign::Hint, self.texts.text("remove_runs.others_stay")));
        self.bring_removal_forward();
        Step::Kept {
            kept,
            others,
            again: runs,
        }
    }

    /// Deletes `runs`, as the person answered; `used` is what the question said.
    fn remove_now(&self, runs: Vec<NamedRun>, used: RunUse) -> Step {
        let Some(project) = self.state.project.as_ref().map(|open| open.info.clone()) else {
            return Step::Idle;
        };
        let core = Arc::clone(&self.services.core);
        let asked: Vec<RunId> = runs.iter().map(|named| named.run.clone()).collect();
        let label = Msg::new("remove_runs.task_remove");
        let task = self.tasks.spawn(label, false, move |task| {
            Ok(remove(core.as_ref(), &project, &asked, task))
        });
        Step::Removing {
            runs,
            used,
            task,
            done: None,
        }
    }

    /// The next step once `task`, which deletes `runs`, ended.
    fn after_removing(
        &mut self,
        runs: Vec<NamedRun>,
        used: RunUse,
        task: TaskHandle<Outcome>,
    ) -> Step {
        let outcome = match task.poll() {
            TaskPoll::Running(progress) => {
                return Step::Removing {
                    runs,
                    used,
                    task,
                    done: progress.and_then(|progress| progress.fraction()),
                };
            }
            TaskPoll::Done(Ok(outcome)) => outcome,
            // It was not started, or broke off itself: the list, read again, says what is there.
            TaskPoll::Done(Err(failure)) => Outcome {
                kept: (0..runs.len())
                    .map(|place| (place, failure.clone()))
                    .collect(),
                ..Outcome::default()
            },
            TaskPoll::Cancelled | TaskPoll::Collected => Outcome::default(),
        };
        let gone: Vec<NamedRun> = outcome
            .gone
            .iter()
            .filter_map(|place| runs.get(*place).cloned())
            .collect();
        let ids: Vec<RunId> = gone.iter().map(|named| named.run.clone()).collect();
        self.tell_removed(&ids);
        self.show_removal_command(&runs, &gone);
        let said = (!gone.is_empty()).then(|| self.removed_line(&gone, &outcome));
        if let Some(said) = &said {
            self.announce(said.clone());
        }
        let kept = kept_of(&runs, outcome.kept);
        if kept.is_empty() {
            return Step::Idle;
        }
        // What was shown of them did not say this.
        self.tell_removed(&[]);
        self.bring_removal_forward();
        Step::Kept {
            again: kept.iter().map(|kept| kept.run.clone()).collect(),
            kept,
            others: said.map(|said| (Sign::Done, said)),
        }
    }

    /// The question or the reason comes up: its safe answer gets the keyboard, and nothing stands
    /// before it.
    pub(super) fn bring_removal_forward(&mut self) {
        self.state.close_dialog(&Dialog::Palette);
        bring_forward(&self.ctx, run_question_id());
    }

    /// Tells everybody who shows runs which ones are `gone`. With none, only that what they show
    /// may be old.
    pub(super) fn tell_removed(&mut self, gone: &[RunId]) {
        for area in Area::ALL {
            self.with_area(area, |view, ctx| view.runs_removed(gone, ctx));
        }
        self.try_out.runs_removed(gone);
        self.state.try_out_run.take_if(|run| gone.contains(run));
        self.count_runs_again();
    }

    /// Shows the command that does the same, if it was one run: the command line takes one at a
    /// time.
    fn show_removal_command(&mut self, asked: &[NamedRun], gone: &[NamedRun]) {
        let project = self.state.project.as_ref();
        self.ui.last_command = match (asked, gone, project) {
            ([_], [only], Some(open)) => {
                let folder = open.info.folder.display().to_string();
                let args = vec![
                    ("project".to_owned(), folder),
                    ("run".to_owned(), only.run.to_string()),
                ];
                Some((ActionId::RemoveRun, args))
            }
            _ => None,
        };
    }

    /// What the status bar says once the runs `gone` are deleted.
    fn removed_line(&self, gone: &[NamedRun], outcome: &Outcome) -> String {
        let texts = &self.texts;
        let mut said = vec![match gone {
            [only] => texts.format("remove_runs.gone", &[("run", &only.in_sentence)]),
            several => {
                let count = several.len().to_string();
                texts.format("remove_runs.gone_many", &[("count", &count)])
            }
        }];
        if outcome.bytes > 0 {
            let size = size_text(outcome.bytes, texts);
            said.push(texts.format("remove_runs.freed", &[("size", &size)]));
        }
        if outcome.rest {
            said.push(texts.text("remove_runs.rest"));
        }
        said.join(" ")
    }

    /// Draws the question, how it goes on, or why runs stayed, and does what the person answers.
    pub(super) fn removal_dialog(&mut self) {
        let state = match &self.ui.removal.step {
            Step::Idle | Step::Looking { .. } => return,
            Step::Asking { runs, used } => RemoveRunsState::Asking { runs, used },
            Step::Removing {
                runs, used, done, ..
            } => RemoveRunsState::Removing {
                runs,
                used,
                done: *done,
            },
            Step::Kept { kept, others, .. } => RemoveRunsState::Kept {
                kept,
                others: others.as_ref().map(|(sign, line)| (*sign, line.as_str())),
            },
        };
        let answer = remove_runs_ui(&self.ctx, &self.texts, state);
        if answer == RemoveRunsAnswer::Open {
            return;
        }
        match (answer, std::mem::take(&mut self.ui.removal.step)) {
            (RemoveRunsAnswer::Delete, Step::Asking { runs, used }) => {
                self.ui.removal.step = self.remove_now(runs, used);
            }
            (RemoveRunsAnswer::Again, Step::Kept { again, .. }) => self.ask_to_remove(again),
            // The answer that keeps them.
            _ => {}
        }
    }
}
