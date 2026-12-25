//! Evaluating runs on data: what the evaluation of the chosen runs ([`super::evaluate`]) and
//! that of groups of seeds ([`super::seed_groups`]) have in common.
//!
//! - **The way in and back** ([`Desk`], [`header`]): an evaluation takes the place of the
//!   comparison in the pane of the differences until the person goes back.
//! - **The data** ([`DataChoice`]): a dataset of the project and one of its parts. The
//!   dataset the run was trained with is preselected, and of it the part held out from
//!   training, if there is one; else no part is, and a sentence says why.
//! - **The evaluation** ([`Measurement`]): one run after the other in the background, with
//!   its progress and a way to stop. What was evaluated before a stop stays.

use super::numbers::{NonFinite, number, percent, whole};
use super::report_view::failure_card;
use super::text::{outside, run_name};
use crate::areas::data::{dataset_label, part_choice, part_label};
use crate::names::ListedRuns;
use crate::{AreaContext, ShellRequest, UiTexts};
use easylabs_egui_kit::{
    Sign, ViewState, a11y, message_card, page, primary_button, progress_row, state_view,
    status_line, theme,
};
use easylabs_ir::{Event, StartWeights};
use easylabs_workbench::{
    ActionId, Area, Arrangement, Core, CoreFailure, DatasetInfo, EvaluationChoice, EvaluationInfo,
    Milestone, Msg, ProjectInfo, RunId, SplitIntegrity, TRAINING_PART, TaskContext, TaskHandle,
    TaskId, TaskPoll, WbError,
};
use egui::{ComboBox, Label, Ui};
use std::collections::{BTreeSet, VecDeque};
use std::sync::Arc;

/// What is evaluated in the pane of the differences.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Subject {
    /// The runs chosen in the table.
    Runs,
    /// A group of runs that differ only in their seed, or two.
    Groups,
}

/// The way into an evaluation, to which the keyboard focus goes back.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum Way {
    /// The way to the form, among the actions above the table of runs.
    #[default]
    Form,
    /// The button of the result of the comparison.
    Result,
}

/// Whether the pane of the differences shows an evaluation in place of the comparison.
#[derive(Debug, Default)]
pub(super) struct Desk {
    subject: Option<Subject>,
    /// The way back takes the keyboard focus when it is drawn next.
    focus_back: bool,
    /// The way in takes the keyboard focus when it is drawn next.
    focus_entry: bool,
    /// The way the person came.
    way: Way,
    /// The person asked for the check itself, not for the form.
    start: bool,
}

impl Desk {
    /// Whether an evaluation is shown.
    pub(super) fn is_open(&self) -> bool {
        self.subject.is_some()
    }

    /// Whether the evaluation of `subject` is shown.
    pub(super) fn shows(&self, subject: Subject) -> bool {
        self.subject == Some(subject)
    }

    /// Shows an evaluation, that of the chosen runs unless one is shown already.
    pub(super) fn open(&mut self) {
        self.subject = self.subject.or(Some(Subject::Runs));
        self.way = Way::Form;
        self.focus_back = true;
    }

    /// Shows the evaluation of the chosen runs and asks to start it on unseen data.
    pub(super) fn open_now(&mut self) {
        self.subject = Some(Subject::Runs);
        self.way = Way::Result;
        self.focus_back = true;
        self.start = true;
    }

    /// Whether the check was asked for; asked once, when everything it needs is read.
    pub(super) fn take_start(&mut self) -> bool {
        std::mem::take(&mut self.start)
    }

    /// Goes back to the comparison.
    pub(super) fn close(&mut self) {
        *self = Self {
            focus_entry: self.is_open(),
            way: self.way,
            ..Self::default()
        };
    }

    /// Whether the way in that is `way` takes the keyboard focus now; asked once per way
    /// back.
    pub(super) fn takes_entry_focus(&mut self, way: Way) -> bool {
        self.way == way && std::mem::take(&mut self.focus_entry)
    }
}

/// The way back to the comparison, what the view is for, and the choice of what is
/// evaluated.
pub(super) fn header(ui: &mut Ui, desk: &mut Desk, ctx: &AreaContext<'_>) {
    let texts = ctx.texts;
    let gap = theme(ui).metrics().gap_s;
    let back = ui.button(texts.text("evaluate.back"));
    if std::mem::take(&mut desk.focus_back) {
        back.request_focus();
        back.scroll_to_me(None);
    }
    ui.add_space(gap);
    page::page_header(
        ui,
        &texts.text("evaluate.title"),
        &texts.text("evaluate.intro"),
    );
    page::button_row(ui, |ui| {
        for (subject, key) in [
            (Subject::Runs, "evaluate.of_runs"),
            (Subject::Groups, "evaluate.of_groups"),
        ] {
            if ui
                .selectable_label(desk.shows(subject), texts.text(key))
                .clicked()
            {
                desk.subject = Some(subject);
                desk.start = false;
                ui.ctx().request_repaint();
            }
        }
    });
    ui.add_space(gap);
    if back.clicked() {
        desk.close();
        ui.ctx().request_repaint();
    }
}

/// Something read in the background. The answer before stays until the new one is there.
#[derive(Debug)]
pub(super) struct Reading<T> {
    task: Option<TaskHandle<T>>,
    answer: Option<Result<T, CoreFailure>>,
}

impl<T> Default for Reading<T> {
    fn default() -> Self {
        Self {
            task: None,
            answer: None,
        }
    }
}

impl<T> Reading<T> {
    /// Waits for `task` from now on; a reading before it is given up.
    pub(super) fn start(&mut self, task: TaskHandle<T>) {
        self.cancel();
        self.task = Some(task);
    }

    pub(super) fn cancel(&mut self) {
        if let Some(task) = self.task.take() {
            task.cancel();
        }
    }

    /// Gives the reading up if `id` is its task.
    pub(super) fn cancel_if(&mut self, id: TaskId) -> bool {
        let is_it = self.task.as_ref().is_some_and(|task| task.id() == id);
        if is_it {
            self.cancel();
        }
        is_it
    }

    /// Takes the answer if it arrived; `true` then.
    pub(super) fn poll(&mut self) -> bool {
        let Some(task) = &self.task else {
            return false;
        };
        let answer = match task.poll() {
            TaskPoll::Running(_) => return false,
            TaskPoll::Done(Err(failure)) if failure.is_cancelled() => None,
            TaskPoll::Done(answer) => Some(answer),
            TaskPoll::Cancelled | TaskPoll::Collected => None,
        };
        self.task = None;
        let arrived = answer.is_some();
        if arrived {
            self.answer = answer;
        }
        arrived
    }

    pub(super) fn is_running(&self) -> bool {
        self.task.is_some()
    }

    /// What was read last, if it could be read.
    pub(super) fn value(&self) -> Option<&T> {
        self.answer.as_ref()?.as_ref().ok()
    }

    /// Draws why there is nothing to show yet: it is being read, could not be read, or the
    /// reading was stopped; nothing if there is an answer. `true` when the person asked to
    /// read again. The keys name what is read and what failed.
    pub(super) fn waiting_ui(
        &mut self,
        ui: &mut Ui,
        texts: &UiTexts,
        loading: &str,
        failed: &str,
    ) -> bool {
        match &self.answer {
            Some(Ok(_)) => false,
            Some(Err(failure)) => {
                let mut card = failure_card(failure, failed, texts);
                card.actions = vec![texts.text("compare.load.again")];
                message_card(ui, &card) == Some(0)
            }
            None if self.is_running() => {
                let shown = state_view(
                    ui,
                    ViewState::Loading {
                        label: &texts.text(loading),
                        progress: None,
                        cancel: true,
                    },
                );
                if shown.cancel {
                    self.cancel();
                }
                false
            }
            None => {
                page::hint(ui, &texts.text("evaluate.reading_stopped"));
                ui.button(texts.text("compare.load.again")).clicked()
            }
        }
    }
}

/// The datasets of the project, and what is known of the run they are offered for.
#[derive(Debug)]
struct Offer {
    datasets: Vec<DatasetInfo>,
    /// The description of the dataset the run was trained with, as its recipe names it.
    trained_with: Option<String>,
    /// Those of the runs whose weights it goes on from: the model learned from them too.
    built_on: Vec<String>,
    /// Whether one of those runs is gone, so that nobody knows what it learned from.
    start_unknown: bool,
    /// The steps of its checkpoints.
    checkpoints: Vec<u64>,
}

/// The most runs followed back from one to the one its weights come from.
const MOST_ANCESTORS: usize = 64;

/// The descriptions of the datasets of the runs `start` leads to, the nearest first. One that
/// is no longer there ends the way; whether that happened is the second value.
fn learned_before(
    core: &dyn Core,
    project: &ProjectInfo,
    mut start: Option<StartWeights>,
    task: &TaskContext,
) -> (Vec<String>, bool) {
    let mut found = Vec::new();
    while let Some(StartWeights::Run { run, .. }) = start {
        if found.len() == MOST_ANCESTORS || task.is_cancelled() {
            break;
        }
        let Ok(detail) = core.run_detail_for(project, &RunId::new(run), task) else {
            return (found, true);
        };
        found.push(detail.recipe.data);
        start = detail.recipe.start;
    }
    (found, false)
}

/// Reads the datasets of `project` and what `run` was trained with.
fn read_offer(
    core: &dyn Core,
    project: &ProjectInfo,
    run: &RunId,
    task: &TaskContext,
) -> Result<Offer, CoreFailure> {
    let datasets = core.datasets(project, task)?;
    // What the run says of itself only decides what is preselected and which checkpoints can
    // be chosen: without it the person chooses, and the last checkpoint is evaluated.
    let (trained_with, start) = match core.run_detail_for(project, run, task) {
        Ok(detail) => (Some(detail.recipe.data), detail.recipe.start),
        Err(_) => (None, None),
    };
    let (built_on, start_unknown) = learned_before(core, project, start, task);
    let mut checkpoints = BTreeSet::new();
    let log = core.run_events(project, run, task, &mut |event| {
        if let Event::Checkpoint { step, .. } = event {
            checkpoints.insert(*step);
        }
    });
    if task.is_cancelled() {
        return Err(WbError::Cancelled.into());
    }
    if log.is_err() {
        checkpoints.clear();
    }
    Ok(Offer {
        datasets,
        trained_with,
        built_on,
        start_unknown,
        checkpoints: checkpoints.into_iter().collect(),
    })
}

/// The data runs are evaluated on: a dataset of the project and one of its parts, and for a
/// single run the checkpoint.
#[derive(Debug, Default)]
pub(super) struct DataChoice {
    offer: Reading<Offer>,
    /// The run the datasets are offered for.
    run: Option<RunId>,
    /// The description of the chosen dataset.
    dataset: Option<String>,
    /// Whether the person chose the dataset; then another run does not change it.
    by_hand: bool,
    /// The name of the chosen part.
    split: Option<String>,
    /// The step of the chosen checkpoint; none for the last one.
    step: Option<u64>,
}

impl DataChoice {
    /// Offers the data for `run`, and reads it if that is another run than before or
    /// `again` says so.
    pub(super) fn offer_for(&mut self, run: Option<&RunId>, again: bool, ctx: &AreaContext<'_>) {
        if self.run.as_ref() == run && !again {
            return;
        }
        if self.run.as_ref() != run {
            self.step = None;
        }
        self.offer.cancel();
        self.run = run.cloned();
        let (Some(run), Some(session)) = (run.cloned(), ctx.state.project.as_ref()) else {
            return;
        };
        let core = Arc::clone(&ctx.services.core);
        let project = session.info.clone();
        let task = ctx
            .tasks
            .spawn(Msg::new("evaluate.task.data"), true, move |task| {
                read_offer(core.as_ref(), &project, &run, task)
            });
        self.offer.start(task);
    }

    pub(super) fn poll(&mut self) {
        if self.offer.poll() {
            self.settle();
        }
    }

    pub(super) fn is_reading(&self) -> bool {
        self.offer.is_running()
    }

    pub(super) fn cancel(&mut self) {
        self.offer.cancel();
    }

    pub(super) fn cancel_if(&mut self, id: TaskId) -> bool {
        self.offer.cancel_if(id)
    }

    /// Makes the choice fit what was read: a dataset, part or checkpoint that is gone is no
    /// longer chosen, and what the person has not chosen is preselected.
    fn settle(&mut self) {
        let Some(offer) = self.offer.value() else {
            return;
        };
        let listed = |file: &Option<String>| {
            let file = file.as_ref()?;
            let found = offer.datasets.iter().find(|dataset| dataset.file == *file);
            found.map(|dataset| dataset.file.clone())
        };
        let kept = listed(&self.dataset).filter(|_| self.by_hand);
        self.by_hand = kept.is_some();
        let dataset = kept.or_else(|| listed(&offer.trained_with)).or_else(|| {
            match offer.datasets.as_slice() {
                [only] => Some(only.file.clone()),
                _ => None,
            }
        });
        self.step = self.step.filter(|step| offer.checkpoints.contains(step));
        let known = self
            .split
            .take()
            .filter(|_| dataset == self.dataset)
            .filter(|split| {
                let chosen = offer
                    .datasets
                    .iter()
                    .find(|known| Some(&known.file) == dataset.as_ref());
                chosen.is_some_and(|chosen| has_split(chosen, split))
            });
        self.dataset = dataset;
        self.split = known.or_else(|| self.chosen().and_then(held_out));
    }

    /// The chosen dataset.
    fn chosen(&self) -> Option<&DatasetInfo> {
        let file = self.dataset.as_ref()?;
        let datasets = &self.offer.value()?.datasets;
        datasets.iter().find(|dataset| dataset.file == *file)
    }

    /// What the evaluation is asked for, with what the dataset is called in `arrangement`, or
    /// the key of the text that says what is missing.
    pub(super) fn ready(
        &self,
        arrangement: Arrangement,
    ) -> Result<(EvaluationChoice, String), &'static str> {
        if self.is_reading() {
            return Err("evaluate.blocked.reading");
        }
        if self.offer.value().is_none() {
            return Err("evaluate.blocked.unread");
        }
        let dataset = self.chosen().ok_or("evaluate.blocked.no_dataset")?;
        let split = self.split.clone().ok_or("evaluate.blocked.no_split")?;
        if is_damaged(dataset, &split) {
            return Err("evaluate.blocked.damaged");
        }
        let choice = EvaluationChoice {
            step: self.step,
            dataset_file: Some(dataset.file.clone()),
            split,
        };
        let name = dataset_label(&dataset.manifest, arrangement);
        Ok((choice, name.to_owned()))
    }

    /// The section with the choice; with `checkpoints` also that of the checkpoint.
    pub(super) fn ui(&mut self, ui: &mut Ui, checkpoints: bool, ctx: &mut AreaContext<'_>) {
        let texts = ctx.texts;
        let explain = ctx.settings.workspace.explanations;
        let hint = texts.text("evaluate.data.hint");
        let mut again = false;
        if !checkpoints {
            // A checkpoint chosen for one run says nothing about several.
            self.step = None;
        }
        page::section(
            ui,
            "evaluate.data",
            &texts.text("evaluate.data.title"),
            explain.then_some(hint.as_str()),
            |ui| {
                again = self.offer.waiting_ui(
                    ui,
                    texts,
                    "evaluate.data.loading",
                    "evaluate.data.failed",
                );
                let Some(offer) = self.offer.value() else {
                    return;
                };
                if offer.datasets.is_empty() {
                    page::hint(ui, &texts.text("evaluate.data.none"));
                    if ui.button(texts.text("evaluate.data.go")).clicked() {
                        ctx.request(ShellRequest::Run(ActionId::GoTo(Area::Data)));
                    }
                    return;
                }
                self.choices_ui(ui, explain, ctx.settings.workspace.arrangement, texts);
                if checkpoints {
                    self.checkpoint_ui(ui, ctx);
                }
            },
        );
        if again {
            let run = self.run.clone();
            self.offer_for(run.as_ref(), true, ctx);
        }
    }

    /// The dataset, its part, and what the choice means.
    fn choices_ui(
        &mut self,
        ui: &mut Ui,
        explain: bool,
        arrangement: Arrangement,
        texts: &UiTexts,
    ) {
        let Some(offer) = self.offer.value() else {
            return;
        };
        let chosen = self.chosen();
        let nothing = texts.text("evaluate.data.choose");
        let called = |dataset: &DatasetInfo| outside(dataset_label(&dataset.manifest, arrangement));
        let datasets = offer
            .datasets
            .iter()
            .map(|dataset| (dataset.file.clone(), called(dataset)));
        let dataset = pick(
            ui,
            "evaluate.dataset",
            &texts.text("evaluate.data.dataset"),
            &chosen.map_or_else(|| nothing.clone(), called),
            datasets,
            self.dataset.as_ref(),
        );
        let mut split = None;
        if let Some(chosen) = chosen {
            let shown = |part: &str| part_choice(part, arrangement == Arrangement::Expert, texts);
            let parts = chosen
                .manifest
                .splits
                .iter()
                .map(|split| (split.name.clone(), shown(&split.name)));
            split = pick(
                ui,
                "evaluate.split",
                &texts.text("evaluate.data.split"),
                &self.split.as_deref().map_or(nothing, shown),
                parts,
                self.split.as_ref(),
            );
            let mut learned = offer.trained_with.iter().chain(&offer.built_on);
            let knows = learned.clone().any(|file| *file == chosen.file);
            let others = learned.any(|file| *file != chosen.file);
            match self.split.as_deref() {
                None if held_out(chosen).is_none() => {
                    let button = texts.text("data.hold_out.start");
                    let line = texts.format("evaluate.data.no_held_out", &[("button", &button)]);
                    status_line(ui, Sign::Hint, &line);
                }
                None => {}
                Some(split) if is_damaged(chosen, split) => {
                    let line = texts.text("evaluate.blocked.damaged");
                    status_line(ui, Sign::Attention, &line);
                }
                Some(TRAINING_PART) if knows => {
                    status_line(ui, Sign::Attention, &texts.text("seed_group.trained_on"));
                }
                // It can be made of the one the run learned from, with nothing new in it.
                Some(EvaluationChoice::HELD_OUT) if others => {
                    let line = texts.text("evaluate.data.other_dataset");
                    status_line(ui, Sign::Attention, &line);
                }
                Some(EvaluationChoice::HELD_OUT) if offer.start_unknown => {
                    let line = texts.text("evaluate.data.start_unknown");
                    status_line(ui, Sign::Attention, &line);
                }
                Some(EvaluationChoice::HELD_OUT) if explain => {
                    page::hint(ui, &texts.text("seed_group.held_out"));
                }
                Some(_) => {}
            }
        }
        if let Some(file) = dataset {
            self.dataset = Some(file);
            self.by_hand = true;
            self.split = self.chosen().and_then(held_out);
        } else if split.is_some() {
            self.split = split;
        }
    }

    /// The choice of the checkpoint, behind a fold: only some people need it.
    fn checkpoint_ui(&mut self, ui: &mut Ui, ctx: &AreaContext<'_>) {
        let texts = ctx.texts;
        let Some(offer) = self.offer.value() else {
            return;
        };
        let step_text = |step: Option<u64>| match step {
            Some(step) => texts.format(
                "evaluate.data.checkpoint_step",
                &[("step", &whole(step, texts.language()))],
            ),
            None => texts.text("evaluate.data.checkpoint_last"),
        };
        let current = self.step;
        let mut picked = None;
        page::fold(
            ui,
            "evaluate.advanced",
            &texts.text("evaluate.data.advanced"),
            false,
            |ui| {
                let steps = offer.checkpoints.iter().rev().map(|step| Some(*step));
                let options = std::iter::once(None)
                    .chain(steps)
                    .map(|step| (step, step_text(step)));
                picked = pick(
                    ui,
                    "evaluate.checkpoint",
                    &texts.text("evaluate.data.checkpoint"),
                    &step_text(current),
                    options,
                    Some(&current),
                );
                if ctx.settings.workspace.explanations {
                    page::hint(ui, &texts.text("evaluate.data.checkpoint_hint"));
                }
            },
        );
        if let Some(step) = picked {
            self.step = step;
        }
    }
}

fn has_split(dataset: &DatasetInfo, split: &str) -> bool {
    let mut splits = dataset.manifest.splits.iter();
    splits.any(|known| known.name == split)
}

/// The part of `dataset` held out from training, if it has one.
fn held_out(dataset: &DatasetInfo) -> Option<String> {
    let name = EvaluationChoice::HELD_OUT;
    has_split(dataset, name).then(|| name.to_owned())
}

/// Whether the file of `split` is known to be missing or not the one described.
fn is_damaged(dataset: &DatasetInfo, split: &str) -> bool {
    dataset.splits.iter().any(|(name, integrity)| {
        name == split
            && matches!(
                integrity,
                SplitIntegrity::Missing | SplitIntegrity::Changed { .. }
            )
    })
}

/// A list to pick one of `options` from, under its name `label`. Returns the value picked
/// this frame, if it is another than `chosen`.
pub(super) fn pick<T: PartialEq>(
    ui: &mut Ui,
    id: &str,
    label: &str,
    current: &str,
    options: impl Iterator<Item = (T, String)>,
    chosen: Option<&T>,
) -> Option<T> {
    ui.add(Label::new(label).selectable(false));
    // Room for a long name, but never more than there is; what does not fit is cut.
    let spacing = ui.spacing();
    let width = (spacing.combo_width + spacing.text_edit_width).min(ui.available_width());
    let mut picked = None;
    let list = ComboBox::from_id_salt(id)
        .selected_text(current)
        .width(width)
        .truncate()
        .show_ui(ui, |ui| {
            for (value, name) in options {
                let is_chosen = chosen == Some(&value);
                if ui.selectable_label(is_chosen, name).clicked() && !is_chosen {
                    picked = Some(value);
                }
            }
        });
    a11y::name(ui.ctx(), list.response.id, label, Some(current));
    picked
}

/// The answer for one run.
#[derive(Debug)]
pub(super) struct Outcome {
    pub(super) run: RunId,
    pub(super) result: Result<EvaluationInfo, CoreFailure>,
}

/// Runs being evaluated on the same data, one after the other, and what came out so far.
#[derive(Debug)]
pub(super) struct Measurement {
    choice: EvaluationChoice,
    /// What the dataset is called.
    dataset: String,
    waiting: VecDeque<RunId>,
    running: Option<(RunId, TaskHandle<EvaluationInfo>)>,
    /// How far the run being evaluated is, from 0 to 1, if known.
    share: Option<f32>,
    total: usize,
    outcomes: Vec<Outcome>,
    stopped: bool,
}

impl Measurement {
    /// Starts to evaluate `runs` as `choice` says.
    pub(super) fn start(
        runs: Vec<RunId>,
        (choice, dataset): (EvaluationChoice, String),
        ctx: &AreaContext<'_>,
    ) -> Self {
        let mut started = Self {
            choice,
            dataset,
            total: runs.len(),
            waiting: runs.into(),
            running: None,
            share: None,
            outcomes: Vec::new(),
            stopped: false,
        };
        started.start_next(ctx);
        started
    }

    /// Starts the next run that waits.
    fn start_next(&mut self, ctx: &AreaContext<'_>) {
        self.share = None;
        let Some(session) = ctx.state.project.as_ref() else {
            self.stop();
            return;
        };
        let Some(run) = self.waiting.pop_front() else {
            return;
        };
        let core = Arc::clone(&ctx.services.core);
        let project = session.info.clone();
        let (asked, choice) = (run.clone(), self.choice.clone());
        let task = ctx
            .tasks
            .spawn(Msg::new("evaluate.task.run"), true, move |task| {
                core.evaluate_run(&project, &asked, &choice, task)
            });
        self.running = Some((run, task));
    }

    /// Takes what arrived and goes on with the next run; `true` in the frame it ends.
    pub(super) fn update(&mut self, ctx: &mut AreaContext<'_>) -> bool {
        let Some((run, task)) = &self.running else {
            return false;
        };
        let result = match task.poll() {
            TaskPoll::Running(progress) => {
                self.share = progress.and_then(|progress| progress.fraction());
                return false;
            }
            TaskPoll::Done(Err(failure)) if failure.is_cancelled() => None,
            TaskPoll::Done(result) => Some(result),
            TaskPoll::Cancelled | TaskPoll::Collected => None,
        };
        let run = run.clone();
        self.running = None;
        let Some(result) = result else {
            self.stop();
            return true;
        };
        if result.is_ok() {
            ctx.state.reach(Milestone::EvaluatedARun);
        }
        self.outcomes.push(Outcome { run, result });
        self.start_next(ctx);
        if self.is_running() {
            return false;
        }
        let texts = ctx.texts;
        let done = self.outcomes.iter().filter(|known| known.result.is_ok());
        let line = texts.format(
            "evaluate.done",
            &[
                ("count", &done.count().to_string()),
                ("total", &self.total.to_string()),
            ],
        );
        ctx.request(ShellRequest::Announce(line));
        true
    }

    /// Lets go of the runs `gone`, which were deleted: none of them is evaluated any more, and what
    /// came out for them goes.
    pub(super) fn forget(&mut self, gone: &[RunId], ctx: &AreaContext<'_>) {
        self.waiting.retain(|run| !gone.contains(run));
        self.outcomes.retain(|known| !gone.contains(&known.run));
        if let Some((_, task)) = self.running.take_if(|(run, _)| gone.contains(run)) {
            task.cancel();
            self.start_next(ctx);
        }
        self.total = self.outcomes.len() + self.waiting.len() + usize::from(self.is_running());
    }

    /// Stops; what was evaluated so far stays.
    pub(super) fn stop(&mut self) {
        self.waiting.clear();
        self.stopped = true;
        if let Some((_, task)) = self.running.take() {
            task.cancel();
        }
    }

    /// Stops if `id` is the task that evaluates.
    pub(super) fn stop_if(&mut self, id: TaskId) -> bool {
        let is_it = self
            .running
            .as_ref()
            .is_some_and(|(_, task)| task.id() == id);
        if is_it {
            self.stop();
        }
        is_it
    }

    pub(super) fn is_running(&self) -> bool {
        self.running.is_some()
    }

    /// Whether it was stopped before every run was evaluated.
    pub(super) fn was_stopped(&self) -> bool {
        self.stopped
    }

    /// What came out so far, in the order the runs were given.
    pub(super) fn outcomes(&self) -> &[Outcome] {
        &self.outcomes
    }

    /// "On the part “For checking” of the dataset “tiny”."
    pub(super) fn data_text(&self, texts: &UiTexts) -> String {
        texts.format(
            "evaluate.result.data",
            &[
                ("split", &part_label(&self.choice.split, texts)),
                ("dataset", &outside(&self.dataset)),
            ],
        )
    }

    /// How far it is, with a way to stop. The run is called as `names` has it.
    pub(super) fn progress_ui(&mut self, ui: &mut Ui, names: &ListedRuns, texts: &UiTexts) {
        let Some((run, _)) = &self.running else {
            return;
        };
        let done = self.outcomes.len();
        let label = texts.format(
            "evaluate.running",
            &[
                ("run", &run_name(run.as_str(), names, texts)),
                ("number", &(done + 1).to_string()),
                ("total", &self.total.to_string()),
            ],
        );
        // Nothing is known only before the first report of the first run.
        let known = done > 0 || self.share.is_some();
        let share = (done as f32 + self.share.unwrap_or(0.0)) / self.total.max(1) as f32;
        if progress_row(ui, &label, known.then_some(share), true) {
            self.stop();
        }
    }
}

/// The main button `label`, or the progress while an evaluation runs. `blocked` is the key
/// of the text that says why it cannot start. `true` when the person started it.
pub(super) fn start_ui(
    ui: &mut Ui,
    label: &str,
    blocked: Option<&'static str>,
    measurement: Option<&mut Measurement>,
    names: &ListedRuns,
    texts: &UiTexts,
) -> bool {
    if let Some(running) = measurement.filter(|known| known.is_running()) {
        running.progress_ui(ui, names, texts);
        ui.add_space(theme(ui).metrics().gap_m);
        return false;
    }
    let button = ui
        .add_enabled_ui(blocked.is_none(), |ui| primary_button(ui, label))
        .inner;
    if let Some(reason) = blocked {
        status_line(ui, Sign::Hint, &texts.text(reason));
    }
    ui.add_space(theme(ui).metrics().gap_m);
    button.clicked()
}

/// `value` in the written form of the language, or in words what it is instead of a number.
pub(super) fn value_text(value: f64, texts: &UiTexts) -> String {
    number(value, texts.language()).unwrap_or_else(|| {
        NonFinite::of(value).map_or_else(String::new, |kind| texts.text(kind.key()))
    })
}

/// What limits a loss if the model knows the data, or may know it; none if nothing says so.
pub(super) fn known_data_text(info: &EvaluationInfo, texts: &UiTexts) -> Option<String> {
    if info.trained_on {
        Some(texts.text("seed_group.trained_on"))
    } else if info.other_data {
        Some(texts.text("evaluate.data.other_dataset"))
    } else if info.start_unknown {
        Some(texts.text("evaluate.data.start_unknown"))
    } else {
        None
    }
}

/// How much the evaluation rests on. A single example is said to be very little.
pub(super) fn amount_text(info: &EvaluationInfo, texts: &UiTexts) -> String {
    let count = |value: u64| whole(value, texts.language());
    let positions = count(info.positions);
    if info.sequences == 1 {
        return texts.format("evaluate.result.amount_one", &[("positions", &positions)]);
    }
    texts.format(
        "evaluate.result.amount",
        &[
            ("examples", &count(info.sequences)),
            ("positions", &positions),
        ],
    )
}

/// The share of right guesses of `info`, if the model gives a score per possible answer.
pub(super) fn accuracy_text(info: &EvaluationInfo, texts: &UiTexts) -> Option<String> {
    let share = percent(info.accuracy()?, texts.language());
    Some(texts.format("evaluate.result.accuracy", &[("share", &share)]))
}

/// A card for each kind of failure among `outcomes`, once per code.
pub(super) fn failures_ui(ui: &mut Ui, outcomes: &[Outcome], texts: &UiTexts) {
    let mut shown = BTreeSet::new();
    for failure in outcomes
        .iter()
        .filter_map(|outcome| outcome.result.as_ref().err())
    {
        let code = failure.code.as_str();
        if !shown.insert(code) {
            continue;
        }
        let mut card = failure_card(failure, "evaluate.result.failed_title", texts);
        if let Some(own) = texts.other_blocks(code, "evaluate") {
            (card.what, card.why, card.fix) = own;
        }
        ui.push_id(("evaluate.failure", code), |ui| {
            message_card(ui, &card);
        });
    }
}
