//! Evaluating the chosen runs: the loss of a checkpoint of each on data, preferably data it
//! has not seen, how often its best guess is right, and how much data the numbers rest on.
//!
//! The way in stands with the other buttons above the table of runs. The evaluation itself
//! takes the place of the differences. Nothing of it changes a run or is written to the
//! project.

use super::measure::{
    DataChoice, Measurement, Outcome, Subject, accuracy_text, amount_text, failures_ui, header,
    known_data_text, start_ui, value_text,
};
use super::parts::ComparePart;
use super::text::run_name;
use super::{CompareArea, List};
use crate::areas::part::AreaPart;
use crate::names::ListedRuns;
use crate::{AreaContext, ShellRequest, UiTexts};
use easylabs_egui_kit::{Sign, ViewState, page, state_view, status_line, theme};
use easylabs_workbench::{ActionFacts, ActionId, Area, EvaluationChoice, RunId, RunState, TaskId};
use egui::{ScrollArea, Ui};

/// The evaluation of the chosen runs, and its result.
#[derive(Debug, Default)]
pub(super) struct EvaluatePart {
    data: DataChoice,
    measurement: Option<Measurement>,
    /// Whether the evaluation of runs was shown in the last frame.
    shown_before: bool,
    /// The reading of the data was stopped: nothing starts by itself after that.
    halted: bool,
}

/// The chosen runs that can be evaluated, and the others with the key of the reason.
#[derive(Debug, Default)]
struct Candidates {
    ready: Vec<RunId>,
    left_out: Vec<(RunId, &'static str)>,
}

/// Why a run in `state` cannot be evaluated: the key of a text. Whatever stopped a run, its
/// last checkpoint is a state it proves.
fn obstacle(state: RunState, has_checkpoint: bool) -> Option<&'static str> {
    match state {
        RunState::Running => Some("evaluate.runs.running"),
        RunState::Damaged => Some("evaluate.runs.damaged"),
        _ if !has_checkpoint => Some("evaluate.runs.no_checkpoint"),
        _ => None,
    }
}

/// What can be evaluated of the runs chosen in `area`, in the order they were chosen, or of
/// the one run somebody came to evaluate.
fn candidates(area: &CompareArea) -> Candidates {
    let mut found = Candidates::default();
    let runs = match &area.evaluate_only {
        Some(run) => std::slice::from_ref(run),
        None => area.chosen.as_slice(),
    };
    for run in runs {
        let Some(row) = area.table.rows().iter().find(|row| row.run == *run) else {
            continue;
        };
        match obstacle(row.state, row.has_checkpoint) {
            None => found.ready.push(run.clone()),
            Some(reason) => found.left_out.push((run.clone(), reason)),
        }
    }
    found
}

impl EvaluatePart {
    /// The section with the runs: which are evaluated and which are not, and why. If more
    /// runs are chosen than the one to evaluate (`more`), it says so; returns whether all of
    /// them are to be evaluated.
    fn runs_ui(
        ui: &mut Ui,
        runs: &Candidates,
        more: bool,
        names: &ListedRuns,
        texts: &UiTexts,
    ) -> bool {
        let mut all = false;
        page::section(
            ui,
            "evaluate.runs",
            &texts.text("evaluate.runs.title"),
            None,
            |ui| {
                if runs.ready.is_empty() && runs.left_out.is_empty() {
                    state_view(
                        ui,
                        ViewState::Empty {
                            title: &texts.text("evaluate.runs.none_title"),
                            hint: &texts.text("evaluate.runs.none_hint"),
                            action: None,
                        },
                    );
                    return;
                }
                for run in &runs.ready {
                    status_line(ui, Sign::Done, &run_name(run.as_str(), names, texts));
                }
                for (run, reason) in &runs.left_out {
                    let name = run_name(run.as_str(), names, texts);
                    let line = format!("{name}: {}", texts.text(reason));
                    status_line(ui, Sign::Attention, &line);
                }
                if more {
                    page::hint(ui, &texts.text("evaluate.runs.only_this"));
                    all = ui.button(texts.text("evaluate.runs.all")).clicked();
                }
            },
        );
        all
    }

    /// Starts the check asked for with one click, once the list of runs and the data are
    /// read: only on the part held back from training, never on what the runs learned from.
    /// Otherwise nothing starts, and the form says what is missing.
    fn start_asked(&mut self, runs: Vec<RunId>, area: &mut CompareArea, ctx: &mut AreaContext<'_>) {
        let read =
            matches!(area.list, List::Ready) && area.again.is_none() && !self.data.is_reading();
        if !read || !area.desk.take_start() {
            return;
        }
        let running = self
            .measurement
            .as_ref()
            .is_some_and(Measurement::is_running);
        if let Ok(choice) = self.data.ready(ctx.settings.workspace.arrangement)
            && choice.0.split == EvaluationChoice::HELD_OUT
            && !runs.is_empty()
            && !running
            && !self.halted
        {
            self.start(runs, choice, ctx);
        }
    }

    /// The section with what came out, run by run, and how far the numbers can be trusted.
    fn results_ui(&self, ui: &mut Ui, names: &ListedRuns, texts: &UiTexts) {
        let Some(measured) = &self.measurement else {
            return;
        };
        let outcomes = measured.outcomes();
        if outcomes.is_empty() && !measured.was_stopped() {
            return;
        }
        page::section(
            ui,
            "evaluate.results",
            &texts.text("evaluate.result.title"),
            Some(measured.data_text(texts).as_str()),
            |ui| {
                if measured.was_stopped() {
                    status_line(ui, Sign::Hint, &texts.text("evaluate.result.stopped"));
                }
                // How much the numbers rest on is said once where it is the same for all.
                let amounts: Vec<String> = outcomes
                    .iter()
                    .filter_map(|outcome| outcome.result.as_ref().ok())
                    .map(|info| amount_text(info, texts))
                    .collect();
                let shared = amounts
                    .first()
                    .filter(|first| amounts.iter().all(|amount| amount == *first));
                for outcome in outcomes {
                    let name = run_name(outcome.run.as_str(), names, texts);
                    outcome_ui(ui, outcome, &name, shared.is_none(), texts);
                }
                if let Some(amount) = shared {
                    page::hint(ui, amount);
                }
                failures_ui(ui, outcomes, texts);
                if outcomes.iter().any(|outcome| outcome.result.is_ok()) {
                    page::hint(ui, &texts.text("evaluate.result.one_seed"));
                }
            },
        );
    }

    /// Starts to evaluate `runs` as `choice` says.
    fn start(
        &mut self,
        runs: Vec<RunId>,
        choice: (EvaluationChoice, String),
        ctx: &mut AreaContext<'_>,
    ) {
        if let [run] = runs.as_slice()
            && let Some(session) = ctx.state.project.as_ref()
        {
            let (chosen, _) = &choice;
            let folder = session.info.folder.display().to_string();
            let mut args = vec![
                ("project".to_owned(), folder),
                ("run".to_owned(), run.as_str().to_owned()),
                ("split".to_owned(), chosen.split.clone()),
            ];
            if let Some(file) = &chosen.dataset_file {
                args.push(("data".to_owned(), file.clone()));
            }
            if let Some(step) = chosen.step {
                args.push(("step".to_owned(), step.to_string()));
            }
            ctx.request(ShellRequest::ShowCommand {
                action: ActionId::EvaluateRun,
                args,
            });
        }
        self.measurement = Some(Measurement::start(runs, choice, ctx));
    }
}

/// What came out for one run, called `name`: its loss, how often its best guess is right,
/// how much data that rests on if `with_amount`, and a warning if it is the data the run
/// learned from.
fn outcome_ui(ui: &mut Ui, outcome: &Outcome, name: &str, with_amount: bool, texts: &UiTexts) {
    page::subheading(ui, name);
    match &outcome.result {
        Ok(info) => {
            let loss = value_text(info.loss, texts);
            let line = texts.format("evaluate.result.loss", &[("loss", &loss)]);
            status_line(ui, Sign::Done, &line);
            if let Some(line) = accuracy_text(info, texts) {
                ui.label(line);
            }
            let step = super::numbers::whole(info.step, texts.language());
            let line = texts.format("evaluate.result.checkpoint", &[("step", &step)]);
            if with_amount {
                let amount = amount_text(info, texts);
                page::hint(ui, &format!("{amount} {line}"));
            } else {
                page::hint(ui, &line);
            }
            if let Some(line) = known_data_text(info, texts) {
                status_line(ui, Sign::Attention, &line);
            }
        }
        Err(failure) => {
            let line = texts.format("evaluate.result.failed", &[("code", &failure.code)]);
            status_line(ui, Sign::Problem, &line);
        }
    }
    ui.add_space(theme(ui).metrics().gap_s);
}

impl AreaPart<CompareArea> for EvaluatePart {
    fn forget(&mut self) {
        self.data.cancel();
        if let Some(running) = &mut self.measurement {
            running.stop();
        }
        *self = Self::default();
    }

    fn update(&mut self, area: &mut CompareArea, ctx: &mut AreaContext<'_>) {
        if let Some(running) = &mut self.measurement {
            running.update(ctx);
        }
        self.data.poll();
        let shown = ctx.state.area == Area::Compare && area.desk.shows(Subject::Runs);
        let entered = shown && !self.shown_before;
        self.shown_before = shown;
        if !area.desk.shows(Subject::Runs) {
            area.evaluate_only = None;
        }
        if entered {
            self.halted = false;
        }
        if shown {
            let runs = candidates(area);
            self.data.offer_for(runs.ready.first(), entered, ctx);
            self.start_asked(runs.ready, area, ctx);
        }
    }

    fn run_action(
        &mut self,
        action: ActionId,
        area: &mut CompareArea,
        _ctx: &mut AreaContext<'_>,
    ) -> bool {
        if action != ActionId::EvaluateRun {
            return false;
        }
        area.evaluate_only = None;
        area.desk.open();
        true
    }

    fn facts(&self, area: &CompareArea, facts: &mut ActionFacts) {
        let rows = area.table.rows().iter();
        let ready = rows.filter(|row| obstacle(row.state, row.has_checkpoint).is_none());
        facts.evaluable_runs = Some(ready.count());
    }

    fn runs_removed(&mut self, gone: &[RunId], _area: &mut CompareArea, ctx: &mut AreaContext<'_>) {
        if let Some(measured) = &mut self.measurement {
            measured.forget(gone, ctx);
        }
    }

    fn cancel_task(&mut self, task: TaskId) -> bool {
        if self.data.cancel_if(task) {
            self.halted = true;
            return true;
        }
        self.measurement
            .as_mut()
            .is_some_and(|running| running.stop_if(task))
    }

    fn is_busy(&self) -> bool {
        self.data.is_reading()
            || self
                .measurement
                .as_ref()
                .is_some_and(Measurement::is_running)
    }
}

impl ComparePart for EvaluatePart {
    fn report_ui(
        &mut self,
        ui: &mut Ui,
        area: &mut CompareArea,
        ctx: &mut AreaContext<'_>,
    ) -> bool {
        if !area.desk.shows(Subject::Runs) {
            return false;
        }
        ScrollArea::vertical()
            .id_salt("compare.evaluate")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                header(ui, &mut area.desk, ctx);
                let texts = ctx.texts;
                // How far it is and what came out stand first; the form follows.
                if let Some(running) = self.measurement.as_mut().filter(|known| known.is_running())
                {
                    running.progress_ui(ui, &area.names, texts);
                    ui.add_space(theme(ui).metrics().gap_m);
                }
                self.results_ui(ui, &area.names, texts);
                let runs = candidates(area);
                let more = area
                    .evaluate_only
                    .as_ref()
                    .is_some_and(|only| area.chosen.iter().any(|run| run != only));
                if Self::runs_ui(ui, &runs, more, &area.names, texts) {
                    area.evaluate_only = None;
                    ui.ctx().request_repaint();
                }
                if !runs.ready.is_empty() {
                    self.data.ui(ui, runs.ready.len() == 1, ctx);
                    let running = self
                        .measurement
                        .as_ref()
                        .is_some_and(Measurement::is_running);
                    if !running {
                        let label = texts.format(
                            "evaluate.start",
                            &[("count", &runs.ready.len().to_string())],
                        );
                        let ready = self.data.ready(ctx.settings.workspace.arrangement);
                        let blocked = ready.as_ref().err().copied();
                        let started = start_ui(ui, &label, blocked, None, &area.names, texts);
                        if let (true, Ok(choice)) = (started, ready) {
                            self.start(runs.ready, choice, ctx);
                        }
                    }
                }
            });
        true
    }
}
