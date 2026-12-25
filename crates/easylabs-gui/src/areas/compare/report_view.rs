//! The pane with the differences: how far the chosen runs can be compared, the verdict of
//! the statistics, the key figures of each run, and what the runs were made from side by
//! side.
//!
//! No variant is called better unless the runs are on the same footing, the interval of
//! the difference lies on one side of zero, and the difference is larger than the spread
//! between the seeds of either variant ([`reading`]). "Not established" is a neutral
//! statement with the observed difference next to it, never a failure and never a winner.

use super::analysis::{
    AnalysisSettings, Finding, Group, Level, Missing, Prepared, Reading, RunFigures, Verdict,
    reading,
};
use super::curve::RawPoint;
use super::curves_view::problem_text;
use super::data::{GraphSource, Loaded, RunGraph};
use super::diffs::{DiffRow, GraphChanges, Label as RowLabel, Section, Value};
use super::lacking::{Lacking, Start};
use super::numbers::{
    Cut, NonFinite, decimals_of, decimals_showing, fixed, full, number, percent, set_apart, signed,
    whole,
};
use super::table_view::status_key;
use super::text::{outside, run_in_sentence, run_name, short_hash};
use super::{Figure, ViewSettings};
use crate::areas::block_names::{BlockNames, shown_id};
use crate::names::ListedRuns;
use crate::{AreaContext, UiTexts};
use easylabs_compare::{
    BlockReason, Caveat, CompareError, Comparison, Correction, Design, Estimate, GroupStats,
    Judgement, NotEstablishedReason, PairNumbers, PairVerdict, ReportOptions, Results, ScoreKind,
};
use easylabs_egui_kit::{
    ActionButton, CardContent, Severity, Sign, a11y, message_card, page, status_line, theme,
};
use easylabs_ir::{BlockId, LoraTarget, ParamValue, PortRef};
use easylabs_theme::Role;
use easylabs_workbench::{Arrangement, CoreFailure, RunId};
use egui::accesskit::Role as A11yRole;
use egui::{DragValue, Grid, Label, RichText, ScrollArea, Ui, vec2};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

/// How far the runs can be compared, in a few words.
pub fn level_text(level: Level, texts: &UiTexts) -> String {
    texts.text(match level {
        Level::Comparable => "compare.level.comparable",
        Level::Limited => "compare.level.limited",
        Level::NotComparable => "compare.level.not_comparable",
    })
}

/// A message card for a failure of the core, with the title `title_key`.
pub fn failure_card(failure: &CoreFailure, title_key: &str, texts: &UiTexts) -> CardContent {
    let general = texts.general();
    let plain = general
        .error_placeholders(&failure.code)
        .is_some_and(|names| names.is_empty());
    let (what, why, fix) = if plain {
        let explanation = general.explain(&failure.code, &[]);
        (explanation.what, explanation.why, explanation.fix)
    } else {
        (
            texts.text("compare.failure.what"),
            String::new(),
            texts.text("compare.failure.fix"),
        )
    };
    CardContent {
        severity: Severity::Error,
        title: texts.text(title_key),
        what,
        why,
        fix,
        code: failure.code.clone(),
        technical: outside(&failure.message),
        actions: Vec::new(),
    }
}

/// A message card for an error of the comparison, explained with its fields.
pub fn compare_card(error: &CompareError, title: String, texts: &UiTexts) -> CardContent {
    let fields: Vec<(&str, String)> = error
        .fields()
        .into_iter()
        .map(|(name, value)| (name, outside(&value)))
        .collect();
    let borrowed: Vec<(&str, &str)> = fields
        .iter()
        .map(|(name, value)| (*name, value.as_str()))
        .collect();
    let explanation = texts.general().explain(error.code(), &borrowed);
    CardContent {
        severity: Severity::Warning,
        title,
        what: explanation.what,
        why: explanation.why,
        fix: explanation.fix,
        code: error.code().to_owned(),
        technical: outside(&error.to_string()),
        actions: Vec::new(),
    }
}

/// What the person asked for in the pane.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Act {
    /// To check the runs on data they have not seen.
    Check,
    /// To get the runs that the first variant of [`Prepared::lacking`] lacks.
    GetLacking,
}

/// What the pane has to know besides the runs.
#[derive(Debug, Clone, Copy)]
pub struct Shown<'a> {
    /// What the runs are called.
    pub names: &'a ListedRuns,
    /// Whether what is shown is older than the settings now asked for.
    pub stale: bool,
    /// Whether the button of the result takes the keyboard focus, for somebody who comes
    /// back from the check.
    pub focus: bool,
    /// Whether the runs a verdict lacks can be started now.
    pub start: Start,
}

/// Draws the pane: the result in one sentence, what is different, and behind a fold how sure
/// it is, open in the expert view. Returns what the person asked for.
pub fn ui(
    ui: &mut Ui,
    ctx: &mut AreaContext<'_>,
    prepared: &Prepared,
    loaded: &[Option<Arc<Loaded>>],
    settings: &mut AnalysisSettings,
    view: &mut ViewSettings,
    shown: Shown<'_>,
) -> Option<Act> {
    let Shown {
        names,
        stale,
        focus,
        start,
    } = shown;
    let texts = ctx.texts;
    let expert = ctx.settings.workspace.arrangement == Arrangement::Expert;
    let explain = ctx.settings.workspace.explanations;
    let several = prepared.order.len() > 1;
    let ctx = &*ctx;
    ScrollArea::vertical()
        .id_salt("compare.report")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            if stale {
                status_line(ui, Sign::Hint, &texts.text("compare.updating"));
            }
            load_failures(ui, ctx, names, loaded);
            let act = result(ui, ctx, names, prepared, focus, start);
            if several {
                differences_section(ui, ctx, names, prepared, loaded, view);
            }
            page::fold(
                ui,
                "compare.report.details",
                &texts.text("compare.result.details"),
                expert,
                |ui| {
                    if let Some(rule) = rule(prepared, texts) {
                        ui.add(Label::new(rule).wrap());
                        ui.add_space(theme(ui).metrics().gap_s);
                    }
                    if several {
                        page::section(
                            ui,
                            "level",
                            &texts.text("compare.level.title"),
                            None,
                            |ui| comparability(ui, ctx, names, prepared),
                        );
                        let variants_hint = texts.text("compare.variants.explain");
                        page::section(
                            ui,
                            "variants",
                            &texts.text("compare.variants.title"),
                            explain.then_some(variants_hint.as_str()),
                            |ui| variants(ui, ctx, names, prepared),
                        );
                        let verdict_hint = texts.text("compare.verdict.explain");
                        page::section(
                            ui,
                            "verdict",
                            &texts.text("compare.verdict.title"),
                            explain.then_some(verdict_hint.as_str()),
                            |ui| verdict(ui, ctx, names, prepared, settings),
                        );
                    }
                    let figures_hint = texts.text("compare.figures.explain");
                    page::section(
                        ui,
                        "figures",
                        &texts.text("compare.figures.title"),
                        explain.then_some(figures_hint.as_str()),
                        |ui| figures(ui, ctx, names, prepared, view),
                    );
                    // With one run there is nothing to set apart at first sight.
                    if !several {
                        differences_section(ui, ctx, names, prepared, loaded, view);
                    }
                },
            );
            act
        })
        .inner
}

/// The rule the variants were judged by, in one sentence, with the numbers it went by; `None`
/// where no variant was judged.
fn rule(prepared: &Prepared, texts: &UiTexts) -> Option<String> {
    let Verdict::Done(comparison) = &prepared.verdict else {
        return None;
    };
    let results = comparison.results.as_ref()?;
    let needed = comparison.options.min_runs_per_variant.to_string();
    let confidence = percent(results.adjusted_confidence, texts.language());
    Some(texts.format(
        "compare.verdict.rule",
        &[("needed", &needed), ("confidence", &confidence)],
    ))
}

/// The section with the settings side by side.
fn differences_section(
    ui: &mut Ui,
    ctx: &AreaContext<'_>,
    names: &ListedRuns,
    prepared: &Prepared,
    loaded: &[Option<Arc<Loaded>>],
    view: &mut ViewSettings,
) {
    let texts = ctx.texts;
    let hint = texts.text("compare.diff.explain");
    let explain = ctx.settings.workspace.explanations;
    page::section(
        ui,
        "differences",
        &texts.text("compare.diff.title"),
        explain.then_some(hint.as_str()),
        |ui| differences(ui, ctx, names, prepared, loaded, view),
    );
}

/// What the result card says above its button.
struct Answer {
    /// The result in one sentence.
    headline: String,
    /// Why, and what limits it: with a sign where it states something.
    lines: Vec<(Option<Sign>, String)>,
    /// One row per variant, with the numbers the result rests on.
    table: Option<(Vec<String>, Vec<TableRow>)>,
    /// Whether it says anything about losses, which are training losses.
    on_training_data: bool,
    /// Which runs the button starts that gets what a verdict lacks, where more runs lead to one.
    lacking: Option<String>,
}

/// The result of the comparison in one sentence, with what it rests on, and what can be done
/// next: getting the runs that are missing, if more of them lead to a verdict, and checking the
/// runs on data they have not seen. While a run is computed there is nothing to start: `start` says
/// so, and what comes next is to wait. Returns what the person asked for.
fn result(
    ui: &mut Ui,
    ctx: &AreaContext<'_>,
    names: &ListedRuns,
    prepared: &Prepared,
    focus: bool,
    start: Start,
) -> Option<Act> {
    let texts = ctx.texts;
    let answer = answer(prepared, names, ctx);
    page::section(ui, "result", &answer.headline, None, |ui| {
        for (sign, line) in &answer.lines {
            match sign {
                Some(sign) => {
                    status_line(ui, *sign, line);
                }
                None => {
                    ui.add(Label::new(line.as_str()).wrap());
                }
            }
        }
        if let Some((header, rows)) = &answer.table {
            ui.add_space(theme(ui).metrics().gap_s);
            fitting_table(ui, "compare.result.grid", header, rows);
        }
        if answer.on_training_data {
            page::hint(ui, &texts.text("compare.result.training"));
        }
        ui.add_space(theme(ui).metrics().gap_s);
        let mut act = None;
        page::button_row(ui, |ui| {
            let mut check = ActionButton::new(&texts.text("compare.result.check"));
            if answer.lacking.is_some() {
                let get = ActionButton::new(&texts.text("compare.missing.start")).primary();
                if ui.add_enabled(start == Start::Free, get).clicked() {
                    act = Some(Act::GetLacking);
                }
            } else {
                check = check.primary();
            }
            let check = ui.add(check);
            if focus {
                check.request_focus();
                check.scroll_to_me(None);
            }
            if check.clicked() {
                act = Some(Act::Check);
            }
        });
        if let Some(line) = &answer.lacking {
            match start.reason() {
                Some(reason) => {
                    status_line(ui, Sign::Hint, &texts.text(reason));
                }
                None => page::hint(ui, line),
            }
        }
        act
    })
}

/// Which runs start first, of those `lacking` names, and what comes after them; `variants` has
/// what the variants are called.
fn lacking_line(
    lacking: &[Lacking],
    variants: &BTreeMap<String, String>,
    texts: &UiTexts,
) -> Option<String> {
    let (first, rest) = lacking.split_first()?;
    let name = |variant: &Lacking| variants.get(&variant.label).cloned().unwrap_or_default();
    let seeds: Vec<String> = first.seeds.iter().map(u64::to_string).collect();
    let key = match seeds.len() {
        1 => "compare.missing.once",
        _ => "compare.missing.times",
    };
    let runs = texts.format(
        key,
        &[
            ("name", &name(first)),
            ("count", &seeds.len().to_string()),
            ("seeds", &seeds.join(", ")),
        ],
    );
    let then = match rest {
        [] => return Some(runs),
        [next] => texts.format("compare.missing.then", &[("name", &name(next))]),
        _ => texts.text("compare.missing.then_others"),
    };
    Some(format!("{runs} {then}"))
}

/// What the runs say: the first case that fits.
fn answer(prepared: &Prepared, names: &ListedRuns, ctx: &AreaContext<'_>) -> Answer {
    let texts = ctx.texts;
    let mut answer = Answer {
        headline: String::new(),
        lines: Vec::new(),
        table: None,
        on_training_data: false,
        lacking: None,
    };
    if prepared.order.len() < 2 {
        one_run(&mut answer, prepared, ctx);
    } else if prepared.level() == Level::NotComparable {
        answer.headline = texts.text("compare.level.not_comparable");
        let findings = prepared.findings.iter();
        for finding in findings.filter(|finding| finding.level() == Level::NotComparable) {
            let line = finding_text(finding, names, ctx);
            answer.lines.push((Some(Sign::Attention), line));
        }
    } else {
        match &prepared.verdict {
            Verdict::OneVariant => repeats(&mut answer, prepared, names, ctx),
            Verdict::Done(comparison) if comparison.results.is_none() => {
                answer.headline = texts.text("compare.level.not_comparable");
                for blocker in &comparison.blockers {
                    let line = blocker_text(
                        &blocker.reason,
                        &blocker.a,
                        blocker.b.as_deref(),
                        names,
                        ctx,
                    );
                    answer.lines.push((Some(Sign::Attention), line));
                }
            }
            Verdict::Done(comparison) => judged(&mut answer, prepared, comparison, names, ctx),
            Verdict::TooFewRuns | Verdict::Unavailable(_) | Verdict::Failed(_) => {
                answer.headline = texts.text("compare.result.no_verdict");
                let details = texts.text("compare.result.details");
                let line = texts.format("compare.result.no_verdict_why", &[("details", &details)]);
                answer.lines.push((None, line));
            }
        }
    }
    answer
}

/// The answer for a single run: whether its loss went down.
fn one_run(answer: &mut Answer, prepared: &Prepared, ctx: &AreaContext<'_>) {
    let texts = ctx.texts;
    let figures = prepared
        .order
        .first()
        .and_then(|run| prepared.figures.get(run));
    answer.headline = match figures.and_then(|found| found.first.zip(found.last)) {
        Some((first, last))
            if first.value.is_finite() && last.value.is_finite() && last.value < first.value =>
        {
            texts.format(
                "compare.result.one_down",
                &[
                    ("first", &value_words(first.value, ctx)),
                    ("last", &value_words(last.value, ctx)),
                ],
            )
        }
        Some(_) => texts.text("compare.result.one_not_down"),
        None => texts.text("compare.one_run.title"),
    };
    answer
        .lines
        .push((None, texts.text("compare.result.one_why")));
    answer
        .lines
        .push((None, texts.text("compare.one_run.hint")));
    answer.on_training_data = true;
}

/// The answer for repeats of one variant: how much chance alone changes. Only finished runs of
/// different seeds show that: a run that stopped before its end was read at another step, and one
/// with the seed of another is that one once more.
fn repeats(answer: &mut Answer, prepared: &Prepared, names: &ListedRuns, ctx: &AreaContext<'_>) {
    let texts = ctx.texts;
    let count = prepared.order.len().to_string();
    answer.headline = texts.format("compare.result.repeats", &[("count", &count)]);
    let (finished, open): (Vec<&RunId>, Vec<&RunId>) = prepared
        .order
        .iter()
        .partition(|run| prepared.is_finished(run));
    let seeds: BTreeSet<u64> = finished
        .iter()
        .filter_map(|run| Some(prepared.figures.get(*run)?.seed))
        .collect();
    let lasts: Vec<f64> = finished
        .iter()
        .filter(|_| seeds.len() > 1)
        .filter_map(|run| prepared.figures.get(*run)?.last)
        .map(|point| point.value)
        .filter(|value| value.is_finite())
        .collect();
    if finished.len() > 1 && seeds.len() == 1 {
        let line = texts.text("compare.result.repeats_one_seed");
        answer.lines.push((None, line));
    }
    let low = lasts.iter().copied().reduce(f64::min);
    let high = lasts.iter().copied().reduce(f64::max);
    if let Some((low, high)) = low.zip(high) {
        let decimals = decimals_of([low, high]).max(decimals_showing(high - low));
        let line = texts.format(
            "compare.result.repeats_why",
            &[
                ("low", &column_words(low, decimals, ctx)),
                ("high", &column_words(high, decimals, ctx)),
            ],
        );
        answer.lines.push((None, line));
    }
    if !open.is_empty() {
        let runs = called(open, names, texts).join(", ");
        let line = texts.format("compare.result.repeats_open", &[("runs", &runs)]);
        answer.lines.push((Some(Sign::Attention), line));
    }
    answer
        .lines
        .push((None, texts.text("compare.result.repeats_next")));
    answer.on_training_data = true;
}

/// The answer of the statistics, with the numbers of each variant.
fn judged(
    answer: &mut Answer,
    prepared: &Prepared,
    comparison: &Comparison,
    names: &ListedRuns,
    ctx: &AreaContext<'_>,
) {
    let texts = ctx.texts;
    let Some(results) = &comparison.results else {
        return;
    };
    let variants = variant_names(prepared, names, ctx);
    let name_of = |label: &str| variants.get(label).cloned().unwrap_or_default();
    let readings: Vec<(&PairVerdict, Reading)> = results
        .verdicts
        .iter()
        .map(|pair| (pair, reading(pair, comparison, prepared.level())))
        .collect();
    let too_few = readings.iter().find_map(|(_, read)| match read {
        Reading::NotEstablished(NotEstablishedReason::TooFewRuns { needed }) => Some(*needed),
        _ => None,
    });
    let few_runs = |needed: usize| {
        texts.format(
            "compare.result.few_runs",
            &[("needed", &needed.to_string())],
        )
    };
    let not_established = |reason: &NotEstablishedReason| {
        format!(
            "{} {}",
            texts.text("compare.reading.not_established"),
            reason_text(reason, names, texts)
        )
    };
    // Two runs of a variant with the same seed keep it from a verdict, however many come.
    let repeated = readings.iter().any(|(_, read)| {
        matches!(
            read,
            Reading::NotEstablished(NotEstablishedReason::RepeatedSeeds { .. })
        )
    });
    let more_runs_help = |reason: &NotEstablishedReason| {
        !repeated
            && matches!(
                reason,
                NotEstablishedReason::TooFewRuns { .. }
                    | NotEstablishedReason::TooFewPairs { .. }
                    | NotEstablishedReason::DesignNotStated { .. }
            )
    };
    let mut wants_runs = false;
    let mut lowest_first = false;
    let (headline, sign, line) = if let [(pair, read)] = readings.as_slice() {
        match read {
            Reading::Better { better } => {
                lowest_first = true;
                (
                    texts.format("compare.result.better", &[("name", &name_of(better))]),
                    Sign::Done,
                    better_why(comparison, &[*pair], texts),
                )
            }
            Reading::WithinSpread { .. } | Reading::NoDifferenceShown | Reading::NoFooting => (
                texts.text("compare.result.no_difference"),
                Sign::Hint,
                texts.text("compare.result.no_difference_why"),
            ),
            Reading::NotEstablished(reason) => {
                wants_runs = more_runs_help(reason);
                let line = match too_few {
                    Some(needed) => few_runs(needed),
                    None => not_established(reason),
                };
                (texts.text("compare.result.open"), Sign::Hint, line)
            }
        }
    } else {
        // The variant that does better than every other one, with the pairs that say so.
        let best = prepared.groups.iter().find_map(|group| {
            let mine: Vec<&(&PairVerdict, Reading)> = readings
                .iter()
                .filter(|(pair, _)| pair.a == group.label || pair.b == group.label)
                .collect();
            let wins = |read: &Reading| matches!(read, Reading::Better { better } if *better == group.label);
            let won = !mine.is_empty() && mine.iter().all(|(_, read)| wins(read));
            won.then(|| {
                let pairs: Vec<&PairVerdict> = mine.iter().map(|(pair, _)| *pair).collect();
                (group, pairs)
            })
        });
        let undecided = readings.iter().find_map(|(_, read)| match read {
            Reading::NotEstablished(reason) => Some(reason),
            _ => None,
        });
        match (best, too_few, undecided) {
            (Some((group, pairs)), ..) => {
                lowest_first = true;
                (
                    texts.format("compare.result.best", &[("name", &name_of(&group.label))]),
                    Sign::Done,
                    better_why(comparison, &pairs, texts),
                )
            }
            (None, Some(needed), _) => {
                wants_runs = !repeated;
                (
                    texts.text("compare.result.open"),
                    Sign::Hint,
                    few_runs(needed),
                )
            }
            (None, None, Some(reason)) => {
                wants_runs = more_runs_help(reason);
                (
                    texts.text("compare.result.open"),
                    Sign::Hint,
                    not_established(reason),
                )
            }
            (None, None, None) => (
                texts.text("compare.result.no_difference"),
                Sign::Hint,
                texts.text("compare.result.no_difference_why"),
            ),
        }
    };
    answer.headline = headline;
    answer.lines.push((Some(sign), line));
    if repeated {
        // What helps here is not another run, but one less.
        let runs = called(&prepared.repeated(), names, texts).join(", ");
        let line = texts.format("compare.result.repeated", &[("runs", &runs)]);
        answer.lines.push((None, line));
    }
    if wants_runs && prepared.lacking_fit {
        answer.lacking = lacking_line(&prepared.lacking, &variants, texts);
    } else if wants_runs && too_few.is_some() {
        let count = prepared.groups.len().to_string();
        let line = texts.format("compare.missing.too_many", &[("count", &count)]);
        answer.lines.push((None, line));
    }
    // What limits the comparison, but for single runs, which the line above says.
    for finding in &prepared.findings {
        if finding.level() == Level::Limited && *finding != Finding::SingleRuns {
            let line = finding_text(finding, names, ctx);
            answer.lines.push((Some(Sign::Attention), line));
        }
    }
    answer.table = Some(variant_table(
        comparison,
        results,
        lowest_first,
        &variants,
        ctx,
    ));
    answer.on_training_data = true;
}

/// Why a variant is called better, from the `pairs` it won: that the gap is larger than chance,
/// and by how much, in the numbers the verdict was given on ([`Comparison::numbers`]). Of the
/// gaps of several pairs the smallest one is said.
fn better_why(comparison: &Comparison, pairs: &[&PairVerdict], texts: &UiTexts) -> String {
    let (why, cut) = match pairs {
        [_] => ("compare.result.better_why", Cut::Nearest),
        _ => ("compare.result.best_why", Cut::Down),
    };
    let why = texts.text(why);
    let numbers: Vec<PairNumbers> = pairs.iter().map(|pair| comparison.numbers(pair)).collect();
    let Some(gap) = numbers.iter().map(|numbers| numbers.gap).reduce(f64::min) else {
        return why;
    };
    let range = numbers.iter().filter_map(|numbers| numbers.within);
    let spread = numbers.iter().filter_map(|numbers| numbers.spread);
    // The gap over the pairs is not the one between the means of the table, once a run has no
    // partner.
    let in_pairs = pairs
        .iter()
        .any(|pair| pair.paired_means.is_some() && pair.left_out > 0);
    // `None` where `chance` is not the smaller one, or the digits do not show it.
    let told = |key: &str, name: &str, chance: Option<f64>| {
        let (mut gap, chance) = set_apart((gap, cut), (chance?, Cut::Up), texts.language())?;
        if cut == Cut::Down {
            gap = texts.format("compare.result.at_least", &[("gap", &gap)]);
        }
        if in_pairs {
            gap = texts.format("compare.result.in_pairs", &[("gap", &gap)]);
        }
        Some(texts.format(key, &[("gap", &gap), (name, &chance)]))
    };
    // How far two runs lie apart is what a person sees in the table. The rule goes by the spread:
    // of many runs two can lie further apart than a gap that is sure.
    let numbers = told("compare.result.by_range", "range", range.reduce(f64::max)).or_else(|| {
        told(
            "compare.result.by_spread",
            "spread",
            spread.reduce(f64::max),
        )
    });
    match numbers {
        Some(numbers) => format!("{why} {numbers}"),
        None => why,
    }
}

/// The table of the variants: for each the mean of its runs, the lowest and the highest of them
/// and how many there are, as the statistics have them. The lowest mean stands first if
/// `lowest_first`; `names` has what the variants are called, by their letters.
fn variant_table(
    comparison: &Comparison,
    results: &Results,
    lowest_first: bool,
    names: &BTreeMap<String, String>,
    ctx: &AreaContext<'_>,
) -> (Vec<String>, Vec<TableRow>) {
    let texts = ctx.texts;
    let language = texts.language();
    let mut runs = comparison.variants.iter().flat_map(|variant| &variant.runs);
    let last = results.last_common_step;
    let at_the_end = runs.all(|run| run.last_loss.is_some_and(|loss| loss.step == last));
    let mean = match results.score {
        ScoreKind::MeanLoss => texts.text("compare.score.mean_loss"),
        ScoreKind::FinalLoss if at_the_end => texts.text("compare.result.col_mean"),
        ScoreKind::FinalLoss => {
            let step = whole(last, language);
            texts.format("compare.result.col_mean_at", &[("step", &step)])
        }
    };
    let header = vec![
        texts.text("compare.figure.variant"),
        mean,
        texts.text("compare.result.col_range"),
        texts.text("evaluate.runs.title"),
    ];
    let mut scores: Vec<(&str, &GroupStats)> = comparison
        .variants
        .iter()
        .filter_map(|variant| Some((variant.label.as_str(), variant.score.as_ref()?)))
        .collect();
    if lowest_first {
        scores.sort_by(|(_, a), (_, b)| a.mean.total_cmp(&b.mean));
    }
    // All numbers have the same decimals, and enough of them to see how far two means, or the
    // runs of a variant, lie apart.
    let shown = scores
        .iter()
        .flat_map(|(_, score)| [score.mean, score.min, score.max]);
    let smallest = results
        .verdicts
        .iter()
        .map(|pair| comparison.numbers(pair))
        .flat_map(|numbers| [Some(numbers.gap), numbers.within])
        .flatten()
        .filter(|difference| *difference > 0.0)
        .reduce(f64::min);
    let decimals = decimals_of(shown).max(smallest.map_or(0, decimals_showing));
    let range = |low: &str, high: &str| {
        texts.format(
            "evaluate.group.range_value",
            &[("low", low), ("high", high)],
        )
    };
    let words = |value: f64| column_words(value, decimals, ctx);
    let rows = scores
        .iter()
        .map(|(label, score)| {
            // A single run lies between nothing.
            let (between, between_full) = if score.n > 1 {
                let ends = full(score.min, language).zip(full(score.max, language));
                (
                    range(&words(score.min), &words(score.max)),
                    ends.map(|(low, high)| range(&low, &high)),
                )
            } else {
                (texts.text("compare.diff.absent"), None)
            };
            TableRow {
                sign: None,
                cells: vec![
                    variant_title(label, names, texts),
                    words(score.mean),
                    between,
                    score.n.to_string(),
                ],
                over: vec![None, full(score.mean, language), between_full],
            }
        })
        .collect();
    (header, rows)
}

/// What each variant is called, by its letter: the first settings that set it apart from the
/// others, such as "Learning rate 0.001", or else "Variant A". Settings that only say on what
/// it ran, the seed and checksums are no names. A run among them is called as `runs` has it.
pub(super) fn variant_names(
    prepared: &Prepared,
    runs: &ListedRuns,
    ctx: &AreaContext<'_>,
) -> BTreeMap<String, String> {
    let texts = ctx.texts;
    let blocks = block_names(prepared, ctx);
    let block = |id: &BlockId| blocks.of(id);
    // The values of a row stand in the order of the runs that could be loaded.
    let loaded: Vec<&RunId> = prepared.compared().collect();
    let apart: Vec<&DiffRow> = prepared
        .rows
        .iter()
        .filter(|row| {
            !row.equal
                && row.section != Section::Environment
                && row.label != RowLabel::Key("compare.diff.row.seed")
                && !row
                    .values
                    .iter()
                    .any(|value| matches!(value, Value::Hash(_)))
        })
        .collect();
    let letter = |label: &str| texts.format("compare.result.variant", &[("label", label)]);
    let mut names: BTreeMap<String, String> = prepared
        .groups
        .iter()
        .map(|group| {
            let at = loaded
                .iter()
                .position(|run| group.runs.first() == Some(*run));
            let parts: Vec<String> = at.map_or_else(Vec::new, |at| {
                apart
                    .iter()
                    .filter_map(|row| Some((row, row.values.get(at)?)))
                    .map(|(row, value)| {
                        let value = value_text(value, runs, &block, ctx);
                        format!("{} {value}", setting_word(row, &block, texts))
                    })
                    .collect()
            });
            let name = match parts.as_slice() {
                [] => letter(&group.label),
                [one] => one.clone(),
                [one, two] => format!("{one} · {two}"),
                [one, two, rest @ ..] => format!("{one} · {two} · +{}", rest.len()),
            };
            (group.label.clone(), name)
        })
        .collect();
    // Two variants that would be called alike are told apart by their letters.
    let mut used: BTreeMap<String, usize> = BTreeMap::new();
    for name in names.values() {
        *used.entry(name.clone()).or_default() += 1;
    }
    for (label, name) in &mut names {
        if used.get(name.as_str()).is_some_and(|count| *count > 1) {
            *name = letter(label);
        }
    }
    names
}

/// The variant with the letter `label`, with what sets it apart as `names` has it
/// ([`variant_names`]): "A · Learning rate 0.001", or "Variant A" where nothing says more.
pub(super) fn variant_title(
    label: &str,
    names: &BTreeMap<String, String>,
    texts: &UiTexts,
) -> String {
    let letter = texts.format("compare.result.variant", &[("label", label)]);
    match names.get(label) {
        Some(name) if *name != letter => format!("{label} · {name}"),
        _ => letter,
    }
}

/// What the blocks are called that the compared runs were made from: by their titles, all of
/// them beside each other, so that two with the same title are told apart in every place.
fn block_names<'a>(prepared: &'a Prepared, ctx: &AreaContext<'_>) -> BlockNames<'a> {
    BlockNames::new(&prepared.blocks, ctx.blocks, ctx.texts.language())
}

/// The word for the setting of `row` in the name of a variant, with blocks called by `block`.
fn setting_word(row: &DiffRow, block: BlockWords<'_>, texts: &UiTexts) -> String {
    match &row.label {
        RowLabel::Param(name) if name == "lr" => texts.text("compare.param.lr"),
        RowLabel::Param(name) => outside(name),
        // Which block: of the loss, the optimizer or the schedule.
        RowLabel::Key("compare.diff.row.block") => texts.text(row.section.key()),
        _ => row_label(row, block, texts),
    }
}

/// What each of `runs` is called, as `names` has it.
pub(super) fn called<'a>(
    runs: impl IntoIterator<Item = &'a RunId>,
    names: &ListedRuns,
    texts: &UiTexts,
) -> Vec<String> {
    runs.into_iter()
        .map(|run| run_name(run.as_str(), names, texts))
        .collect()
}

/// A title and a line of explanation, as one named group.
fn note(ui: &mut Ui, title: &str, hint: &str) {
    a11y::named_scope(ui, A11yRole::Group, title, Some(hint), |ui| {
        ui.add(Label::new(RichText::new(title).strong()).wrap());
        ui.add(Label::new(RichText::new(hint).weak()).wrap());
    });
}

/// One item of a list.
fn item(ui: &mut Ui, text: &str) {
    item_with(ui, text, None);
}

/// One item of a list, with `more` shown over its text, if there is more.
fn item_with(ui: &mut Ui, text: &str, more: Option<&str>) {
    ui.horizontal_top(|ui| {
        ui.add(Label::new("-").selectable(false));
        let shown = ui.add(Label::new(text).wrap());
        if let Some(more) = more {
            shown.on_hover_text(more);
        }
    });
}

/// The runs that could not be loaded, each with its card.
fn load_failures(
    ui: &mut Ui,
    ctx: &AreaContext<'_>,
    names: &ListedRuns,
    loaded: &[Option<Arc<Loaded>>],
) {
    for item in loaded.iter().flatten() {
        if let Err(failure) = &item.result {
            let run = run_in_sentence(item.id.as_str(), names, ctx.texts);
            let title = ctx
                .texts
                .format("compare.load.run_failed", &[("run", &run)]);
            let mut card = failure_card(failure, "compare.load.failed", ctx.texts);
            card.title = title;
            ui.push_id(("compare.load_failure", item.id.as_str()), |ui| {
                message_card(ui, &card);
            });
        }
    }
}

/// Names of runs, joined.
fn run_list(runs: &[RunId], names: &ListedRuns, texts: &UiTexts) -> String {
    called(runs, names, texts).join(", ")
}

/// A finding in words.
fn finding_text(finding: &Finding, names: &ListedRuns, ctx: &AreaContext<'_>) -> String {
    let texts = ctx.texts;
    let language = texts.language();
    match finding {
        Finding::DifferentData => texts.text("compare.finding.different_data"),
        Finding::DataUnchecked => texts.text("compare.finding.data_unchecked"),
        Finding::DifferentLoss => texts.text("compare.finding.different_loss"),
        Finding::DifferentSteps { planned } => {
            let list: Vec<String> = planned
                .iter()
                .map(|steps| whole(*steps, language))
                .collect();
            texts.format(
                "compare.finding.different_steps",
                &[("steps", &list.join(", "))],
            )
        }
        Finding::NotFinished { runs } => texts.format(
            "compare.finding.not_finished",
            &[("runs", &run_list(runs, names, texts))],
        ),
        Finding::NotFinite { runs } => texts.format(
            "compare.finding.not_finite",
            &[("runs", &run_list(runs, names, texts))],
        ),
        Finding::CurveCut { runs } => texts.format(
            "compare.finding.curve_cut",
            &[("runs", &run_list(runs, names, texts))],
        ),
        Finding::NotLoaded { runs } => texts.format(
            "compare.finding.not_loaded",
            &[("runs", &run_list(runs, names, texts))],
        ),
        Finding::SingleRuns => texts.text("compare.finding.single_runs"),
        Finding::DifferentBatch => texts.text("compare.finding.different_batch"),
        Finding::DifferentDevice => texts.text("compare.finding.different_device"),
        Finding::DifferentEngine => texts.text("compare.finding.different_engine"),
        Finding::OneVariant => texts.text("compare.finding.one_variant"),
    }
}

/// How far the runs can be compared, and why.
fn comparability(ui: &mut Ui, ctx: &AreaContext<'_>, names: &ListedRuns, prepared: &Prepared) {
    let texts = ctx.texts;
    let level = prepared.level();
    let sign = match level {
        Level::Comparable => Sign::Done,
        Level::Limited => Sign::Attention,
        Level::NotComparable => Sign::Problem,
    };
    let title = level_text(level, texts);
    let explain = texts.text(match level {
        Level::Comparable => "compare.level.comparable_hint",
        Level::Limited => "compare.level.limited_hint",
        Level::NotComparable => "compare.level.not_comparable_hint",
    });
    a11y::named_scope(ui, A11yRole::Group, &title, Some(&explain), |ui| {
        status_line(ui, sign, &title);
        ui.add(Label::new(explain.as_str()).wrap());
        for finding in &prepared.findings {
            item(ui, &finding_text(finding, names, ctx));
        }
    });
}

/// Which runs are repeats of which variant.
fn variants(ui: &mut Ui, ctx: &AreaContext<'_>, names: &ListedRuns, prepared: &Prepared) {
    let texts = ctx.texts;
    for group in &prepared.groups {
        let seeds: Vec<String> = group.seeds.iter().map(u64::to_string).collect();
        let key = if seeds.len() == 1 {
            "compare.variants.entry_one_seed"
        } else {
            "compare.variants.entry"
        };
        item(
            ui,
            &texts.format(
                key,
                &[
                    ("label", &group.label),
                    ("runs", &run_list(&group.runs, names, texts)),
                    ("seeds", &seeds.join(", ")),
                ],
            ),
        );
    }
}

/// The variants with runs of enough seeds for a verdict.
fn repeated_enough(groups: &[Group], needed: usize) -> Vec<Group> {
    groups
        .iter()
        .filter(|group| group.seeds.iter().collect::<BTreeSet<_>>().len() >= needed)
        .cloned()
        .collect()
}

/// The settings of the statistics, behind a fold that is open in the expert view. How runs
/// with the same seed hang together is EasyLabs' to decide; who wants to say it finds the
/// choice once two variants have enough runs, before which the answer changes nothing.
fn statistics_controls(
    ui: &mut Ui,
    ctx: &AreaContext<'_>,
    prepared: &Prepared,
    settings: &mut AnalysisSettings,
) {
    let texts = ctx.texts;
    let expert = ctx.settings.workspace.arrangement == Arrangement::Expert;
    let enough = repeated_enough(&prepared.groups, settings.min_runs);
    let asked = enough.len() > 1;
    if !asked && prepared.groups.len() > 1 {
        let needed = settings.min_runs.to_string();
        let text = texts.format("compare.design.not_yet", &[("needed", needed.as_str())]);
        status_line(ui, Sign::Hint, &text);
    }
    page::fold(
        ui,
        "compare.statistics.advanced",
        &texts.text("compare.verdict.advanced"),
        expert,
        |ui| {
            if asked {
                design_choice(ui, ctx, settings);
            }
            page::button_row(ui, |ui| {
                ui.label(texts.text("compare.score.label"));
                ui.selectable_value(
                    &mut settings.score,
                    ScoreKind::FinalLoss,
                    texts.text("compare.score.final_loss"),
                );
                ui.selectable_value(
                    &mut settings.score,
                    ScoreKind::MeanLoss,
                    texts.text("compare.score.mean_loss"),
                );
            });
            page::button_row(ui, |ui| {
                ui.label(texts.text("compare.confidence.label"));
                let language = texts.language();
                for level in [0.9, 0.95, 0.99] {
                    ui.selectable_value(&mut settings.confidence, level, percent(level, language));
                }
            });
            page::button_row(ui, |ui| {
                let label = texts.text("compare.min_runs.label");
                ui.label(&label);
                let field = ui.add(DragValue::new(&mut settings.min_runs).range(2..=50));
                a11y::name(ui.ctx(), field.id, &label, None);
            });
        },
    );
    ui.add_space(theme(ui).metrics().gap_s);
}

/// How runs with the same seed hang together, as three choices.
fn design_choice(ui: &mut Ui, ctx: &AreaContext<'_>, settings: &mut AnalysisSettings) {
    let texts = ctx.texts;
    page::subheading(ui, &texts.text("compare.design.question"));
    if ctx.settings.workspace.explanations {
        page::hint(ui, &texts.text("compare.design.explain"));
    }
    page::button_row(ui, |ui| {
        for (design, key) in [
            (Design::Unstated, "compare.design.unstated"),
            (Design::Independent, "compare.design.independent"),
            (Design::PairedBySeed, "compare.design.paired"),
        ] {
            ui.selectable_value(&mut settings.design, design, texts.text(key));
        }
    });
}

/// The statistics: controls, and what they say.
fn verdict(
    ui: &mut Ui,
    ctx: &AreaContext<'_>,
    names: &ListedRuns,
    prepared: &Prepared,
    settings: &mut AnalysisSettings,
) {
    let texts = ctx.texts;
    statistics_controls(ui, ctx, prepared, settings);
    match &prepared.verdict {
        Verdict::TooFewRuns => {}
        Verdict::OneVariant => note(
            ui,
            &texts.text("compare.verdict.one_variant"),
            &texts.text("compare.verdict.one_variant_hint"),
        ),
        Verdict::Unavailable(missing) => unavailable(ui, ctx, names, missing),
        Verdict::Failed(error) => {
            let card = compare_card(error, texts.text("compare.verdict.failed"), texts);
            message_card(ui, &card);
        }
        Verdict::Done(comparison) => {
            let automatic = settings.design == Design::Unstated;
            done(ui, ctx, names, prepared, comparison, automatic);
        }
    }
}

/// Why the statistics lack runs: the core does not give their graph yet, or their files
/// do not hold together.
fn unavailable(ui: &mut Ui, ctx: &AreaContext<'_>, names: &ListedRuns, missing: &[Missing]) {
    let texts = ctx.texts;
    let no_graph: Vec<RunId> = missing
        .iter()
        .filter_map(|missing| match missing {
            Missing::NoGraph(run) => Some(run.clone()),
            _ => None,
        })
        .collect();
    if !no_graph.is_empty() {
        note(
            ui,
            &texts.text("compare.verdict.not_available"),
            &texts.format(
                "compare.verdict.no_graph",
                &[("runs", &run_list(&no_graph, names, texts))],
            ),
        );
    }
    for missing in missing {
        match missing {
            Missing::NoGraph(_) => {}
            Missing::NotLoaded(run) => item(
                ui,
                &texts.format(
                    "compare.verdict.not_loaded",
                    &[("run", &run_in_sentence(run.as_str(), names, texts))],
                ),
            ),
            Missing::Unreadable(run, error) => {
                let title = texts.format(
                    "compare.verdict.unreadable",
                    &[("run", &run_in_sentence(run.as_str(), names, texts))],
                );
                let card = compare_card(error, title, texts);
                ui.push_id(("compare.unreadable", run.as_str()), |ui| {
                    message_card(ui, &card);
                });
            }
        }
    }
}

/// A blocker in words.
fn blocker_text(
    reason: &BlockReason,
    a: &str,
    b: Option<&str>,
    names: &ListedRuns,
    ctx: &AreaContext<'_>,
) -> String {
    let texts = ctx.texts;
    let language = texts.language();
    let b = b.unwrap_or_default();
    match reason {
        BlockReason::DifferentData { .. } => {
            texts.format("compare.blocker.different_data", &[("a", a), ("b", b)])
        }
        BlockReason::DifferentSteps { a_steps, b_steps } => texts.format(
            "compare.blocker.different_steps",
            &[
                ("a", a),
                ("b", b),
                ("a_steps", &whole(*a_steps, language)),
                ("b_steps", &whole(*b_steps, language)),
            ],
        ),
        BlockReason::DifferentLoss { .. } => {
            texts.format("compare.blocker.different_loss", &[("a", a), ("b", b)])
        }
        BlockReason::InconsistentVariant { run_id, .. } => texts.format(
            "compare.blocker.inconsistent",
            &[
                ("variant", a),
                ("run", &run_in_sentence(run_id, names, texts)),
            ],
        ),
        BlockReason::NoLossPoints { run_id } => texts.format(
            "compare.blocker.no_losses",
            &[("run", &run_in_sentence(run_id, names, texts))],
        ),
        BlockReason::NoCommonSteps {
            latest_first_step,
            earliest_last_step,
        } => texts.format(
            "compare.blocker.no_common_steps",
            &[
                ("first", &whole(*latest_first_step, language)),
                ("last", &whole(*earliest_last_step, language)),
            ],
        ),
    }
}

/// A caveat in words.
fn caveat_text(caveat: &Caveat, names: &ListedRuns, ctx: &AreaContext<'_>) -> String {
    let texts = ctx.texts;
    let language = texts.language();
    match caveat {
        Caveat::RunNotFinished {
            run_id,
            steps_done,
            planned_steps,
            ..
        } => texts.format(
            "compare.caveat.not_finished",
            &[
                ("run", &run_in_sentence(run_id, names, texts)),
                ("done", &whole(*steps_done, language)),
                ("planned", &whole(*planned_steps, language)),
            ],
        ),
        Caveat::DifferentBatchSize {
            a,
            b,
            a_batch,
            b_batch,
        } => texts.format(
            "compare.caveat.batch",
            &[
                ("a", a),
                ("b", b),
                ("a_batch", &a_batch.to_string()),
                ("b_batch", &b_batch.to_string()),
            ],
        ),
        Caveat::DifferentDevice { a, b } => {
            texts.format("compare.caveat.device", &[("a", a), ("b", b)])
        }
        Caveat::DifferentEngine { a, b } => {
            texts.format("compare.caveat.engine", &[("a", a), ("b", b)])
        }
        Caveat::NoSpread { a, b } => {
            texts.format("compare.caveat.no_spread", &[("a", a), ("b", b)])
        }
    }
}

/// A reason for "not established" in words.
fn reason_text(reason: &NotEstablishedReason, names: &ListedRuns, texts: &UiTexts) -> String {
    let listed = |runs: &[String]| -> String {
        let called = runs.iter().map(|run| run_name(run, names, texts));
        called.collect::<Vec<_>>().join(", ")
    };
    match reason {
        NotEstablishedReason::TooFewRuns { needed } => texts.format(
            "compare.reason.too_few_runs",
            &[("needed", &needed.to_string())],
        ),
        NotEstablishedReason::RepeatedSeeds { variant } => texts.format(
            "compare.reason.repeated_seeds",
            &[("variant", &outside(variant))],
        ),
        NotEstablishedReason::NoSpread { variants } => texts.format(
            "compare.reason.no_spread",
            &[("variants", &variants.join(", "))],
        ),
        NotEstablishedReason::RunsNotFinished { runs } => texts.format(
            "compare.reason.runs_not_finished",
            &[("runs", &listed(runs))],
        ),
        NotEstablishedReason::RunsStartLate { runs } => {
            texts.format("compare.reason.runs_start_late", &[("runs", &listed(runs))])
        }
        NotEstablishedReason::DesignNotStated { shared_seeds } => {
            let seeds: Vec<String> = shared_seeds.iter().map(u64::to_string).collect();
            texts.format(
                "compare.reason.design_not_stated",
                &[("seeds", &seeds.join(", "))],
            )
        }
        NotEstablishedReason::TooFewPairs { needed, pairs } => texts.format(
            "compare.reason.too_few_pairs",
            &[
                ("needed", &needed.to_string()),
                ("pairs", &pairs.to_string()),
            ],
        ),
        NotEstablishedReason::NoSpreadOfDifferences => {
            texts.text("compare.reason.no_spread_of_differences")
        }
        NotEstablishedReason::AtTheBorder => texts.text("compare.reason.at_the_border"),
        NotEstablishedReason::NotComputable { what } => {
            texts.format("compare.reason.not_computable", &[("what", &outside(what))])
        }
    }
}

/// A value in words: its number, or what it is if it is not one.
fn value_words(value: f64, ctx: &AreaContext<'_>) -> String {
    number(value, ctx.texts.language()).unwrap_or_else(|| {
        NonFinite::of(value)
            .map(|kind| ctx.texts.text(kind.key()))
            .unwrap_or_default()
    })
}

/// A value of a column in words: with the `decimals` all of the column have, or what it is if it
/// is not a number.
fn column_words(value: f64, decimals: usize, ctx: &AreaContext<'_>) -> String {
    fixed(value, decimals, ctx.texts.language()).unwrap_or_else(|| value_words(value, ctx))
}

/// The comparison: what stops it, what to keep in mind, and the verdict on each pair.
/// `automatic` where nobody said how runs with the same seed hang together.
fn done(
    ui: &mut Ui,
    ctx: &AreaContext<'_>,
    names: &ListedRuns,
    prepared: &Prepared,
    comparison: &Comparison,
    automatic: bool,
) {
    let texts = ctx.texts;
    for blocker in &comparison.blockers {
        let (a, b) = (&blocker.a, blocker.b.as_deref());
        item(ui, &blocker_text(&blocker.reason, a, b, names, ctx));
    }
    if comparison.results.is_none() {
        note(
            ui,
            &texts.text("compare.verdict.blocked"),
            &texts.text("compare.verdict.blocked_hint"),
        );
    }
    for caveat in &comparison.caveats {
        item(ui, &caveat_text(caveat, names, ctx));
    }
    let Some(results) = &comparison.results else {
        return;
    };
    let language = texts.language();
    let (score, read_at) = match results.score {
        ScoreKind::FinalLoss => ("compare.score.final_loss", "compare.verdict.at_step"),
        ScoreKind::MeanLoss => ("compare.score.mean_loss", "compare.verdict.range"),
    };
    let score = texts.text(score);
    item(
        ui,
        &texts.format(
            read_at,
            &[
                ("score", &score),
                ("first", &whole(results.first_common_step, language)),
                ("last", &whole(results.last_common_step, language)),
            ],
        ),
    );
    item(ui, &texts.text("compare.verdict.training_loss"));
    for pair in &results.verdicts {
        ui.push_id(("compare.pair", pair.a.as_str(), pair.b.as_str()), |ui| {
            pair_card(ui, ctx, names, prepared, comparison, pair, automatic);
        });
    }
    if results.verdicts.len() > 1 {
        ui.add(
            Label::new(RichText::new(texts.text("compare.verdict.bonferroni_note")).weak()).wrap(),
        );
    }
}

/// The verdict on one pair, with the numbers it rests on.
fn pair_card(
    ui: &mut Ui,
    ctx: &AreaContext<'_>,
    names: &ListedRuns,
    prepared: &Prepared,
    comparison: &Comparison,
    pair: &PairVerdict,
    automatic: bool,
) {
    let texts = ctx.texts;
    let language = texts.language();
    let kit = theme(ui);
    let title = texts.format("compare.pair.title", &[("a", &pair.a), ("b", &pair.b)]);
    let read = reading(pair, comparison, prepared.level());
    let (headline, sign) = match &read {
        Reading::Better { better } => {
            let spread = comparison.numbers(pair).spread.unwrap_or(f64::NAN);
            (
                texts.format(
                    "compare.reading.better",
                    &[("better", better), ("spread", &value_words(spread, ctx))],
                ),
                Sign::Done,
            )
        }
        Reading::WithinSpread { spread } => (
            texts.format(
                "compare.reading.within_spread",
                &[("spread", &value_words(*spread, ctx))],
            ),
            Sign::Hint,
        ),
        Reading::NoDifferenceShown => (texts.text("compare.reading.no_difference"), Sign::Hint),
        Reading::NoFooting => (texts.text("compare.reading.no_footing"), Sign::Attention),
        Reading::NotEstablished(reason) => (
            format!(
                "{} {}",
                texts.text("compare.reading.not_established"),
                reason_text(reason, names, texts)
            ),
            Sign::Hint,
        ),
    };
    let observed = texts.format(
        "compare.pair.observed",
        &[
            ("a", &pair.a),
            ("b", &pair.b),
            (
                "difference",
                &signed(pair.observed_difference, language)
                    .unwrap_or_else(|| value_words(pair.observed_difference, ctx)),
            ),
            ("mean_a", &value_words(pair.mean_a, ctx)),
            ("mean_b", &value_words(pair.mean_b, ctx)),
        ],
    );
    // Read as pairs, the interval is about the runs with a partner: their means are named
    // too, so that the numbers explain the verdict next to them.
    let observed_paired = pair.paired_means.zip(pair.pairs).map(|(means, pairs)| {
        texts.format(
            "compare.pair.observed_paired",
            &[
                ("pairs", &pairs.to_string()),
                ("a", &pair.a),
                ("b", &pair.b),
                (
                    "difference",
                    &signed(means.difference, language)
                        .unwrap_or_else(|| value_words(means.difference, ctx)),
                ),
                ("mean_a", &value_words(means.mean_a, ctx)),
                ("mean_b", &value_words(means.mean_b, ctx)),
            ],
        )
    });
    let metrics = *kit.metrics();
    let frame = egui::Frame::new()
        .fill(kit.color(Role::InsetBg))
        .stroke(egui::Stroke::new(metrics.hairline, kit.color(Role::Border)))
        .corner_radius(kit.corner(metrics.radius_s))
        .inner_margin(kit.margin(metrics.gap_s));
    frame.show(ui, |ui| {
        a11y::named_scope(ui, A11yRole::Group, &title, Some(&headline), |ui| {
            ui.add(Label::new(RichText::new(&title).strong()).wrap());
            status_line(ui, sign, &headline);
            ui.add(Label::new(observed.as_str()).wrap());
            if let Some(paired) = &observed_paired {
                ui.add(Label::new(paired.as_str()).wrap());
            }
            let used = match pair.pairs {
                Some(pairs) => texts.format(
                    "compare.pair.used_pairs",
                    &[
                        ("pairs", &pairs.to_string()),
                        ("left_out", &pair.left_out.to_string()),
                    ],
                ),
                None => texts.format(
                    "compare.pair.used_runs",
                    &[
                        ("n_a", &pair.n_a.to_string()),
                        ("n_b", &pair.n_b.to_string()),
                    ],
                ),
            };
            ui.add(Label::new(RichText::new(used).weak()).wrap());
            if let Some(method) = method_line(&pair.judgement, ctx) {
                ui.add(Label::new(RichText::new(method).weak()).wrap());
            }
            // Read as pairs without anybody saying so: why.
            if automatic && pair.design == Design::PairedBySeed {
                page::hint(ui, &texts.text("compare.design.chosen_paired"));
            }
        });
    });
}

/// How the interval was computed, in one line; `None` without an interval.
fn method_line(judgement: &Judgement, ctx: &AreaContext<'_>) -> Option<String> {
    let texts = ctx.texts;
    let language = texts.language();
    let (interval, confidence, freedom, method) = match judgement {
        Judgement::Different {
            interval,
            confidence,
            degrees_of_freedom,
            method,
            ..
        }
        | Judgement::NoDifferenceShown {
            interval,
            confidence,
            degrees_of_freedom,
            method,
        } => (interval, confidence, degrees_of_freedom, method),
        Judgement::NotEstablished { .. } => return None,
    };
    let estimate = texts.text(match method.estimate {
        Estimate::PairedDifference => "compare.method.paired",
        Estimate::WelchDifference | Estimate::Mean => "compare.method.welch",
    });
    let correction = match method.correction {
        Correction::None => String::new(),
        Correction::Bonferroni {
            comparisons,
            overall_confidence,
        } => texts.format(
            "compare.method.bonferroni",
            &[
                ("count", &comparisons.to_string()),
                ("overall", &percent(overall_confidence, language)),
            ],
        ),
    };
    Some(texts.format(
        "compare.method.line",
        &[
            ("method", &estimate),
            ("confidence", &percent(*confidence, language)),
            ("low", &value_words(interval.low, ctx)),
            ("high", &value_words(interval.high, ctx)),
            ("freedom", &value_words(*freedom, ctx)),
            ("correction", &correction),
        ],
    ))
}

/// The loss `figure` is about, of the run `found` has the figures of; `None` for a figure that is
/// no loss.
fn loss_of(figure: Figure, found: &RunFigures) -> Option<RawPoint> {
    match figure {
        Figure::FirstLoss => found.first,
        Figure::LastLoss => found.last,
        Figure::BestLoss => found.best,
        _ => None,
    }
}

/// The table of key figures: one row per run, one column per figure chosen.
fn figures(
    ui: &mut Ui,
    ctx: &AreaContext<'_>,
    names: &ListedRuns,
    prepared: &Prepared,
    view: &mut ViewSettings,
) {
    let texts = ctx.texts;
    let language = texts.language();
    // Which figures the table shows: for everyone, behind a fold that starts closed.
    page::fold(
        ui,
        "compare.figures.choose",
        &texts.text("compare.figures.choose"),
        false,
        |ui| {
            page::button_row(ui, |ui| {
                for figure in Figure::ALL {
                    let mut on = view.figures.contains(&figure);
                    if ui.checkbox(&mut on, texts.text(figure.key())).changed() {
                        if on {
                            view.figures.insert(figure);
                        } else {
                            view.figures.remove(&figure);
                        }
                    }
                }
            });
        },
    );
    let shown: Vec<Figure> = Figure::ALL
        .into_iter()
        .filter(|figure| view.figures.contains(figure))
        .collect();
    let mut header = vec![texts.text("compare.table.col_run")];
    header.extend(shown.iter().map(|figure| texts.text(figure.key())));
    // The losses of a column have the same number of decimals.
    let decimals: BTreeMap<Figure, usize> = shown
        .iter()
        .map(|figure| {
            let found = prepared.figures.values();
            let losses = found.filter_map(|found| loss_of(*figure, found));
            (*figure, decimals_of(losses.map(|loss| loss.value)))
        })
        .collect();
    let rows: Vec<TableRow> = prepared
        .order
        .iter()
        .zip(called(&prepared.order, names, texts))
        .map(|(run, name)| {
            let figures = prepared.figures.get(run);
            let mut cells = vec![name];
            cells.extend(shown.iter().map(|figure| {
                match (figure, figures) {
                    (_, None) => texts.text("compare.curves.not_loaded"),
                    (Figure::Variant, Some(_)) => prepared
                        .group_of(run)
                        .map(|group| group.label.clone())
                        .unwrap_or_default(),
                    (Figure::State, Some(found)) => texts.text(status_key(found.status)),
                    (Figure::Seed, Some(found)) => found.seed.to_string(),
                    (Figure::StepsDone, Some(found)) => found
                        .last
                        .map(|point| whole(point.step, language))
                        .unwrap_or_default(),
                    (Figure::StepsPlanned, Some(found)) => whole(found.planned, language),
                    (Figure::FirstLoss | Figure::LastLoss | Figure::BestLoss, Some(found)) => {
                        let decimals = decimals.get(figure).copied().unwrap_or(0);
                        loss_of(*figure, found)
                            .map(|loss| column_words(loss.value, decimals, ctx))
                            .unwrap_or_default()
                    }
                    (Figure::BestStep, Some(found)) => found
                        .best
                        .map(|point| whole(point.step, language))
                        .unwrap_or_default(),
                    (Figure::NotFinite, Some(found)) => found.not_finite.to_string(),
                }
            }));
            let mut digits = vec![None];
            digits.extend(shown.iter().map(|figure| {
                let loss = figures.and_then(|found| loss_of(*figure, found));
                loss.and_then(|loss| full(loss.value, language))
            }));
            TableRow {
                sign: None,
                cells,
                over: digits,
            }
        })
        .collect();
    fitting_table(ui, "compare.figures.grid", &header, &rows);
    for run in &prepared.order {
        if let Some(problem) = prepared.figures.get(run).and_then(|found| found.problem) {
            item(ui, &problem_text(problem, ctx));
        }
    }
}

/// What a block is called: by its title in the window ([`block_names`]), by its id in the files
/// ([`shown_id`]).
type BlockWords<'a> = &'a dyn Fn(&BlockId) -> String;

/// A value of the table of settings in words, with blocks called by `block`.
fn value_text(
    value: &Value,
    names: &ListedRuns,
    block: BlockWords<'_>,
    ctx: &AreaContext<'_>,
) -> String {
    let texts = ctx.texts;
    let language = texts.language();
    match value {
        Value::Absent => texts.text("compare.diff.absent"),
        // Also the run a recipe starts from, which is called as it is everywhere.
        Value::Text(text) => run_name(text, names, texts),
        Value::Block(id) => outside(&block(id)),
        Value::Targets(targets) => {
            let words = |target: &LoraTarget| match &target.block {
                Some(id) => format!("{} ({})", target.tensor, block(id)),
                None => target.tensor.clone(),
            };
            outside(&targets.iter().map(words).collect::<Vec<_>>().join(", "))
        }
        Value::Whole(count) => whole(*count, language),
        Value::Int(number) => number.to_string(),
        Value::Float(number) => value_words(*number, ctx),
        Value::Bool(switch) => texts.text(if *switch {
            "compare.table.yes"
        } else {
            "compare.table.no"
        }),
        Value::Hash(sha) if sha.is_empty() => texts.text("compare.diff.no_fingerprint"),
        Value::Hash(sha) => short_hash(sha),
        Value::Word(key) => texts.text(key),
    }
}

/// The name of a row of the table of settings, with blocks called by `block`.
fn row_label(row: &DiffRow, block: BlockWords<'_>, texts: &UiTexts) -> String {
    match &row.label {
        RowLabel::Key(key) => texts.text(key),
        // The learning rate has a word of its own, with its name in the file behind it.
        RowLabel::Param(name) if name == "lr" => {
            format!("{} ({name})", texts.text("compare.param.lr"))
        }
        RowLabel::Param(name) => texts.format("compare.diff.param", &[("name", &outside(name))]),
        RowLabel::Block(id) => {
            texts.format("compare.diff.block", &[("block", &outside(&block(id)))])
        }
    }
}

/// What the runs were made from, side by side, and how their graphs differ.
fn differences(
    ui: &mut Ui,
    ctx: &AreaContext<'_>,
    names: &ListedRuns,
    prepared: &Prepared,
    loaded: &[Option<Arc<Loaded>>],
    view: &mut ViewSettings,
) {
    let texts = ctx.texts;
    let blocks = block_names(prepared, ctx);
    ui.checkbox(&mut view.hide_equal, texts.text("compare.diff.hide_equal"));
    let hidden = if view.hide_equal {
        prepared.rows.iter().filter(|row| row.equal).count()
    } else {
        0
    };
    if hidden > 0 {
        ui.add(
            Label::new(
                RichText::new(
                    texts.format("compare.diff.hidden", &[("count", &hidden.to_string())]),
                )
                .weak(),
            )
            .wrap(),
        );
    }
    let shown: Vec<&DiffRow> = prepared
        .rows
        .iter()
        .filter(|row| !(view.hide_equal && row.equal))
        .collect();
    // The rows hold a value for each run that could be loaded, and for no other.
    let compared: Vec<RunId> = prepared.compared().cloned().collect();
    if compared.is_empty() {
        // Nothing is known of any run: the cards above say why.
    } else if shown.is_empty() {
        let text = if compared.len() == prepared.order.len() {
            texts.text("compare.diff.all_equal")
        } else {
            let runs = run_list(&compared, names, texts);
            texts.format("compare.diff.all_equal_loaded", &[("runs", &runs)])
        };
        ui.label(text);
    } else {
        let mut header = vec![texts.text("compare.diff.setting")];
        header.extend(called(&compared, names, texts));
        // The cells of a row, its name first.
        let cells = |row: &DiffRow, block: BlockWords<'_>| -> Vec<String> {
            let values = row.values.iter();
            let values = values.map(|value| value_text(value, names, block, ctx));
            std::iter::once(row_label(row, block, texts))
                .chain(values)
                .collect()
        };
        for section in Section::ALL {
            let rows: Vec<TableRow> = shown
                .iter()
                .filter(|row| row.section == section)
                .map(|row| {
                    let mut words = cells(row, &|id| blocks.of(id));
                    // What the files call a block shows over its title.
                    let files = cells(row, &shown_id);
                    let over = words.iter().zip(files);
                    let over = over.map(|(word, file)| (*word != file).then_some(file));
                    let over = over.collect();
                    // While only differences are shown, a mark on each of them says nothing.
                    let marked = !row.equal && !view.hide_equal;
                    if marked {
                        words[0] = texts.format("compare.diff.differs", &[("setting", &words[0])]);
                    }
                    TableRow {
                        sign: marked.then_some(Sign::Attention),
                        cells: words,
                        over,
                    }
                })
                .collect();
            if rows.is_empty() {
                continue;
            }
            ui.add_space(theme(ui).metrics().gap_s);
            page::subheading(ui, &texts.text(section.key()));
            fitting_table(
                ui,
                &format!("compare.diff.{}", section.key()),
                &header,
                &rows,
            );
        }
    }
    ui.add(Label::new(RichText::new(texts.text("compare.diff.sources_note")).weak()).wrap());
    graphs(ui, ctx, names, &blocks, prepared, loaded);
    copy_report(ui, ctx, prepared);
}

/// A parameter value of a graph in words.
fn param_words(value: &ParamValue, ctx: &AreaContext<'_>) -> String {
    match value {
        ParamValue::Int(number) => number.to_string(),
        ParamValue::Float(number) => value_words(*number, ctx),
        ParamValue::Bool(switch) => ctx.texts.text(if *switch {
            "compare.table.yes"
        } else {
            "compare.table.no"
        }),
        ParamValue::Text(text) => outside(text),
    }
}

fn port(port: &PortRef) -> String {
    outside(&format!("{}:{}", port.node, port.port))
}

/// How the graph of each run differs from the graph of the first, and where the graphs
/// came from.
fn graphs(
    ui: &mut Ui,
    ctx: &AreaContext<'_>,
    names: &ListedRuns,
    blocks: &BlockNames<'_>,
    prepared: &Prepared,
    loaded: &[Option<Arc<Loaded>>],
) {
    let texts = ctx.texts;
    ui.add_space(theme(ui).metrics().gap_m);
    page::subheading(ui, &texts.text("compare.graph.title"));
    for item in loaded.iter().flatten() {
        let Ok(run) = &item.result else {
            continue;
        };
        let name = &run_name(item.id.as_str(), names, texts);
        let source = match &run.graph {
            RunGraph::Found {
                source: GraphSource::Run,
                ..
            } => texts.format("compare.graph.from_run", &[("run", name)]),
            RunGraph::Found {
                source: GraphSource::ProjectFile,
                ..
            } => texts.format("compare.graph.from_project", &[("run", name)]),
            RunGraph::NotAvailable { changed: true } => {
                texts.format("compare.graph.changed_since", &[("run", name)])
            }
            RunGraph::NotAvailable { changed: false } => {
                texts.format("compare.graph.not_available", &[("run", name)])
            }
            RunGraph::Mismatch => texts.format("compare.graph.mismatch", &[("run", name)]),
            RunGraph::Failed(failure) => texts.format(
                "compare.graph.failed",
                &[("run", name), ("code", &failure.code)],
            ),
        };
        ui.add(Label::new(RichText::new(source).weak()).wrap());
    }
    for (run, changes) in &prepared.graphs {
        let name = &run_name(run.as_str(), names, texts);
        match changes {
            GraphChanges::Reference => {}
            GraphChanges::NoGraph { same_fingerprint } => item(
                ui,
                &texts.format(
                    if *same_fingerprint {
                        "compare.graph.same_fingerprint"
                    } else {
                        "compare.graph.other_fingerprint"
                    },
                    &[("run", name)],
                ),
            ),
            GraphChanges::Failed(error) => item(
                ui,
                &texts.format(
                    "compare.graph.diff_failed",
                    &[("run", name), ("code", error.code())],
                ),
            ),
            GraphChanges::Diff(diff) if diff.is_empty() => {
                item(ui, &texts.format("compare.graph.same", &[("run", name)]));
            }
            GraphChanges::Diff(diff) => {
                let lines = graph_lines(diff, &|id| blocks.of(id), ctx);
                let title = texts.format(
                    "compare.graph.differs",
                    &[("run", name), ("count", &lines.len().to_string())],
                );
                page::fold_header(ui, title)
                    .id_salt(("compare.graph", run.as_str()))
                    .default_open(true)
                    .show(ui, |ui| {
                        // The line with what the files call its blocks shows over it.
                        let files = graph_lines(diff, &shown_id, ctx);
                        for (line, file) in lines.iter().zip(&files) {
                            let more = (line != file).then_some(file.as_str());
                            item_with(ui, line, more);
                        }
                    });
            }
        }
    }
}

/// The changes of a graph, each in words, with blocks called by `block`.
fn graph_lines(
    diff: &easylabs_compare::GraphDiff,
    block: BlockWords<'_>,
    ctx: &AreaContext<'_>,
) -> Vec<String> {
    let texts = ctx.texts;
    let block_word = |id: &str| outside(&block(&BlockId::new(id)));
    let absent = texts.text("compare.diff.absent");
    let mut lines = Vec::new();
    if let Some(name) = &diff.name {
        lines.push(texts.format(
            "compare.graph.renamed",
            &[("old", &outside(&name.old)), ("new", &outside(&name.new))],
        ));
    }
    for node in &diff.nodes_added {
        lines.push(texts.format(
            "compare.graph.node_added",
            &[
                ("node", &outside(&node.id)),
                ("block", &block_word(&node.block)),
            ],
        ));
    }
    for node in &diff.nodes_removed {
        lines.push(texts.format(
            "compare.graph.node_removed",
            &[
                ("node", &outside(&node.id)),
                ("block", &block_word(&node.block)),
            ],
        ));
    }
    for node in &diff.nodes_changed {
        let id = outside(&node.id);
        if let Some(block) = &node.block {
            lines.push(texts.format(
                "compare.graph.block_changed",
                &[
                    ("node", &id),
                    ("old", &block_word(&block.old)),
                    ("new", &block_word(&block.new)),
                ],
            ));
        }
        for param in &node.params {
            let (old, new) = match &param.change {
                easylabs_compare::ValueChange::Added { new } => {
                    (absent.clone(), param_words(new, ctx))
                }
                easylabs_compare::ValueChange::Removed { old } => {
                    (param_words(old, ctx), absent.clone())
                }
                easylabs_compare::ValueChange::Changed { old, new } => {
                    (param_words(old, ctx), param_words(new, ctx))
                }
            };
            lines.push(texts.format(
                "compare.graph.param_changed",
                &[
                    ("node", &id),
                    ("param", &outside(&param.name)),
                    ("old", &old),
                    ("new", &new),
                ],
            ));
        }
    }
    for connection in &diff.connections {
        let (old, new) = match &connection.change {
            easylabs_compare::PortChange::Added { source } => (absent.clone(), port(source)),
            easylabs_compare::PortChange::Removed { source } => (port(source), absent.clone()),
            easylabs_compare::PortChange::Changed { old, new } => (port(old), port(new)),
        };
        lines.push(texts.format(
            "compare.graph.input_changed",
            &[
                ("node", &outside(&connection.node)),
                ("input", &outside(&connection.input)),
                ("old", &old),
                ("new", &new),
            ],
        ));
    }
    if let Some(outputs) = &diff.outputs {
        let list = |ports: &[PortRef]| ports.iter().map(port).collect::<Vec<_>>().join(", ");
        lines.push(texts.format(
            "compare.graph.outputs_changed",
            &[("old", &list(&outputs.old)), ("new", &list(&outputs.new))],
        ));
    }
    if diff.nodes_reordered {
        lines.push(texts.text("compare.graph.reordered"));
    }
    lines
}

/// The button that copies the report of the comparison as Markdown.
fn copy_report(ui: &mut Ui, ctx: &AreaContext<'_>, prepared: &Prepared) {
    let Verdict::Done(comparison) = &prepared.verdict else {
        return;
    };
    let texts = ctx.texts;
    ui.add_space(theme(ui).metrics().gap_m);
    if ui.button(texts.text("compare.copy.button")).clicked() {
        let report = comparison.to_markdown(&ReportOptions::standard());
        ui.ctx().copy_text(report);
        a11y::announce(ui.ctx(), texts.text("compare.copy.done"));
    }
    ui.add(Label::new(RichText::new(texts.text("compare.copy.note")).weak()).wrap());
}

/// The width `text` takes on one line.
fn width_of(ui: &Ui, text: &str, strong: bool) -> f32 {
    let text = if strong {
        RichText::new(text).strong()
    } else {
        RichText::new(text)
    };
    egui::WidgetText::from(text)
        .into_galley(
            ui,
            Some(egui::TextWrapMode::Extend),
            f32::INFINITY,
            egui::TextStyle::Body,
        )
        .size()
        .x
}

/// One row of a [`fitting_table`]: its cells, and the sign that stands before the first of
/// them when the row says a state, so that the state never rests on words or colour alone.
struct TableRow {
    sign: Option<Sign>,
    cells: Vec<String>,
    /// What shows over the cell at the same place, where it does not say everything: the full
    /// number, or what the files call a block. May be shorter than the cells.
    over: Vec<Option<String>>,
}

impl TableRow {
    /// Shows what the cell in `column` does not say, if there is something, over `cell`.
    fn hint(&self, column: usize, cell: egui::Response) {
        if let Some(Some(over)) = self.over.get(column) {
            cell.on_hover_text(over);
        }
    }
}

/// `title` on two lines, broken at the space nearest to its middle; a single word stays on one.
fn on_two_lines(title: &str) -> String {
    let middle = title.len() / 2;
    let spaces = title.match_indices(' ').map(|(at, _)| at);
    match spaces.min_by_key(|at| at.abs_diff(middle)) {
        Some(at) => format!("{}\n{}", &title[..at], &title[at + 1..]),
        None => title.to_owned(),
    }
}

/// `rows` as a table under `header` where the room allows it, with the titles on two lines where
/// that takes less of it; where it does not, each row as a card of its own: its first cell as the
/// title, then every other cell beside the name of its column. Nothing runs out of the pane.
fn fitting_table(ui: &mut Ui, id: &str, header: &[String], rows: &[TableRow]) {
    let kit = theme(ui);
    let metrics = *kit.metrics();
    let gap = metrics.gap_s;
    // The widest cell of each column, without its title.
    let cells: Vec<f32> = (0..header.len())
        .map(|column| {
            rows.iter()
                .filter_map(|row| row.cells.get(column))
                .map(|cell| width_of(ui, cell, false))
                .fold(0.0, f32::max)
        })
        .collect();
    // The sign before a first cell is as wide as a line of body text is high.
    let sign_room = if rows.iter().any(|row| row.sign.is_some()) {
        ui.text_style_height(&egui::TextStyle::Body) + ui.spacing().item_spacing.x
    } else {
        0.0
    };
    let gaps = sign_room + gap * 2.0 * header.len().saturating_sub(1) as f32;
    let fits = |titles: &[String]| {
        let titles = titles.iter().map(|title| width_of(ui, title, true));
        let widths = titles.zip(&cells).map(|(title, cell)| title.max(*cell));
        widths.sum::<f32>() + gaps <= ui.available_width()
    };
    let broken: Vec<String> = header.iter().map(|title| on_two_lines(title)).collect();
    if let Some(titles) = [header, &broken[..]]
        .into_iter()
        .find(|titles| fits(titles))
    {
        Grid::new(id)
            .striped(true)
            .spacing(vec2(gap * 2.0, gap))
            .show(ui, |ui| {
                for (title, whole) in titles.iter().zip(header) {
                    let shown = ui.label(RichText::new(title).strong());
                    a11y::whole_text(ui.ctx(), shown.id, whole);
                }
                ui.end_row();
                for row in rows {
                    for (column, cell) in row.cells.iter().enumerate() {
                        let shown = match row.sign {
                            Some(sign) if column == 0 => status_line(ui, sign, cell),
                            _ => ui.label(cell),
                        };
                        row.hint(column, shown);
                    }
                    ui.end_row();
                }
            });
        return;
    }
    let names: Vec<&str> = header.iter().skip(1).map(String::as_str).collect();
    let name_width = page::fact_width(ui, &names);
    for (index, row) in rows.iter().enumerate() {
        let Some((title, rest)) = row.cells.split_first() else {
            continue;
        };
        ui.push_id((id, index), |ui| {
            egui::Frame::new()
                .fill(kit.color(Role::InsetBg))
                .corner_radius(kit.corner(metrics.radius_s))
                .inner_margin(kit.margin_xy(gap, metrics.gap_xs))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    let shown = match row.sign {
                        Some(sign) => status_line(ui, sign, title),
                        None => ui.add(Label::new(RichText::new(title).strong()).wrap()),
                    };
                    row.hint(0, shown);
                    for (at, (name, cell)) in names.iter().zip(rest).enumerate() {
                        page::fact_row(ui, name_width, name, |ui| {
                            let shown = ui.add(Label::new(cell.as_str()).wrap());
                            row.hint(at + 1, shown);
                        });
                    }
                });
        });
        ui.add_space(metrics.gap_xs);
    }
}

#[cfg(test)]
mod tests {
    use super::super::analysis::{AnalysisSettings, Verdict, prepare};
    use super::super::data::LoadedRun;
    use super::super::fixtures::{bounds, variant};
    use super::{better_why, on_two_lines, reason_text};
    use crate::UiTexts;
    use crate::names::ListedRuns;
    use easylabs_compare::{Comparison, Design, NotEstablishedReason, PairVerdict, Reading};
    use easylabs_i18n::Language;
    use easylabs_workbench::RunId;

    /// The comparison of variants whose runs end at `finals`, one variant after the other, each
    /// with the seeds from 1 on.
    fn compared(finals: &[&[f64]], design: Design) -> Comparison {
        let runs: Vec<LoadedRun> = finals
            .iter()
            .enumerate()
            .flat_map(|(index, finals)| {
                let rate = 0.001 * (index + 1) as f64;
                variant(&format!("run-{index}"), rate, finals)
            })
            .collect();
        let order: Vec<RunId> = runs.iter().map(|run| run.id.clone()).collect();
        let pairs: Vec<(RunId, Option<&LoadedRun>)> =
            runs.iter().map(|run| (run.id.clone(), Some(run))).collect();
        let settings = AnalysisSettings {
            design,
            ..AnalysisSettings::default()
        };
        let prepared = prepare(&order, &pairs, &settings, &bounds(), &|| false).unwrap();
        match prepared.verdict {
            Verdict::Done(comparison) => *comparison,
            other => panic!("no comparison: {other:?}"),
        }
    }

    /// What the window says of why the first of the variants is better than every other one.
    fn why(finals: &[&[f64]], design: Design, language: Language) -> String {
        let comparison = compared(finals, design);
        let results = comparison.results.as_ref().expect("numbers");
        let won: Vec<&PairVerdict> = results
            .verdicts
            .iter()
            .filter(|pair| pair.a == "A")
            .collect();
        for pair in &won {
            let read = comparison.reading(pair);
            assert!(
                matches!(&read, Reading::Better { better } if better == "A"),
                "{read:?} for {pair:?}"
            );
        }
        better_why(&comparison, &won, &UiTexts::new(language).unwrap())
    }

    const A: &[f64] = &[1.0, 1.1, 0.9];

    #[test]
    fn the_gap_stands_beside_how_far_runs_of_one_variant_lie_apart() {
        let finals: [&[f64]; 2] = [A, &[2.0, 2.2, 1.95]];
        assert_eq!(
            why(&finals, Design::PairedBySeed, Language::En),
            "The gap is larger than the variation between runs. It is 1.05. Runs of the same \
             variant differ by at most 0.25."
        );
        assert_eq!(
            why(&finals, Design::PairedBySeed, Language::De),
            "Der Abstand ist größer als die Schwankung zwischen den Läufen. Er ist 1,05. Läufe \
             derselben Variante unterscheiden sich höchstens um 0,25."
        );
    }

    /// The gap is the one the verdict is about: that of the pairs. The table beside it has the
    /// means of all runs, which lie 0.925 apart here, so the line says what it counts.
    #[test]
    fn a_gap_within_pairs_says_so_where_a_run_has_no_partner() {
        let finals: [&[f64]; 2] = [&[1.0, 1.1, 0.9, 1.5], &[2.0, 2.2, 1.95]];
        assert_eq!(
            why(&finals, Design::PairedBySeed, Language::En),
            "The gap is larger than the variation between runs. It is 1.05 on average with the \
             same seed. Runs of the same variant differ by at most 0.60."
        );
        let german = why(&finals, Design::PairedBySeed, Language::De);
        assert!(
            german.contains("Er ist bei gleichem Startwert im Mittel 1,05. Läufe"),
            "{german}"
        );
    }

    /// Of several gaps the smallest one is named, as the least there is.
    #[test]
    fn against_several_variants_the_smallest_gap_is_named() {
        let finals: [&[f64]; 3] = [A, &[2.0, 2.1, 1.9], &[5.0, 5.2, 4.9]];
        assert_eq!(
            why(&finals, Design::Independent, Language::En),
            "The gap to every other variant is larger than the variation between runs. It is at \
             least 1.00. Runs of the same variant differ by at most 0.30."
        );
        let german = why(&finals, Design::Independent, Language::De);
        assert!(german.contains("Er ist mindestens 1,00. Läufe"), "{german}");
    }

    /// Two runs of one variant can lie further apart than the gap although the gap is sure. To
    /// put the two beside each other would then speak against the verdict: the line names the
    /// spread the rule goes by.
    #[test]
    fn where_single_runs_lie_further_apart_than_the_gap_the_spread_is_named() {
        let finals: [&[f64]; 2] = [&[1.0, 2.0, 3.0], &[2.5, 3.52, 4.48]];
        assert_eq!(
            why(&finals, Design::PairedBySeed, Language::En),
            "The gap is larger than the variation between runs. It is 1.50. The spread between \
             runs of the same variant is at most 1.00 (standard deviation)."
        );
        assert_eq!(
            why(&finals, Design::PairedBySeed, Language::De),
            "Der Abstand ist größer als die Schwankung zwischen den Läufen. Er ist 1,50. Die \
             Streuung zwischen Läufen derselben Variante ist höchstens 1,00 (Standardabweichung)."
        );
    }

    #[test]
    fn a_title_breaks_at_the_space_nearest_to_its_middle() {
        assert_eq!(on_two_lines("Lowest to highest"), "Lowest to\nhighest");
        assert_eq!(
            on_two_lines("Kleinster bis größter"),
            "Kleinster\nbis größter"
        );
        assert_eq!(on_two_lines("Runs"), "Runs");
        assert_eq!(on_two_lines(""), "");
    }

    /// Every reason why a difference was not established is said in words in both
    /// languages, with its values; none shows the marker of a missing text.
    #[test]
    fn every_reason_for_not_established_has_its_words_in_both_languages() {
        let reasons = [
            NotEstablishedReason::TooFewRuns { needed: 3 },
            NotEstablishedReason::RepeatedSeeds {
                variant: "A".to_owned(),
            },
            NotEstablishedReason::NoSpread {
                variants: vec!["A".to_owned()],
            },
            NotEstablishedReason::RunsNotFinished {
                runs: vec!["run-1".to_owned()],
            },
            NotEstablishedReason::RunsStartLate {
                runs: vec!["run-2".to_owned()],
            },
            NotEstablishedReason::DesignNotStated {
                shared_seeds: vec![7],
            },
            NotEstablishedReason::TooFewPairs {
                needed: 3,
                pairs: 2,
            },
            NotEstablishedReason::NoSpreadOfDifferences,
            NotEstablishedReason::AtTheBorder,
            NotEstablishedReason::NotComputable {
                what: "interval".to_owned(),
            },
        ];
        let names = ListedRuns::default();
        for language in [Language::En, Language::De] {
            let texts = UiTexts::new(language).unwrap();
            for reason in &reasons {
                let words = reason_text(reason, &names, &texts);
                assert!(
                    !words.contains("[missing") && !words.trim().is_empty(),
                    "{language:?} {reason:?}: {words}"
                );
            }
            let late = reason_text(
                &NotEstablishedReason::RunsStartLate {
                    runs: vec!["run-2".to_owned()],
                },
                &names,
                &texts,
            );
            assert!(late.contains("run-2"), "{language:?}: {late}");
        }
    }
}
