//! Evaluating groups of runs that differ only in their seed: the mean loss of a group on
//! data its runs have not seen, how sure that mean is, and whether two groups differ.
//!
//! Every finished run of a group is evaluated on the same data. The numbers come from
//! [`summarize_seeds`] and [`compare_seed_groups`], which state an interval only where the
//! runs can carry one; where they cannot, the reason stands in its place, as it does for two
//! groups whose losses are not numbers of the same thing. How many runs and
//! how much data a number rests on always stands beside it.

use super::measure::{
    DataChoice, Measurement, Outcome, Reading, Subject, accuracy_text, amount_text, failures_ui,
    header, known_data_text, pick, start_ui, value_text,
};
use super::numbers::{percent, signed, whole};
use super::parts::ComparePart;
use super::report_view::{compare_card, failure_card};
use super::text::{outside, run_name};
use super::{CompareArea, List};
use crate::areas::part::AreaPart;
use crate::names::ListedRuns;
use crate::{AreaContext, UiTexts};
use easylabs_compare::{
    CompareError, CompareLimits, Design, LeftOutReason, LeftOutRun, SeedGroupComparison,
    SeedNoInterval, SeedNotJudged, SeedOutcome, SeedRun, SeedRunState, SeedSummary,
    compare_seed_groups, design_for_seed_groups, summarize_seeds,
};
use easylabs_egui_kit::{Sign, ViewState, message_card, page, state_view, status_line, theme};
use easylabs_ir::LossMeasure;
use easylabs_workbench::{
    Area, Core, CoreFailure, EvaluationInfo, Msg, ProjectInfo, RunId, RunState, SeedGroupId,
    SeedGroupInfo, TaskContext, TaskId, WbError,
};
use egui::{Button, Label, ScrollArea, Ui};
use std::collections::BTreeSet;
use std::sync::Arc;

/// The confidence of the intervals; the texts name it.
const CONFIDENCE: f64 = 0.95;

/// A group of the project, as far as it could be read.
#[derive(Debug)]
struct Known {
    group: SeedGroupId,
    info: Result<SeedGroupInfo, CoreFailure>,
}

/// What the evaluation of one group says.
#[derive(Debug)]
struct Summary {
    group: SeedGroupInfo,
    seeds: Result<SeedSummary, CompareError>,
}

/// What an evaluation of one group or two says.
#[derive(Debug)]
struct Findings {
    /// The first group and, if two were evaluated, the second.
    summaries: Vec<Summary>,
    /// Whether the two groups differ.
    comparison: Option<Result<SeedGroupComparison, CompareError>>,
}

/// The evaluation of groups of seeds, and its result.
#[derive(Debug, Default)]
pub(super) struct SeedGroupsPart {
    groups: Reading<Vec<Known>>,
    /// The group that is evaluated.
    first: Option<SeedGroupId>,
    /// The group it is compared with, if any.
    second: Option<SeedGroupId>,
    data: DataChoice,
    measurement: Option<Measurement>,
    /// The groups `measurement` evaluates.
    asked: Vec<SeedGroupInfo>,
    findings: Option<Findings>,
    /// Whether the evaluation of groups was shown in the last frame.
    shown_before: bool,
}

/// Reads every group of `project`. A group that cannot be read is listed with the reason
/// and keeps no other from being shown.
fn read_groups(
    core: &dyn Core,
    project: &ProjectInfo,
    task: &TaskContext,
) -> Result<Vec<Known>, CoreFailure> {
    let mut all = Vec::new();
    for group in core.seed_groups(project, task)? {
        let info = core.seed_group(project, &group, task);
        if task.is_cancelled() {
            return Err(WbError::Cancelled.into());
        }
        all.push(Known { group, info });
    }
    Ok(all)
}

/// The finished runs of `group`, in the order of its seeds.
fn finished(group: &SeedGroupInfo) -> impl Iterator<Item = &RunId> {
    let done = group.members.iter().filter(|member| member.finished);
    done.filter_map(|member| Some(&member.run.as_ref()?.run))
}

/// Where a run that is not finished stands.
fn seed_state(state: RunState) -> SeedRunState {
    match state {
        RunState::Running => SeedRunState::Running,
        RunState::Interrupted => SeedRunState::Interrupted,
        RunState::Cancelled => SeedRunState::Cancelled,
        RunState::Failed => SeedRunState::Failed,
        // A run whose files say it is finished while the core does not count it as such.
        RunState::Finished | RunState::Damaged => SeedRunState::Damaged,
    }
}

/// The runs of `group` with what is known of each after `outcomes`.
fn seed_runs(group: &SeedGroupInfo, outcomes: &[Outcome]) -> Vec<SeedRun> {
    let members = group.members.iter().map(|member| {
        let Some(run) = &member.run else {
            return SeedRun {
                seed: member.seed,
                run_id: String::new(),
                outcome: SeedOutcome::NotFinished {
                    state: SeedRunState::NotStarted,
                },
            };
        };
        let found = outcomes.iter().find(|outcome| outcome.run == run.run);
        let outcome = match found.map(|outcome| &outcome.result) {
            Some(Ok(info)) => SeedOutcome::Measured { value: info.loss },
            Some(Err(failure)) => SeedOutcome::NotMeasured {
                code: failure.code.clone(),
            },
            None => SeedOutcome::NotFinished {
                state: seed_state(run.state),
            },
        };
        SeedRun {
            seed: member.seed,
            run_id: run.run.as_str().to_owned(),
            outcome,
        }
    });
    members.collect()
}

/// What `outcomes` say about `groups`.
fn findings(groups: &[SeedGroupInfo], outcomes: &[Outcome]) -> Findings {
    let summaries: Vec<Summary> = groups
        .iter()
        .map(|group| {
            // Only the number of runs is a limit here: nothing is read from a file.
            let limits = CompareLimits {
                max_log_bytes: 0,
                max_events: 0,
                max_graph_nodes: 0,
                max_runs: group.members.len(),
                max_variants: 1,
            };
            Summary {
                group: group.clone(),
                seeds: summarize_seeds(&seed_runs(group, outcomes), CONFIDENCE, &limits),
            }
        })
        .collect();
    let comparison = if let [a, b] = summaries.as_slice()
        && let (Ok(a), Ok(b)) = (&a.seeds, &b.seeds)
    {
        // Every outcome belongs to a run of one of the two groups.
        let measures: Vec<LossMeasure> = outcomes
            .iter()
            .filter_map(|outcome| Some(outcome.result.as_ref().ok()?.measure.clone()))
            .collect();
        Some(compare_seed_groups(a, b, &measures, CONFIDENCE))
    } else {
        None
    };
    Findings {
        summaries,
        comparison,
    }
}

/// The name of `group` with what tells it apart: its graph, its steps, its finished runs.
fn group_text(group: &SeedGroupInfo, texts: &UiTexts) -> String {
    texts.format(
        "evaluate.group.about",
        &[
            ("graph", &outside(&group.graph)),
            ("steps", &whole(group.steps, texts.language())),
            ("finished", &group.finished_runs().to_string()),
            ("runs", &group.members.len().to_string()),
        ],
    )
}

impl SeedGroupsPart {
    fn read(&mut self, ctx: &AreaContext<'_>) {
        let Some(session) = ctx.state.project.as_ref() else {
            return;
        };
        let core = Arc::clone(&ctx.services.core);
        let project = session.info.clone();
        let task = ctx
            .tasks
            .spawn(Msg::new("evaluate.task.groups"), true, move |task| {
                read_groups(core.as_ref(), &project, task)
            });
        self.groups.start(task);
    }

    /// The groups that could be read.
    fn readable(&self) -> impl Iterator<Item = &SeedGroupInfo> {
        let known = self.groups.value().into_iter().flatten();
        known.filter_map(|known| known.info.as_ref().ok())
    }

    fn find(&self, group: Option<&SeedGroupId>) -> Option<&SeedGroupInfo> {
        let group = group?;
        self.readable().find(|known| known.group == *group)
    }

    /// Keeps the choice if its groups are still there; else the newest group with a
    /// finished run is chosen (the names of groups begin with their date), and none to
    /// compare it with.
    fn settle(&mut self) {
        if self.find(self.first.as_ref()).is_none() {
            let newest = self
                .readable()
                .filter(|group| group.finished_runs() > 0)
                .last()
                .or_else(|| self.readable().last())
                .map(|group| group.group.clone());
            self.first = newest;
        }
        if self.second == self.first || self.find(self.second.as_ref()).is_none() {
            self.second = None;
        }
    }

    /// The groups to evaluate: the first and, if one is chosen, the second.
    fn chosen(&self) -> Vec<SeedGroupInfo> {
        [&self.first, &self.second]
            .into_iter()
            .filter_map(|group| self.find(group.as_ref()).cloned())
            .collect()
    }

    /// The section with the choice of the groups, in every state of the list.
    fn choice_ui(&mut self, ui: &mut Ui, area: &mut CompareArea, ctx: &AreaContext<'_>) {
        let texts = ctx.texts;
        let hint = texts.text("seed_group.why_seeds");
        let explain = ctx.settings.workspace.explanations;
        let mut again = false;
        page::section(
            ui,
            "evaluate.groups",
            &texts.text("evaluate.group.title"),
            explain.then_some(hint.as_str()),
            |ui| {
                again = self.groups.waiting_ui(
                    ui,
                    texts,
                    "evaluate.group.loading",
                    "evaluate.group.failed",
                );
                let Some(all) = self.groups.value() else {
                    return;
                };
                if all.is_empty() {
                    state_view(
                        ui,
                        ViewState::Empty {
                            title: &texts.text("evaluate.group.none_title"),
                            hint: &texts.text("evaluate.group.none_hint"),
                            action: None,
                        },
                    );
                    return;
                }
                for known in all {
                    if let Err(failure) = &known.info {
                        ui.push_id(("evaluate.group", known.group.as_str()), |ui| {
                            let mut card = failure_card(failure, "evaluate.group.failed", texts);
                            let name = outside(known.group.as_str());
                            card.title = texts.format("evaluate.group.broken", &[("group", &name)]);
                            message_card(ui, &card);
                        });
                    }
                }
                if self.find(self.first.as_ref()).is_some() {
                    self.lists_ui(ui, texts);
                    self.curves_ui(ui, area, ctx);
                }
            },
        );
        if again {
            self.read(ctx);
        }
    }

    /// The lists to pick the group and the one to compare it with.
    fn lists_ui(&mut self, ui: &mut Ui, texts: &UiTexts) {
        let name = |group: &SeedGroupId| outside(group.as_str());
        let current = self.first.as_ref().map_or_else(String::new, name);
        let options = self
            .readable()
            .map(|group| (group.group.clone(), name(&group.group)));
        let first = pick(
            ui,
            "evaluate.group.first",
            &texts.text("evaluate.group.label"),
            &current,
            options,
            self.first.as_ref(),
        );
        if let Some(group) = self.find(self.first.as_ref()) {
            page::hint(ui, &group_text(group, texts));
        }
        let mut second = None;
        if self.readable().count() > 1 {
            let nothing = texts.text("evaluate.group.no_other");
            let current = self.second.as_ref().map_or_else(|| nothing.clone(), name);
            let others = self
                .readable()
                .filter(|group| Some(&group.group) != self.first.as_ref())
                .map(|group| (Some(group.group.clone()), name(&group.group)));
            second = pick(
                ui,
                "evaluate.group.second",
                &texts.text("evaluate.group.compare_with"),
                &current,
                std::iter::once((None, nothing)).chain(others),
                Some(&self.second),
            );
            if let Some(group) = self.find(self.second.as_ref()) {
                page::hint(ui, &group_text(group, texts));
            }
        }
        if let Some(group) = first {
            if self.second.as_ref() == Some(&group) {
                self.second = None;
            }
            self.first = Some(group);
        } else if let Some(group) = second {
            self.second = group;
        }
    }

    /// With two groups: the way to their loss curves, with the design of the comparison
    /// that fits their seeds.
    fn curves_ui(&self, ui: &mut Ui, area: &mut CompareArea, ctx: &AreaContext<'_>) {
        let texts = ctx.texts;
        let groups = self.chosen();
        let ([a, b], Some(session)) = (groups.as_slice(), ctx.state.project.as_ref()) else {
            return;
        };
        let listed: BTreeSet<&RunId> = area.table.rows().iter().map(|row| &row.run).collect();
        let runs: Vec<RunId> = finished(a)
            .chain(finished(b))
            .filter(|run| listed.contains(run))
            .cloned()
            .collect();
        let most = area.bounds_for(&session.info).max_selected;
        let fits = !runs.is_empty() && runs.len() <= most;
        let ready = fits && matches!(area.list, List::Ready);
        ui.add_space(theme(ui).metrics().gap_xs);
        let label = texts.text("evaluate.group.curves");
        let button = ui.add_enabled(ready, Button::new(label));
        if runs.len() > most {
            let line = texts.format("compare.table.limit", &[("count", &most.to_string())]);
            status_line(ui, Sign::Hint, &line);
        }
        if button.clicked() {
            let seeds = |group: &SeedGroupInfo| -> BTreeSet<u64> {
                group.members.iter().map(|member| member.seed).collect()
            };
            area.settings.design = design_for_seed_groups(&seeds(a), &seeds(b));
            area.chosen = runs;
            area.own_choice = true;
            area.load_stopped = None;
            area.prepare_stopped = None;
            area.desk.close();
        }
    }

    /// The sections with what came out, group by group, and how two groups differ. The runs
    /// are called as `names` has them.
    fn results_ui(&self, ui: &mut Ui, names: &ListedRuns, ctx: &AreaContext<'_>) {
        let texts = ctx.texts;
        let Some(measured) = &self.measurement else {
            return;
        };
        if measured.was_stopped() {
            status_line(ui, Sign::Hint, &texts.text("evaluate.group.stopped"));
            return;
        }
        let Some(findings) = &self.findings else {
            return;
        };
        let data = measured.data_text(texts);
        for summary in &findings.summaries {
            let name = outside(summary.group.group.as_str());
            let title = texts.format("evaluate.group.result", &[("group", &name)]);
            page::section(
                ui,
                ("evaluate.group.result", summary.group.group.as_str()),
                &title,
                Some(data.as_str()),
                |ui| match &summary.seeds {
                    Ok(seeds) => {
                        summary_ui(ui, summary, seeds, measured.outcomes(), names, ctx);
                    }
                    Err(error) => {
                        let title = texts.text("evaluate.result.failed_title");
                        message_card(ui, &compare_card(error, title, texts));
                    }
                },
            );
        }
        failures_ui(ui, measured.outcomes(), texts);
        if let ([a, b], Some(comparison)) = (findings.summaries.as_slice(), &findings.comparison) {
            page::section(
                ui,
                "evaluate.pair",
                &texts.text("evaluate.pair.title"),
                Some(data.as_str()),
                |ui| match comparison {
                    Ok(comparison) => pair_ui(ui, &a.group, &b.group, comparison, texts),
                    Err(error) => {
                        let title = texts.text("evaluate.result.failed_title");
                        message_card(ui, &compare_card(error, title, texts));
                    }
                },
            );
        }
    }
}

/// What the runs of one group say together: the mean with its interval or why there is
/// none, how many runs and how much data that rests on, and the runs not counted.
fn summary_ui(
    ui: &mut Ui,
    summary: &Summary,
    seeds: &SeedSummary,
    outcomes: &[Outcome],
    names: &ListedRuns,
    ctx: &AreaContext<'_>,
) {
    let texts = ctx.texts;
    let explain = ctx.settings.workspace.explanations;
    let fact = |ui: &mut Ui, key: &str, value: &str| page::fact(ui, &texts.text(key), value, false);
    if let Some(mean) = seeds.mean {
        let mean = value_text(mean, texts);
        match seeds.half_width() {
            Some(half) => {
                let text = format!("{mean} ± {}", value_text(half, texts));
                fact(ui, "evaluate.group.mean_interval", &text);
            }
            None => fact(ui, "evaluate.group.mean", &mean),
        }
    }
    let counted = texts.format(
        "evaluate.group.counted",
        &[
            ("counted", &seeds.counted.len().to_string()),
            ("runs", &seeds.runs.to_string()),
        ],
    );
    fact(ui, "evaluate.group.rests_on", &counted);
    let measured: Vec<(&RunId, &EvaluationInfo)> = finished(&summary.group)
        .filter_map(|run| {
            let outcome = outcomes.iter().find(|outcome| outcome.run == *run)?;
            Some((run, outcome.result.as_ref().ok()?))
        })
        .collect();
    // Every run of a group reads the data in the same way, so the amount is the same.
    if let Some((_, info)) = measured.first() {
        page::hint(ui, &amount_text(info, texts));
    }
    match seeds.no_interval {
        None if explain => page::hint(ui, &texts.text("seed_group.plus_minus")),
        None => {}
        Some(reason) => {
            status_line(ui, Sign::Hint, &no_interval_text(reason, texts));
        }
    }
    if let Some(spread) = seeds.std_dev {
        fact(ui, "evaluate.group.spread", &value_text(spread, texts));
        if explain {
            page::hint(ui, &texts.text("seed_group.spread"));
        }
    }
    if let (Some(low), Some(high)) = (seeds.min, seeds.max) {
        let range = texts.format(
            "evaluate.group.range_value",
            &[
                ("low", &value_text(low, texts)),
                ("high", &value_text(high, texts)),
            ],
        );
        fact(ui, "evaluate.group.range", &range);
    }
    for run in &seeds.left_out {
        let line = texts.format(
            "seed_group.not_counted",
            &[
                ("seed", &run.seed.to_string()),
                ("reason", &left_out_text(run, texts)),
            ],
        );
        status_line(ui, Sign::Attention, &line);
    }
    if !seeds.is_complete() && !seeds.counted.is_empty() {
        page::hint(ui, &texts.text("seed_group.incomplete"));
    }
    // The runs of a group begin alike and learn from the same data.
    let mut known = measured
        .iter()
        .filter_map(|(_, info)| known_data_text(info, texts));
    if let Some(line) = known.next() {
        status_line(ui, Sign::Attention, &line);
    }
    if !measured.is_empty() {
        page::fold(
            ui,
            "evaluate.group.each",
            &texts.text("evaluate.group.each"),
            false,
            |ui| {
                for (run, info) in &measured {
                    let loss = value_text(info.loss, texts);
                    let mut line = texts.format("evaluate.result.loss", &[("loss", &loss)]);
                    if let Some(accuracy) = accuracy_text(info, texts) {
                        line = format!("{line} {accuracy}");
                    }
                    let name = run_name(run.as_str(), names, texts);
                    page::fact(ui, &name, &line, false);
                }
            },
        );
    }
}

/// Why the mean of a group has no interval.
fn no_interval_text(reason: SeedNoInterval, texts: &UiTexts) -> String {
    match reason {
        SeedNoInterval::NoRuns => texts.text("seed_group.no_runs"),
        SeedNoInterval::SingleRun => texts.text("seed_group.single_run"),
        SeedNoInterval::TooFewRuns { counted, needed } => texts.format(
            "seed_group.too_few_runs",
            &[
                ("counted", &counted.to_string()),
                ("needed", &needed.to_string()),
            ],
        ),
        SeedNoInterval::NoSpread => texts.text("seed_group.no_spread"),
    }
}

/// Why a run of a group is not counted.
fn left_out_text(run: &LeftOutRun, texts: &UiTexts) -> String {
    match &run.reason {
        LeftOutReason::NotFinished { state } => texts.text(match state {
            SeedRunState::NotStarted => "evaluate.left_out.not_started",
            SeedRunState::Running => "evaluate.left_out.running",
            SeedRunState::Interrupted => "evaluate.left_out.interrupted",
            SeedRunState::Cancelled => "evaluate.left_out.cancelled",
            SeedRunState::Failed => "evaluate.left_out.failed",
            SeedRunState::Damaged => "evaluate.left_out.damaged",
        }),
        LeftOutReason::NotMeasured { code } => {
            texts.format("evaluate.left_out.not_measured", &[("code", code)])
        }
        LeftOutReason::NotFinite { .. } => texts.text("evaluate.left_out.not_finite"),
    }
}

/// Whether two groups differ, by how much, and how that was judged.
fn pair_ui(
    ui: &mut Ui,
    a: &SeedGroupInfo,
    b: &SeedGroupInfo,
    comparison: &SeedGroupComparison,
    texts: &UiTexts,
) {
    let language = texts.language();
    let (first, second) = (outside(a.group.as_str()), outside(b.group.as_str()));
    if a.steps != b.steps {
        let line = texts.format(
            "evaluate.pair.other_steps",
            &[
                ("a_steps", &whole(a.steps, language)),
                ("b_steps", &whole(b.steps, language)),
            ],
        );
        status_line(ui, Sign::Attention, &line);
    }
    if let Some(found) = &comparison.difference {
        let change = |value: f64| signed(value, language).unwrap_or_default();
        let lower = if found.difference < 0.0 {
            &second
        } else {
            &first
        };
        match comparison.differ {
            Some(true) => {
                let line = texts.format("evaluate.pair.differ", &[("group", lower)]);
                status_line(ui, Sign::Done, &line);
            }
            Some(false) => {
                status_line(ui, Sign::Hint, &texts.text("evaluate.pair.no_difference"));
            }
            None => {}
        }
        let line = texts.format(
            "evaluate.pair.interval",
            &[
                ("a", &first),
                ("b", &second),
                ("difference", &change(found.difference)),
                ("confidence", &percent(found.confidence, language)),
                ("low", &change(found.interval.low)),
                ("high", &change(found.interval.high)),
            ],
        );
        ui.add(Label::new(line).wrap());
        let design = if comparison.design == Design::PairedBySeed {
            "evaluate.pair.paired"
        } else {
            "evaluate.pair.independent"
        };
        page::hint(ui, &texts.text(design));
    }
    if let Some(reason) = comparison.not_judged {
        let line = match reason {
            SeedNotJudged::PairsAndLoss => texts.text("evaluate.pair.pairs_and_loss"),
            SeedNotJudged::DifferentLoss => texts.text("evaluate.pair.different_loss"),
            SeedNotJudged::DifferentData => texts.text("evaluate.pair.different_data"),
            SeedNotJudged::Incomplete => texts.text("evaluate.pair.incomplete"),
            SeedNotJudged::PartlySharedSeeds => texts.text("evaluate.pair.partly_shared"),
            SeedNotJudged::TooFewRuns { counted, needed } => texts.format(
                "evaluate.pair.too_few_runs",
                &[
                    ("counted", &counted.to_string()),
                    ("needed", &needed.to_string()),
                ],
            ),
            SeedNotJudged::NoSpread => texts.text("evaluate.pair.no_spread"),
            SeedNotJudged::AtTheBorder => texts.text("evaluate.pair.at_the_border"),
        };
        status_line(ui, Sign::Hint, &line);
    }
}

impl AreaPart<CompareArea> for SeedGroupsPart {
    fn forget(&mut self) {
        self.groups.cancel();
        self.data.cancel();
        if let Some(running) = &mut self.measurement {
            running.stop();
        }
        *self = Self::default();
    }

    fn update(&mut self, area: &mut CompareArea, ctx: &mut AreaContext<'_>) {
        if let Some(running) = &mut self.measurement
            && running.update(ctx)
            && !running.was_stopped()
        {
            self.findings = Some(findings(&self.asked, running.outcomes()));
        }
        if self.groups.poll() {
            self.settle();
        }
        self.data.poll();
        let shown = ctx.state.area == Area::Compare && area.desk.shows(Subject::Groups);
        let entered = shown && !self.shown_before;
        self.shown_before = shown;
        if entered {
            self.read(ctx);
        }
        if shown {
            let run = self
                .find(self.first.as_ref())
                .and_then(|group| finished(group).next().cloned());
            self.data.offer_for(run.as_ref(), entered, ctx);
        }
    }

    fn runs_removed(&mut self, gone: &[RunId], _area: &mut CompareArea, ctx: &mut AreaContext<'_>) {
        let loses_one = |group: &SeedGroupInfo| {
            let members = group.members.iter();
            let mut runs = members.filter_map(|member| member.run.as_ref());
            runs.any(|run| gone.contains(&run.run))
        };
        if self.asked.iter().any(loses_one) {
            // What came out for the group rests on runs that are no longer all there.
            if let Some(mut measured) = self.measurement.take() {
                measured.stop();
            }
            self.asked.clear();
            self.findings = None;
        }
        // Whoever comes here later reads the groups then.
        if self.shown_before {
            self.read(ctx);
        }
    }

    fn cancel_task(&mut self, task: TaskId) -> bool {
        self.groups.cancel_if(task)
            || self.data.cancel_if(task)
            || self
                .measurement
                .as_mut()
                .is_some_and(|running| running.stop_if(task))
    }

    fn is_busy(&self) -> bool {
        self.groups.is_running()
            || self.data.is_reading()
            || self
                .measurement
                .as_ref()
                .is_some_and(Measurement::is_running)
    }
}

impl ComparePart for SeedGroupsPart {
    fn report_ui(
        &mut self,
        ui: &mut Ui,
        area: &mut CompareArea,
        ctx: &mut AreaContext<'_>,
    ) -> bool {
        if !area.desk.shows(Subject::Groups) {
            return false;
        }
        ScrollArea::vertical()
            .id_salt("compare.evaluate.groups")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                header(ui, &mut area.desk, ctx);
                let texts = ctx.texts;
                self.choice_ui(ui, area, ctx);
                let groups = self.chosen();
                if !groups.is_empty() {
                    let runs: Vec<RunId> = groups.iter().flat_map(finished).cloned().collect();
                    let label = texts.format(
                        "evaluate.start_groups",
                        &[("count", &runs.len().to_string())],
                    );
                    let ready = if runs.is_empty() {
                        Err("evaluate.blocked.none_finished")
                    } else {
                        self.data.ui(ui, false, ctx);
                        self.data.ready(ctx.settings.workspace.arrangement)
                    };
                    let blocked = ready.as_ref().err().copied();
                    let running = self.measurement.as_mut();
                    let started = start_ui(ui, &label, blocked, running, &area.names, texts);
                    if let (true, Ok(choice)) = (started, ready) {
                        self.findings = None;
                        self.asked = groups;
                        self.measurement = Some(Measurement::start(runs, choice, ctx));
                    }
                }
                self.results_ui(ui, &area.names, ctx);
            });
        true
    }
}
