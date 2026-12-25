//! Freeing the space of a finished run: its older checkpoints go, and the last one stays. An area
//! asks for it ([`ShellRequest::FreeSpace`](crate::ShellRequest::FreeSpace)). What the run can
//! spare is looked up in the background, then the person is asked, and only "Delete" goes on.
//!
//! It is a part of deleting runs ([`Removal`](super::remove_runs::Removal)): one question about
//! that at a time, and the window waits for the end of what goes before it closes.

use super::App;
use crate::NamedRun;
use crate::areas::size_text;
use crate::dialogs::{FreeSpaceState, KeptRun, RemoveRunsAnswer, free_space_ui};
use easylabs_workbench::{
    CoreFailure, Msg, RunRemoval, SpareCheckpoints, TaskHandle, TaskId, TaskPoll,
};
use std::sync::Arc;

/// The run whose space somebody wants back.
#[derive(Debug)]
pub(super) struct Wanted {
    pub(super) run: NamedRun,
    /// The step of the run that the recipe on screen begins with, if it begins with one. It may
    /// not be saved yet, so no file says that.
    pub(super) needed: Option<u64>,
}

/// How far freeing the space of a run is.
#[derive(Debug, Default)]
pub(super) enum FreeSpace {
    /// Nobody asked for it.
    #[default]
    Idle,
    /// What the run can spare is looked up.
    Looking {
        wanted: Wanted,
        task: TaskHandle<SpareCheckpoints>,
    },
    /// The person is asked.
    Asking {
        wanted: Wanted,
        spare: SpareCheckpoints,
    },
    /// The checkpoints go.
    Removing {
        wanted: Wanted,
        spare: SpareCheckpoints,
        task: TaskHandle<RunRemoval>,
    },
    /// The person reads why they stayed.
    Kept { kept: KeptRun, needed: Option<u64> },
}

impl FreeSpace {
    /// Whether the window shows something about it that waits for the person, or for its end.
    pub(super) fn is_on_screen(&self) -> bool {
        !matches!(self, Self::Idle | Self::Looking { .. })
    }

    /// Whether checkpoints are being deleted right now.
    pub(super) fn is_removing(&self) -> bool {
        matches!(self, Self::Removing { .. })
    }

    /// Cancels the look at the run if `task` does it. Deleting is not cancelled.
    pub(super) fn cancel_task(&self, task: TaskId) -> bool {
        match self {
            Self::Looking { task: looks, .. } if looks.id() == task => looks.cancel(),
            _ => false,
        }
    }

    /// Nothing about the run is asked any more. What is being deleted goes on to its end.
    pub(super) fn forget(&mut self) {
        if let Self::Looking { task, .. } = self {
            task.cancel();
        }
        *self = Self::Idle;
    }
}

impl App {
    /// Somebody wants the space of a run back: what it can spare is looked up, and then they are
    /// asked. A look that still goes on for other runs is given up.
    pub(super) fn ask_to_free(&mut self, wanted: Wanted) {
        let Some(project) = self.state.project.as_ref().map(|open| open.info.clone()) else {
            return;
        };
        if self.ui.removal.is_on_screen() {
            return;
        }
        self.ui.removal.forget();
        let core = Arc::clone(&self.services.core);
        let (asked, needed) = (wanted.run.run.clone(), wanted.needed);
        let label = Msg::new("free_space.task_look");
        let task = self.tasks.spawn(label, true, move |task| {
            core.spare_checkpoints(&project, &asked, needed, task)
        });
        self.ui.removal.space = FreeSpace::Looking { wanted, task };
    }

    /// Looks at the work in the background; once per frame, before anything is drawn.
    pub(super) fn poll_free_space(&mut self) {
        self.ui.removal.space = match std::mem::take(&mut self.ui.removal.space) {
            // One question at a time: the answer waits until the one on screen is over.
            FreeSpace::Looking { wanted, task } if !self.question_open() => {
                self.after_look_at_space(wanted, task)
            }
            FreeSpace::Removing {
                wanted,
                spare,
                task,
            } => self.after_freeing(wanted, spare, task),
            other => other,
        };
    }

    /// The next step once `task`, which looks up what the run `wanted` can spare, ended.
    fn after_look_at_space(
        &mut self,
        wanted: Wanted,
        task: TaskHandle<SpareCheckpoints>,
    ) -> FreeSpace {
        match task.poll() {
            TaskPoll::Running(_) => FreeSpace::Looking { wanted, task },
            TaskPoll::Done(Ok(spare)) if !spare.files.is_empty() => {
                self.bring_removal_forward();
                FreeSpace::Asking { wanted, spare }
            }
            TaskPoll::Done(Ok(_)) => {
                // What was shown of the run did not say this.
                self.tell_removed(&[]);
                let said = self.texts.text("free_space.none");
                self.announce(said);
                FreeSpace::Idle
            }
            TaskPoll::Done(Err(failure)) if failure.is_cancelled() => FreeSpace::Idle,
            TaskPoll::Done(Err(failure)) => self.space_not_freed(wanted, failure),
            TaskPoll::Cancelled | TaskPoll::Collected => FreeSpace::Idle,
        }
    }

    /// Deletes the checkpoints `spare` of the run `wanted`, as the person answered, and no other
    /// one, whatever has changed since the question.
    fn free_now(&self, wanted: Wanted, spare: SpareCheckpoints) -> FreeSpace {
        let Some(project) = self.state.project.as_ref().map(|open| open.info.clone()) else {
            return FreeSpace::Idle;
        };
        let core = Arc::clone(&self.services.core);
        let (asked, files) = (wanted.run.run.clone(), spare.files.clone());
        let label = Msg::new("free_space.task_remove");
        let task = self.tasks.spawn(label, false, move |task| {
            core.remove_spare_checkpoints(&project, &asked, &files, task)
        });
        FreeSpace::Removing {
            wanted,
            spare,
            task,
        }
    }

    /// The next step once `task`, which deletes the checkpoints `spare` of the run `wanted`,
    /// ended.
    fn after_freeing(
        &mut self,
        wanted: Wanted,
        spare: SpareCheckpoints,
        task: TaskHandle<RunRemoval>,
    ) -> FreeSpace {
        let removal = match task.poll() {
            TaskPoll::Running(_) => {
                return FreeSpace::Removing {
                    wanted,
                    spare,
                    task,
                };
            }
            TaskPoll::Done(Ok(removal)) => removal,
            TaskPoll::Done(Err(failure)) => return self.space_not_freed(wanted, failure),
            TaskPoll::Cancelled | TaskPoll::Collected => return FreeSpace::Idle,
        };
        self.tell_removed(&[]);
        let said = self.freed_line(&removal);
        self.announce(said);
        FreeSpace::Idle
    }

    /// The checkpoints of the run `wanted` stayed because of `failure`, and the person reads so.
    fn space_not_freed(&mut self, wanted: Wanted, failure: CoreFailure) -> FreeSpace {
        // What was shown of the run did not say this.
        self.tell_removed(&[]);
        self.bring_removal_forward();
        let Wanted { run, needed } = wanted;
        FreeSpace::Kept {
            kept: KeptRun { run, failure },
            needed,
        }
    }

    /// What the status bar says once the older checkpoints of a run are deleted.
    fn freed_line(&self, removal: &RunRemoval) -> String {
        let texts = &self.texts;
        let mut said = Vec::new();
        if removal.bytes > 0 {
            let size = size_text(removal.bytes, texts);
            said.push(texts.text("free_space.gone"));
            said.push(texts.format("remove_runs.freed", &[("size", &size)]));
        }
        if !removal.left.is_empty() {
            said.push(texts.text("free_space.rest"));
        } else if said.is_empty() {
            // Somebody else was faster.
            said.push(texts.text("free_space.none"));
        }
        said.join(" ")
    }

    /// Draws the question, how it goes on, or why the checkpoints stayed, and does what the
    /// person answers.
    pub(super) fn free_space_dialog(&mut self) {
        let state = match &self.ui.removal.space {
            FreeSpace::Idle | FreeSpace::Looking { .. } => return,
            FreeSpace::Asking { wanted, spare } => FreeSpaceState::Asking {
                run: &wanted.run,
                spare,
            },
            FreeSpace::Removing { wanted, spare, .. } => FreeSpaceState::Removing {
                run: &wanted.run,
                spare,
            },
            FreeSpace::Kept { kept, .. } => FreeSpaceState::Kept(kept),
        };
        let answer = free_space_ui(&self.ctx, &self.texts, state);
        if answer == RemoveRunsAnswer::Open {
            return;
        }
        match (answer, std::mem::take(&mut self.ui.removal.space)) {
            (RemoveRunsAnswer::Delete, FreeSpace::Asking { wanted, spare }) => {
                self.ui.removal.space = self.free_now(wanted, spare);
            }
            (RemoveRunsAnswer::Again, FreeSpace::Kept { kept, needed }) => {
                self.ask_to_free(Wanted {
                    run: kept.run,
                    needed,
                });
            }
            // The answer that keeps them.
            _ => {}
        }
    }
}
