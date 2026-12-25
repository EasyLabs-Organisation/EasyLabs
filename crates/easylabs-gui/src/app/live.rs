//! The window with the real core: closing while runs go on that no area follows, what the
//! actions on runs may do (whether a run can be continued, as the core says), and the notice
//! about the settings of an earlier version.
//!
//! Nothing here waits in a frame: stopping the runs before closing is a background task.

use super::App;
use crate::areas::training_jobs;
use crate::dialogs::{
    CloseRunsAnswer, bring_forward, close_runs_ui, leave_project_ui, run_question_id, stopping_ui,
};
use crate::saving::{Event, Look, Pending, RunQuestion, UnsavedState};
use crate::{RunInProject, UiTexts};
use easylabs_core::TakeOver;
use easylabs_live::TIMES;
use easylabs_workbench::{
    ActionFacts, Area, Dialog, JobId, Msg, ProjectInfo, RunSummary, TaskHandle, TaskPoll,
};
use egui::ViewportCommand;
use std::path::PathBuf;
use std::sync::Arc;

/// Where closing the window stands.
#[derive(Debug, Default)]
enum Closing {
    /// Not closing, or closing without runs.
    #[default]
    Idle,
    /// The user is asked whether the runs may be stopped.
    Asking,
    /// The runs are being stopped; the window closes when they have.
    Stopping(TaskHandle<bool>),
}

/// How many runs of the open project the core can continue now, asked in the background:
/// once for a project, and again after a run started or ended.
#[derive(Debug, Default)]
struct Continuable {
    /// The project and the count, once the core answered.
    known: Option<(PathBuf, usize)>,
    /// The question under way, for a project.
    asking: Option<(PathBuf, TaskHandle<usize>)>,
    /// Whether the count is to be asked again.
    stale: bool,
    /// The jobs that went on when the frame last looked: once they change, whoever started
    /// them, the count is asked again.
    jobs: Vec<JobId>,
}

/// A way to leave the open project that waits for the question about its run.
#[derive(Debug)]
struct LeavingProject {
    next: Pending,
    /// The unsaved changes as they were when the question came up: nothing had to be asked about
    /// them any more.
    state: UnsavedState,
}

/// What the window frame holds for the real core between frames.
#[derive(Debug, Default)]
pub(super) struct LiveUi {
    closing: Closing,
    leaving_project: Option<LeavingProject>,
    continuable: Continuable,
}

/// The notice about the decisions of an earlier version that were taken over, if one is
/// due.
pub(super) fn take_over_notice(texts: &UiTexts, outcome: &TakeOver) -> Option<String> {
    match outcome {
        TakeOver::NothingThere | TakeOver::AlreadyKnown => None,
        TakeOver::Copied => Some(texts.text("live.take_over_copied")),
        TakeOver::KeptBoth => Some(texts.text("live.take_over_kept_both")),
        TakeOver::Refused(_) => Some(texts.text("live.take_over_refused")),
    }
}

impl App {
    /// Asks whether the runs that go on may be stopped so that the window closes. Called by the
    /// machine of leaving, which keeps the window open until then.
    pub(super) fn ask_to_stop_runs(&mut self) {
        if matches!(self.ui.live.closing, Closing::Idle) {
            self.ui.live.closing = Closing::Asking;
            // "Keep EasyLabs open" has the keyboard first, so that Enter alone stops nothing.
            bring_forward(&self.ctx, run_question_id());
        }
    }

    /// Looks at the runs of the core; once per frame. What it asks about them is drawn later in
    /// the frame, by [`Self::live_dialogs`].
    pub(super) fn live_frame(&mut self) {
        self.tell_left_behind();
        self.count_continuable();
        self.poll_closing();
    }

    /// Says which temporary files the core could not remove since the last frame: what was
    /// written is complete, but a file stays in a folder of the user.
    fn tell_left_behind(&mut self) {
        for left in self.services.core.take_left_behind() {
            let text = self.left_behind_text(&left.file, &left.reason);
            self.notice(text);
        }
    }

    /// What the window says about the temporary file `file` that stays because of `reason`.
    pub(super) fn left_behind_text(&self, file: &str, reason: &str) -> String {
        self.texts
            .format("notice.left_behind", &[("file", file), ("reason", reason)])
    }

    /// Keeps the count of the runs of the open project the core can continue now: asks the
    /// core in the background for a project it does not know yet, or again once a run
    /// started or ended. A question the core could not answer counts none.
    fn count_continuable(&mut self) {
        let jobs = self.active_runs();
        let continuable = &mut self.ui.live.continuable;
        if continuable.jobs != jobs {
            continuable.jobs = jobs;
            continuable.stale = true;
        }
        if let Some((folder, task)) = &continuable.asking {
            let count = match task.poll() {
                TaskPoll::Running(_) => return,
                TaskPoll::Done(Ok(count)) => count,
                TaskPoll::Done(Err(_)) | TaskPoll::Cancelled | TaskPoll::Collected => 0,
            };
            continuable.known = Some((folder.clone(), count));
            continuable.asking = None;
        }
        let Some(project) = self.state.project.as_ref().map(|open| open.info.clone()) else {
            continuable.known = None;
            return;
        };
        let known = continuable
            .known
            .as_ref()
            .is_some_and(|(folder, _)| *folder == project.folder);
        if known && !continuable.stale {
            return;
        }
        continuable.stale = false;
        let core = Arc::clone(&self.services.core);
        let folder = project.folder.clone();
        let task = self
            .tasks
            .spawn(Msg::new("task.count_runs"), false, move |task| {
                let runs = core.runs_for(&project, task)?;
                Ok(RunSummary::resumable_newest_first(&runs).count())
            });
        self.ui.live.continuable.asking = Some((folder, task));
    }

    /// What the actions on runs may do now, whichever area is in front: pause the run the area
    /// Train follows, and continue a run of the open project once the core said one can be
    /// continued.
    pub(super) fn run_facts(&self, facts: &mut ActionFacts) {
        if let Some(train) = self.areas.get(Area::Train) {
            let mut known = ActionFacts::default();
            train.facts(&mut known);
            facts.running_runs = known.running_runs;
        }
        let open = self.state.project.as_ref().map(|open| &open.info.folder);
        let continuable = match &self.ui.live.continuable.known {
            Some((folder, count)) if Some(folder) == open => *count,
            _ => 0,
        };
        facts.resumable_runs = facts.resumable_runs.max(continuable);
    }

    /// The question about runs on screen, of an area or of the window frame: whether to stop
    /// the runs and close, whether to run in the free profile, or whether to delete runs. It is a
    /// question of the window like any other: nothing passes it.
    pub(super) fn run_question(&self) -> Option<RunQuestion> {
        let of_an_area = self.areas.iter().find_map(|view| view.question());
        let closing = !matches!(self.ui.live.closing, Closing::Idle);
        let leaving = self.ui.live.leaving_project.is_some();
        of_an_area
            .or(closing.then_some(RunQuestion::BeforeClosing))
            .or(leaving.then_some(RunQuestion::BeforeLeavingProject))
            .or(self.ui.removal.question())
    }

    /// The run that does not stay with its area when the open project closes.
    fn run_in_project(&self) -> Option<RunInProject> {
        self.state.project.as_ref()?;
        self.areas
            .iter()
            .find_map(|view| view.run_in_project(&self.texts))
    }

    /// Whether `opened` is the open project and a run goes on in it: taken anew, it would only stop
    /// that run.
    pub(super) fn is_open_with_a_run(&self, opened: &ProjectInfo) -> bool {
        let open = self.state.project.as_ref();
        open.is_some_and(|open| open.info.folder == opened.folder)
            && self.run_in_project().is_some()
    }

    /// Says that `project` is open already, with its run.
    pub(super) fn say_it_is_open(&mut self, project: &ProjectInfo) {
        let args = [("name", project.file.name.as_str())];
        let text = self.texts.format("notice.project_is_open", &args);
        self.announce(text);
    }

    /// Leaves the open project as `next` says; `next` closes it or shows another one. A run that
    /// goes on in it is asked about first.
    pub(super) fn leave_project(&mut self, next: Pending) {
        if self.run_in_project().is_none() {
            self.leave_project_now(next);
            return;
        }
        // A question is not answered behind the palette.
        self.state.close_dialog(&Dialog::Palette);
        let state = self.unsaved();
        self.ui.live.leaving_project = Some(LeavingProject { next, state });
        // It takes the focus also when it was asked before.
        bring_forward(&self.ctx, run_question_id());
    }

    fn leave_project_now(&mut self, next: Pending) {
        match next {
            Pending::CloseProject => self.close_project(),
            Pending::ProjectOpened(info) => self.project_opened(*info),
            Pending::CloseWindow | Pending::OpenProject | Pending::ShowGraph(_) => {}
        }
    }

    /// Draws the question about the run of the project that is to close, and does what it
    /// answers.
    fn leaving_project_dialog(&mut self) {
        let Some(waiting) = &self.ui.live.leaving_project else {
            return;
        };
        let other = matches!(waiting.next, Pending::ProjectOpened(_));
        let answer = match self.run_in_project() {
            Some(run) => leave_project_ui(&self.ctx, &self.texts, &run, other),
            // The run ended while the question was open: nothing is lost any more.
            None => CloseRunsAnswer::Stop,
        };
        if answer == CloseRunsAnswer::Open {
            return;
        }
        let Some(LeavingProject { next, state }) = self.ui.live.leaving_project.take() else {
            return;
        };
        if answer == CloseRunsAnswer::Keep {
            return;
        }
        if state == self.unsaved() {
            self.leave_project_now(next);
        } else {
            // Something changed behind the question: it is asked about like any other change.
            self.leave_step(Event::Wish(next));
        }
    }

    /// What may run in the open project changed: the runs that can go on are counted again.
    pub(super) fn count_runs_again(&mut self) {
        self.ui.live.continuable.stale = true;
    }

    /// Whether a run goes on that nobody asked the user about yet: then closing asks first.
    pub(super) fn runs_go_on(&self) -> bool {
        self.jobs_to_ask_about() > 0
    }

    /// How many jobs go on that nobody asked the user about yet: a job an area asked about
    /// itself, and that the user chose to stop for closing, is not asked about again.
    fn jobs_to_ask_about(&self) -> usize {
        let agreed: Vec<JobId> = Area::ALL
            .into_iter()
            .filter_map(|area| self.areas.get(area))
            .flat_map(|view| view.jobs_stopped_for_close())
            .collect();
        self.active_runs()
            .iter()
            .filter(|job| !agreed.contains(job))
            .count()
    }

    /// The jobs that train a run now. An answer of "Try it" is none: nothing is lost when it
    /// is stopped, so nobody is asked about it.
    fn active_runs(&self) -> Vec<JobId> {
        training_jobs(self.services.core.as_ref())
    }

    /// Asks the core to stop every run in the background and waits for them there; the
    /// window closes once they have stopped. A run on another machine is let go of: it does
    /// not need the window.
    fn stop_runs_for_close(&mut self) {
        let core = Arc::clone(&self.services.core);
        // As long as the core gives a worker to stop, then to end and to hand over the
        // rest of its error output.
        let limit = TIMES.cancel + TIMES.exit + TIMES.exit;
        let task = self
            .tasks
            .spawn(Msg::new("live.task_stop_runs"), false, move |_| {
                for active in core.active_jobs() {
                    let goes_on =
                        active.machine.is_some() && core.leave_job(active.job).unwrap_or(false);
                    if !goes_on {
                        let _ = core.cancel_job(active.job);
                    }
                }
                Ok(core.wait_for_jobs(limit))
            });
        self.ui.live.closing = Closing::Stopping(task);
    }

    /// The window closes: closing again goes through the question about unsaved changes.
    fn close_after_runs(&mut self) {
        self.ui.live.closing = Closing::Idle;
        self.ctx.send_viewport_cmd(ViewportCommand::Close);
    }

    fn poll_closing(&mut self) {
        let Closing::Stopping(task) = &self.ui.live.closing else {
            return;
        };
        match task.poll() {
            TaskPoll::Running(_) => {}
            // A run that started meanwhile is stopped as well.
            TaskPoll::Done(Ok(true)) if !self.services.core.active_jobs().is_empty() => {
                self.stop_runs_for_close();
            }
            TaskPoll::Done(Ok(true)) => self.close_after_runs(),
            TaskPoll::Done(_) | TaskPoll::Cancelled | TaskPoll::Collected => {
                self.ui.live.closing = Closing::Idle;
                let text = self.texts.text("live.close_slow");
                self.notice(text);
            }
        }
    }

    /// Draws what the window frame asks about runs; once per frame, after a wish to close was
    /// heard ([`Self::follow_close`]), so that its question is drawn in the same frame.
    pub(super) fn live_dialogs(&mut self) {
        self.leaving_project_dialog();
        let ctx = self.ctx.clone();
        match self.ui.live.closing {
            Closing::Idle => {}
            // Every run ended while the question was open: the window closes as asked.
            Closing::Asking if !self.runs_go_on() => self.close_after_runs(),
            Closing::Asking => {
                let mut jobs = self.services.core.active_jobs().into_iter();
                let away = jobs.any(|active| active.machine.is_some());
                let runs = self.jobs_to_ask_about() as u64;
                match close_runs_ui(&ctx, &self.texts, runs, away, self.ui.update.follows()) {
                    CloseRunsAnswer::Open => {}
                    CloseRunsAnswer::Keep => self.ui.live.closing = Closing::Idle,
                    CloseRunsAnswer::Stop => self.stop_runs_for_close(),
                }
            }
            Closing::Stopping(_) => stopping_ui(&ctx, &self.texts),
        }
    }
}
