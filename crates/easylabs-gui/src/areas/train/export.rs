//! Exporting the model of a run to a folder other programs read.
//!
//! The run is the one on screen. The person chooses a folder; if there is something in it
//! already, the model gets a new one in it. Then the core writes: the choice can be cancelled,
//! the writing cannot, and the window says so and waits for its end before it closes. Which
//! checkpoint and whether the time is recorded stands behind a fold. The result names the
//! folder by its last name only.
//!
//! The adapter of a run that trained one is added into the model before anything is written.
//! What comes of that is said beforehand; it shows how far it is, and it can be cancelled.

use super::chart::{explained_button, explained_card, side_card};
use super::parts::TrainPart;
use super::source::{RunEntry, RunPhase};
use super::state::{StartWhat, TrainState, project_of};
use super::text;
use crate::areas::data::size_text;
use crate::areas::folders::{folder_name, own_folder};
use crate::areas::part::AreaPart;
use crate::names::ListedRuns;
use crate::shell::button_height;
use crate::{AreaContext, GuiError, ShellRequest, UiTexts};
use easylabs_egui_kit::{
    ActionButton, Severity, Sign, ViewState, page, state_view, status_line, theme,
};
use easylabs_ir::{ADAPTER_EXPORT, EXPORT_RECORDS_TIME, Event, RunFileKind};
use easylabs_workbench::{
    ActionFacts, ActionId, Arrangement, CoreFailure, ExportChoice, ExportInfo, Milestone, Msg,
    RunId, TaskHandle, TaskId, TaskPoll, WbError,
};
use egui::{Label, TextStyle, Ui};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// The export asked for.
#[derive(Clone)]
struct Plan {
    run: RunId,
    choice: ExportChoice,
    /// Whether the run trained an adapter, which is merged first; none if that is not known.
    merges: Option<bool>,
}

/// A folder chosen, and whether the core merges an adapter before it writes there.
struct Chosen {
    folder: PathBuf,
    merges: bool,
}

/// What the part does now.
#[derive(Default)]
enum Work {
    #[default]
    Idle,
    /// The person chooses the folder.
    Choosing {
        plan: Plan,
        task: TaskHandle<Chosen>,
    },
    /// The core writes to the folder called `name`, after it merged the adapter if the run
    /// has one. Only the merging can be cancelled, and only it says how far it is.
    Writing {
        plan: Plan,
        name: String,
        merges: bool,
        progress: Option<f32>,
        task: TaskHandle<ExportInfo>,
    },
}

/// How the last export went; it stays on screen until the person closes it.
enum Outcome {
    Done {
        run: RunId,
        info: ExportInfo,
    },
    Failed {
        plan: Plan,
        /// The last name of the folder; empty if none was chosen.
        name: String,
        failure: CoreFailure,
    },
}

/// What the person did in the part this frame.
enum Act {
    CancelChoice,
    Again(Plan),
    Open(PathBuf),
    Close,
    CloseUnopened,
}

/// The export of a run. Its place is above the list of runs, for the run chosen there
/// ([`TrainState::chosen_run`]): its button in the row of the buttons of the pane, the rest
/// below that row.
#[derive(Default)]
pub(super) struct ExportPart {
    /// The run `checkpoints` and `step` are about.
    run: Option<RunId>,
    /// The steps its log records a checkpoint for, rising.
    checkpoints: Vec<u64>,
    /// Whether its log says that it trained an adapter.
    adapted: bool,
    /// The checkpoint chosen; the last one if none.
    step: Option<u64>,
    /// Whether the time is recorded, once the person chose.
    record_time: Option<bool>,
    work: Work,
    outcome: Option<Outcome>,
    opening: Option<TaskHandle<Result<(), GuiError>>>,
    /// Why the folder of the last export was not shown.
    unopened: Option<GuiError>,
}

/// Why `entry` cannot be exported now, as the key of the reason; none if it can.
fn refusal(state: &TrainState, entry: &RunEntry) -> Option<&'static str> {
    let works = state.job.as_ref().is_some_and(|job| job.run == entry.run)
        || state
            .starting
            .as_ref()
            .is_some_and(|starting| starting.what == StartWhat::Resume(entry.run.clone()));
    match entry.phase {
        _ if works => Some("export.running"),
        RunPhase::Running => Some("export.running"),
        RunPhase::Damaged => Some("export.window.damaged"),
        _ if !entry.has_checkpoint => Some("export.window.no_checkpoint"),
        _ => None,
    }
}

/// Why `run` cannot be exported now, as the key of the reason; none if it can.
fn blocked(state: &TrainState, run: Option<&RunId>) -> Option<&'static str> {
    let Some(run) = run else {
        return Some("export.window.choose_run");
    };
    if state.job.as_ref().is_some_and(|job| job.run == *run) {
        return Some("export.running");
    }
    let Some(list) = state.listed() else {
        return Some("export.window.not_read");
    };
    match list.iter().find(|entry| entry.run == *run) {
        Some(entry) => refusal(state, entry),
        None => Some("export.window.not_read"),
    }
}

/// Says why nothing can be exported. The line takes the room of the closed fold that stands
/// in its place otherwise, so that choosing another run moves none of the runs below.
fn reason_ui(ui: &mut Ui, reason: &str) {
    let line = ui.text_style_height(&TextStyle::Body);
    let margin = ((button_height(ui) - line) / 2.0).max(0.0);
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        ui.add_space(margin);
        status_line(ui, Sign::Hint, reason);
        ui.add_space(margin);
    });
}

/// The last name of `folder`, on one line with nothing hidden in it.
fn own_name(folder: &Path) -> String {
    let name = folder.file_name().unwrap_or_default();
    text::visible_line(&name.to_string_lossy())
}

impl ExportPart {
    fn is_idle(&self) -> bool {
        matches!(self.work, Work::Idle)
    }

    /// How many checkpoints the run `run` has, if it is the one on screen; 0 for any other.
    pub(super) fn checkpoints_of(&self, run: &RunId) -> usize {
        let known = self.run.as_ref() == Some(run);
        if known { self.checkpoints.len() } else { 0 }
    }

    /// Whether the core reads `run` now to export it.
    pub(super) fn is_exporting(&self, run: &RunId) -> bool {
        matches!(&self.work, Work::Writing { plan, .. } if plan.run == *run)
    }

    fn records_time(&self) -> bool {
        self.record_time.unwrap_or(EXPORT_RECORDS_TIME)
    }

    /// The export of `run` as it is set up.
    fn plan(&self, run: RunId) -> Plan {
        // What was chosen for another run does not count for this one.
        let step = self.step.filter(|_| self.run.as_ref() == Some(&run));
        Plan {
            run,
            choice: ExportChoice {
                step,
                record_time: self.records_time(),
            },
            merges: None,
        }
    }

    /// Whether `run` trained an adapter, as far as its record or its log is read.
    fn merges(&self, run: &RunId, state: &TrainState) -> Option<bool> {
        let recorded = state.known.detail_of(run);
        let logged = self.adapted && self.run.as_ref() == Some(run);
        recorded
            .map(|detail| detail.recipe.adapter.is_some())
            .or(logged.then_some(true))
    }

    /// Asks for the folder of `plan`, or says why it cannot be exported now.
    fn ask_folder(&mut self, mut plan: Plan, state: &TrainState, ctx: &mut AreaContext<'_>) {
        let reason = if self.is_idle() {
            blocked(state, Some(&plan.run))
        } else {
            Some("export.window.busy")
        };
        if let Some(reason) = reason {
            ctx.request(ShellRequest::Announce(ctx.texts.text(reason)));
            return;
        }
        self.outcome = None;
        self.unopened = None;
        plan.merges = plan.merges.or_else(|| self.merges(&plan.run, state));
        let merges = plan.merges;
        let run = plan.run.clone();
        let project = project_of(ctx);
        let called = project
            .as_ref()
            .map(|project| format!("{} {}", project.file.name, run.as_str()));
        let called = folder_name(&called.unwrap_or_default(), run.as_str());
        let core = Arc::clone(&ctx.services.core);
        let files = Arc::clone(&ctx.services.files);
        let title = state.names.name_in_sentence(plan.run.as_str(), ctx.texts);
        let title = ctx
            .texts
            .format("export.window.choose_folder", &[("run", &title)]);
        let task = ctx
            .tasks
            .spawn(Msg::new("export.window.task_folder"), true, move |task| {
                // A cancel withdraws the question, so that it does not wait on.
                let folder = files
                    .pick_folder_until(&title, &|| task.is_cancelled())
                    .ok_or_else(|| CoreFailure::from(WbError::Cancelled))?;
                let folder = own_folder(folder, &called);
                let recorded = || {
                    let detail = core.run_detail_for(project.as_ref()?, &run, task).ok()?;
                    Some(detail.recipe.adapter.is_some())
                };
                let merges = merges.or_else(recorded).unwrap_or(false);
                Ok(Chosen { folder, merges })
            });
        self.work = Work::Choosing { plan, task };
    }

    /// Lets the core write the export of `plan` to the folder chosen.
    fn write(&mut self, plan: Plan, chosen: Chosen, ctx: &mut AreaContext<'_>) {
        let Chosen { folder, merges } = chosen;
        let Some(project) = project_of(ctx) else {
            return;
        };
        let core = Arc::clone(&ctx.services.core);
        let opener = Arc::clone(&ctx.services.opener);
        let name = own_name(&folder);
        let wanted = plan.clone();
        let task = ctx
            .tasks
            .spawn(Msg::new("export.window.task_write"), merges, move |task| {
                let info = core.export_run(&project, &wanted.run, &folder, &wanted.choice, task)?;
                opener.export_made(&info);
                Ok(info)
            });
        self.work = Work::Writing {
            plan,
            name,
            merges,
            progress: None,
            task,
        };
    }

    fn poll_work(&mut self, ctx: &mut AreaContext<'_>) {
        match std::mem::take(&mut self.work) {
            Work::Idle => {}
            Work::Choosing { plan, task } => match task.poll() {
                TaskPoll::Running(_) => self.work = Work::Choosing { plan, task },
                TaskPoll::Done(Ok(chosen)) => self.write(plan, chosen, ctx),
                TaskPoll::Done(Err(failure)) => self.failed(plan, String::new(), failure, ctx),
                TaskPoll::Cancelled | TaskPoll::Collected => {}
            },
            Work::Writing {
                plan,
                name,
                merges,
                progress,
                task,
            } => match task.poll() {
                TaskPoll::Running(at) => {
                    self.work = Work::Writing {
                        plan,
                        name,
                        merges,
                        progress: at.and_then(|at| at.fraction()).or(progress),
                        task,
                    };
                }
                TaskPoll::Done(Ok(info)) => self.done(plan, info, ctx),
                TaskPoll::Done(Err(failure)) => self.failed(plan, name, failure, ctx),
                TaskPoll::Cancelled => ctx.request(ShellRequest::Announce(
                    ctx.texts.text("export.window.cancelled"),
                )),
                TaskPoll::Collected => {}
            },
        }
    }

    fn done(&mut self, plan: Plan, info: ExportInfo, ctx: &mut AreaContext<'_>) {
        ctx.state.reach(Milestone::ExportedARun);
        ctx.request(ShellRequest::Announce(done_line(&info, ctx.texts)));
        if let Some(project) = project_of(ctx) {
            // The folder by its own name, as everywhere in the window; the line then works
            // from the folder above it.
            let mut args = vec![
                ("project".to_owned(), project.folder.display().to_string()),
                ("run".to_owned(), plan.run.as_str().to_owned()),
                ("to".to_owned(), info.folder_name()),
            ];
            if let Some(step) = plan.choice.step {
                args.push(("step".to_owned(), step.to_string()));
            }
            if !plan.choice.record_time {
                args.push(("no-timestamp".to_owned(), String::new()));
            }
            ctx.request(ShellRequest::ShowCommand {
                action: ActionId::ExportRun,
                args,
            });
        }
        self.outcome = Some(Outcome::Done {
            run: plan.run,
            info,
        });
    }

    fn failed(
        &mut self,
        plan: Plan,
        name: String,
        failure: CoreFailure,
        ctx: &mut AreaContext<'_>,
    ) {
        if failure.is_cancelled() {
            return;
        }
        ctx.request(ShellRequest::Announce(
            ctx.texts.text("export.window.failed"),
        ));
        self.outcome = Some(Outcome::Failed {
            plan,
            name,
            failure,
        });
    }

    fn poll_opening(&mut self) {
        let Some(task) = &self.opening else {
            return;
        };
        match task.poll() {
            TaskPoll::Running(_) => return,
            TaskPoll::Done(Ok(Err(error))) => self.unopened = Some(error),
            TaskPoll::Done(_) | TaskPoll::Cancelled | TaskPoll::Collected => {}
        }
        self.opening = None;
    }

    fn open(&mut self, folder: PathBuf, ctx: &AreaContext<'_>) {
        let opener = Arc::clone(&ctx.services.opener);
        self.unopened = None;
        self.opening = Some(ctx.tasks.spawn(
            Msg::new("export.window.task_open"),
            false,
            move |_| Ok(opener.show_folder(&folder)),
        ));
    }

    /// Whether an export can be asked for: none goes on, and there is a run. While there is
    /// none, the list says how to get one.
    fn is_offered(&self, state: &TrainState) -> bool {
        self.is_idle() && state.listed().is_some_and(|list| !list.is_empty())
    }

    /// The button that exports the chosen run.
    pub(super) fn button(&mut self, ui: &mut Ui, state: &TrainState, ctx: &mut AreaContext<'_>) {
        if !self.is_offered(state) {
            return;
        }
        let run = state.chosen_run();
        let reason = blocked(state, run);
        let label = ctx.texts.text("export.window.start");
        let hint = ctx.texts.text(reason.unwrap_or("export.hint"));
        let button = ActionButton::new(&label);
        if explained_button(ui, reason.is_none(), button, &label, &hint)
            && let Some(run) = run.cloned()
        {
            self.ask_folder(self.plan(run), state, ctx);
        }
    }

    /// Why the button is off if it is, and what can be set.
    fn setup_ui(&mut self, ui: &mut Ui, state: &TrainState, ctx: &AreaContext<'_>) {
        let texts = ctx.texts;
        let run = state.chosen_run();
        if let Some(reason) = blocked(state, run) {
            reason_ui(ui, &texts.text(reason));
            return;
        }
        if run.is_some_and(|run| self.merges(run, state) == Some(true)) {
            page::hint(ui, &texts.text("export.window.adapter"));
            if ADAPTER_EXPORT.adapter {
                page::hint(ui, &texts.text("export.window.adapter_file"));
            }
        }
        let expert = ctx.settings.workspace.arrangement == Arrangement::Expert;
        page::fold(
            ui,
            "train.export.options",
            &texts.text("export.window.options"),
            expert,
            |ui| self.options_ui(ui, run, texts),
        );
    }

    fn options_ui(&mut self, ui: &mut Ui, run: Option<&RunId>, texts: &UiTexts) {
        // Until the log of the run is read, only its last checkpoint is known.
        let known = run.is_some() && self.run.as_ref() == run;
        let checkpoints: &[u64] = if known { &self.checkpoints } else { &[] };
        let last = texts.text("export.window.last_checkpoint");
        let at_step = |step: u64| {
            texts.format(
                "export.window.checkpoint_at",
                &[("step", &text::count(texts, step))],
            )
        };
        let mut step = self.step.filter(|_| known);
        egui::ComboBox::new("train.export.checkpoint", texts.text("export.checkpoint"))
            .selected_text(step.map_or_else(|| last.clone(), at_step))
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut step, None, last.as_str());
                for at in checkpoints.iter().rev() {
                    ui.selectable_value(&mut step, Some(*at), at_step(*at));
                }
            });
        if known {
            self.step = step;
        }
        page::hint(ui, &texts.text("export.checkpoint_help"));
        let mut record_time = self.records_time();
        if ui
            .checkbox(&mut record_time, texts.text("export.time"))
            .changed()
        {
            self.record_time = Some(record_time);
        }
        page::hint(ui, &texts.text("export.time_help"));
    }

    fn outcome_ui(&self, ui: &mut Ui, runs: &ListedRuns, texts: &UiTexts, acts: &mut Vec<Act>) {
        match &self.outcome {
            None => {}
            Some(Outcome::Done { run, info }) => {
                page::section(
                    ui,
                    "train.export.done",
                    &texts.text("export.window.done_title"),
                    None,
                    |ui| done_ui(ui, run, info, runs, texts, acts),
                );
            }
            Some(Outcome::Failed {
                plan,
                name,
                failure,
            }) => {
                let step = plan.choice.step.map(|step| text::count(texts, step));
                let mut fields = Vec::new();
                if !name.is_empty() {
                    fields.push(("shown", name.as_str()));
                }
                if let Some(step) = &step {
                    fields.push(("step", step.as_str()));
                }
                let content = explained_card(
                    texts,
                    Severity::Error,
                    texts.text("export.window.failed"),
                    failure,
                    &fields,
                    vec![
                        texts.text("export.window.again"),
                        texts.text("export.window.close"),
                    ],
                );
                match side_card(ui, &content) {
                    Some(0) => acts.push(Act::Again(plan.clone())),
                    Some(_) => acts.push(Act::Close),
                    None => {}
                }
            }
        }
        if let Some(error) = &self.unopened {
            let failure = CoreFailure::other(error.code(), error.to_string());
            let path = error.copyable();
            let mut actions = Vec::new();
            if path.is_some() {
                actions.push(texts.text("export.window.copy_path"));
            }
            actions.push(texts.text("export.window.close"));
            let content = explained_card(
                texts,
                Severity::Warning,
                texts.text("export.window.unopened"),
                &failure,
                &[],
                actions,
            );
            match (side_card(ui, &content), path) {
                (Some(0), Some(path)) => ui.ctx().copy_text(path),
                (Some(_), _) => acts.push(Act::CloseUnopened),
                (None, _) => {}
            }
        }
    }
}

/// "Exported step 1,000 to my-model."
fn done_line(info: &ExportInfo, texts: &UiTexts) -> String {
    texts.format(
        "export.done",
        &[
            ("step", &text::count(texts, info.step)),
            ("folder", &text::visible_line(&info.folder_name())),
        ],
    )
}

/// What an export wrote, and the way to its folder.
fn done_ui(
    ui: &mut Ui,
    run: &RunId,
    info: &ExportInfo,
    runs: &ListedRuns,
    texts: &UiTexts,
    acts: &mut Vec<Act>,
) {
    status_line(ui, Sign::Done, &done_line(info, texts));
    let called = runs.name(run.as_str(), texts);
    let shown = ui.add(Label::new(&called).wrap());
    let file = text::visible_line(run.as_str());
    if called != file {
        shown.on_hover_text(file);
    }
    let names: Vec<String> = info
        .files
        .iter()
        .map(|file| text::visible_line(&file.name))
        .collect();
    let bytes: u64 = info.files.iter().map(|file| file.bytes).sum();
    page::hint(
        ui,
        &texts.format(
            "export.window.files",
            &[
                ("count", &info.files.len().to_string()),
                ("size", &size_text(bytes, texts)),
                ("names", &names.join(", ")),
            ],
        ),
    );
    page::hint(ui, &texts.text(info.naming.text_key()));
    if let Some(adapter) = &info.adapter {
        let rank = adapter.rank.to_string();
        let line = texts.format("export.window.merged", &[("rank", &rank)]);
        status_line(ui, Sign::Done, &line);
        match &adapter.file {
            Some(file) => {
                let file = text::visible_line(file);
                let line = texts.format("export.window.adapter_alone", &[("file", &file)]);
                status_line(ui, Sign::Done, &line);
            }
            None if ADAPTER_EXPORT.adapter => {
                let line = texts.text("export.window.adapter_missing");
                status_line(ui, Sign::Attention, &line);
            }
            None => {}
        }
    }
    if !info.finished {
        status_line(ui, Sign::Hint, &texts.text("export.window.unfinished"));
    }
    ui.add_space(theme(ui).metrics().gap_s);
    page::button_row(ui, |ui| {
        if ui.button(texts.text("export.window.open")).clicked() {
            acts.push(Act::Open(info.folder.clone()));
        }
        if ui.button(texts.text("export.window.close")).clicked() {
            acts.push(Act::Close);
        }
    });
}

impl AreaPart<TrainState> for ExportPart {
    fn forget(&mut self) {
        // An export being written goes on to its end: nobody can stop it half way.
        if let Work::Choosing { task, .. } = &self.work {
            task.cancel();
        }
        *self = Self::default();
    }

    fn update(&mut self, _state: &mut TrainState, ctx: &mut AreaContext<'_>) {
        self.poll_work(ctx);
        self.poll_opening();
    }

    fn run_action(
        &mut self,
        action: ActionId,
        state: &mut TrainState,
        ctx: &mut AreaContext<'_>,
    ) -> bool {
        if action != ActionId::ExportRun {
            return false;
        }
        // The chosen run, or else the newest one that can be exported.
        let run = state.chosen_run().cloned().or_else(|| {
            let list = state.listed()?;
            list.iter()
                .rev()
                .find(|entry| refusal(state, entry).is_none())
                .map(|entry| entry.run.clone())
        });
        match run {
            Some(run) => self.ask_folder(self.plan(run), state, ctx),
            None => ctx.request(ShellRequest::Announce(
                ctx.texts.text("export.window.choose_run"),
            )),
        }
        true
    }

    fn facts(&self, state: &TrainState, facts: &mut ActionFacts) {
        let exportable = state.listed().map_or(0, |list| {
            list.iter()
                .filter(|entry| refusal(state, entry).is_none())
                .count()
        });
        facts.exportable_runs = Some(exportable);
    }

    fn runs_removed(
        &mut self,
        gone: &[RunId],
        _state: &mut TrainState,
        _ctx: &mut AreaContext<'_>,
    ) {
        if let Work::Choosing { plan, task } = &self.work
            && gone.contains(&plan.run)
        {
            task.cancel();
            self.work = Work::Idle;
        }
        // What was exported is still where it was put; only a try that failed has no run any more.
        self.outcome.take_if(
            |outcome| matches!(outcome, Outcome::Failed { plan, .. } if gone.contains(&plan.run)),
        );
    }

    fn cancel_task(&mut self, id: TaskId) -> bool {
        match &self.work {
            Work::Choosing { task, .. } if task.id() == id => {
                task.cancel();
                self.work = Work::Idle;
                true
            }
            Work::Writing { task, .. } if task.id() == id => task.cancel(),
            _ => false,
        }
    }

    fn is_busy(&self) -> bool {
        !self.is_idle() || self.opening.is_some()
    }

    fn is_saving(&self) -> bool {
        matches!(self.work, Work::Writing { .. })
    }
}

impl TrainPart for ExportPart {
    fn runs_ui(&mut self, ui: &mut Ui, state: &mut TrainState, ctx: &mut AreaContext<'_>) {
        let texts = ctx.texts;
        let mut acts = Vec::new();
        self.outcome_ui(ui, &state.names, texts, &mut acts);
        match &self.work {
            Work::Idle => {
                if self.is_offered(state) {
                    self.setup_ui(ui, state, ctx);
                }
            }
            Work::Choosing { .. } => {
                let shown = state_view(
                    ui,
                    ViewState::Working {
                        label: &texts.text("export.window.choosing"),
                        progress: None,
                        cancel: true,
                    },
                );
                if shown.cancel {
                    acts.push(Act::CancelChoice);
                }
            }
            Work::Writing {
                name,
                merges,
                progress,
                task,
                ..
            } => {
                // Once everything is merged, the rest is written to its end.
                let merging = progress.map_or(*merges, |done| done < 1.0);
                let key = match (merging, task.is_cancelling()) {
                    (true, true) => "export.window.cancelling",
                    (true, false) => "export.window.merging",
                    (false, _) => "export.window.writing",
                };
                let shown = state_view(
                    ui,
                    ViewState::Working {
                        label: &texts.format(key, &[("folder", name)]),
                        progress: progress.filter(|_| merging),
                        cancel: *merges && merging && !task.is_cancelling(),
                    },
                );
                if shown.cancel {
                    task.cancel();
                }
            }
        }
        for act in acts {
            match act {
                Act::Again(plan) => self.ask_folder(plan, state, ctx),
                Act::CancelChoice => {
                    if let Work::Choosing { task, .. } = std::mem::take(&mut self.work) {
                        task.cancel();
                    }
                }
                Act::Open(folder) => self.open(folder, ctx),
                Act::Close => {
                    self.outcome = None;
                    self.unopened = None;
                }
                Act::CloseUnopened => self.unopened = None,
            }
        }
    }

    fn event(&mut self, run: &RunId, event: &Event) {
        if self.run.as_ref() != Some(run) {
            self.run = Some(run.clone());
            self.checkpoints.clear();
            self.adapted = false;
            self.step = None;
        }
        match event {
            // The run begins, or goes on from this step: what came after it is void.
            Event::Started { step, .. } => {
                self.checkpoints.retain(|at| at <= step);
                self.step = self.step.filter(|at| at <= step);
            }
            Event::Checkpoint { step, .. } => {
                if self.checkpoints.last().is_none_or(|last| last < step) {
                    self.checkpoints.push(*step);
                }
            }
            Event::File {
                kind: RunFileKind::Adapter,
                ..
            } => self.adapted = true,
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn started(step: u64) -> Event {
        Event::Started {
            schema_version: 1,
            run_id: "run".to_owned(),
            step,
            device: "cpu".to_owned(),
            inputs_sha256: None,
        }
    }

    fn checkpoint(step: u64) -> Event {
        Event::Checkpoint {
            step,
            file: String::new(),
            sha256: String::new(),
        }
    }

    #[test]
    fn the_checkpoints_offered_are_those_the_run_still_has() {
        let run = RunId::new("run-1");
        let mut part = ExportPart::default();
        for event in [started(0), checkpoint(10), checkpoint(20), checkpoint(30)] {
            part.event(&run, &event);
        }
        part.step = Some(30);
        assert_eq!(part.plan(run.clone()).choice.step, Some(30));
        // It goes on from step 20: the one after it belongs to a part that was left.
        for event in [started(20), checkpoint(25)] {
            part.event(&run, &event);
        }
        assert_eq!(part.checkpoints, [10, 20, 25]);
        assert_eq!(part.checkpoints_of(&run), 3);
        assert_eq!(part.checkpoints_of(&RunId::new("run-2")), 0);
        assert_eq!(part.step, None);
        // What was chosen for one run does not count for another.
        part.step = Some(10);
        let other = RunId::new("run-2");
        assert_eq!(part.plan(other.clone()).choice.step, None);
        part.event(&other, &started(0));
        assert!(part.checkpoints.is_empty() && part.step.is_none());
    }
}
