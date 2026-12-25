//! Comparing two or more variants of a training recipe.
//!
//! A comparison does three things, in this order.
//!
//! 1. It checks whether the runs can be compared at all. Runs on different data, for a
//!    different number of steps or with a different loss are not, and neither are runs of one
//!    variant that differ in more than the seed. Then there are [`Blocker`]s and no numbers.
//! 2. It reads numbers from the curves: the losses side by side, the area under each curve,
//!    and who leads where. These are what was seen.
//! 3. It judges. One run per variant never proves a difference, since the seed alone can
//!    make two runs of the same recipe differ. With enough runs per variant (the options say
//!    how many, 3 by default) it gives the mean, the spread and an interval for each
//!    variant and for the difference of each pair, and says whether the variants differ.

mod checks;
mod reading;
mod report;
mod report_text;
mod results;
mod scores;
mod types;
mod verdicts;

pub use reading::{PairNumbers, Reading};
pub use results::{
    Judgement, LeadSpan, NotEstablishedReason, PairVerdict, PairedMeans, Results, RunScore,
    StepRow, StepValue,
};
pub use types::{
    BlockReason, Blocker, Caveat, CompareOptions, Comparison, Design, ScoreKind, Variant,
    VariantDifference, VariantReport,
};

use crate::{
    CompareError, CompareLimits, DiffOptions, RunRecord, describe, diff_runs, stats::describe_exact,
};
use checks::{Group, find_blockers, find_caveats, validate_options, validate_variants};
use scores::{Curves, Range};
use types::{BlockReason as Reason, Blocker as Stop};

/// Compares variants. Needs at least two, each with at least one run.
///
/// Fails with an error for input that makes no sense: options out of range, fewer than two
/// variants, an empty or repeated label, a variant without a run, the same run twice,
/// more variants or runs than `limits` allow, or a sum that overflows. Input that is
/// well-formed but cannot be compared is not an error: the result then carries
/// [`Comparison::blockers`] and no [`Comparison::results`].
pub fn compare(
    variants: &[Variant],
    options: &CompareOptions,
    limits: &CompareLimits,
) -> Result<Comparison, CompareError> {
    validate_options(options)?;
    let groups = validate_variants(variants, limits)?;
    let mut blockers = find_blockers(&groups, limits)?;
    let mut caveats = find_caveats(&groups);
    let differences = pair_differences(&groups, limits)?;
    let mut reports = reports(&groups);
    let mut results = None;
    if blockers.is_empty() {
        let curves = smoothed_curves(&groups, options)?;
        match scores::common_range(&curves) {
            Range::Empty {
                latest_first,
                earliest_last,
            } => blockers.push(no_common_steps(&groups, latest_first, earliest_last)),
            Range::Common { first, last } if first.0 == last.0 && needs_range(options) => {
                blockers.push(no_common_steps(&groups, first, last));
            }
            Range::Common { first, last } => {
                let numbers = results_for(&groups, &curves, (first.0, last.0), options)?;
                for (report, stats) in reports.iter_mut().zip(numbers.stats) {
                    report.score = Some(stats);
                }
                caveats.extend(numbers.caveats);
                results = Some(numbers.results);
            }
        }
    }
    Ok(Comparison {
        schema_version: easylabs_ir::SCHEMA_VERSION,
        options: options.clone(),
        variants: reports,
        differences,
        blockers,
        caveats,
        results,
    })
}

/// Compares single runs: each run is a variant of its own, named by its run id.
pub fn compare_runs(
    runs: Vec<RunRecord>,
    options: &CompareOptions,
    limits: &CompareLimits,
) -> Result<Comparison, CompareError> {
    let variants: Vec<Variant> = runs
        .into_iter()
        .map(|run| Variant {
            label: run.run_id().to_owned(),
            runs: vec![run],
        })
        .collect();
    compare(&variants, options, limits)
}

fn needs_range(options: &CompareOptions) -> bool {
    options.score == ScoreKind::MeanLoss
}

fn no_common_steps(groups: &[Group<'_>], first: (u64, usize), last: (u64, usize)) -> Stop {
    Stop {
        a: groups[first.1].label.to_owned(),
        b: (first.1 != last.1).then(|| groups[last.1].label.to_owned()),
        reason: Reason::NoCommonSteps {
            latest_first_step: first.0,
            earliest_last_step: last.0,
        },
    }
}

fn reports(groups: &[Group<'_>]) -> Vec<VariantReport> {
    groups
        .iter()
        .map(|group| VariantReport {
            label: group.label.to_owned(),
            runs: group.runs.iter().map(|run| run.summary().clone()).collect(),
            seeds: group.runs.iter().map(|run| run.recipe().seed).collect(),
            score: None,
        })
        .collect()
}

fn pair_differences(
    groups: &[Group<'_>],
    limits: &CompareLimits,
) -> Result<Vec<VariantDifference>, CompareError> {
    let mut found = Vec::new();
    for (index, first) in groups.iter().enumerate() {
        for second in &groups[index + 1..] {
            // The seeds of repeats are no difference between the variants, and the seed of
            // the first run alone would not stand for them.
            let repeats = first.runs.len() > 1 || second.runs.len() > 1;
            found.push(VariantDifference {
                a: first.label.to_owned(),
                b: second.label.to_owned(),
                diff: diff_runs(
                    first.runs[0],
                    second.runs[0],
                    &DiffOptions {
                        ignore_seed: repeats,
                    },
                    limits,
                )?,
            });
        }
    }
    Ok(found)
}

fn smoothed_curves(groups: &[Group<'_>], options: &CompareOptions) -> Result<Curves, CompareError> {
    groups
        .iter()
        .map(|group| {
            group
                .runs
                .iter()
                .map(|run| run.curve().smoothed(&options.smoothing))
                .collect()
        })
        .collect()
}

struct Numbers {
    results: Results,
    stats: Vec<crate::GroupStats>,
    caveats: Vec<Caveat>,
}

fn results_for(
    groups: &[Group<'_>],
    curves: &Curves,
    (first, last): (u64, u64),
    options: &CompareOptions,
) -> Result<Numbers, CompareError> {
    let (run_scores, exact) = scores::run_scores(groups, curves, first, last)?;
    let rows = scores::step_rows(groups, curves, (first, last), &options.at_steps)?;
    let (leaders, lead_changes) = scores::leaders(groups, curves, (first, last))?;
    let per_group = verdicts::group_scores(groups, &run_scores, &exact, options.score)?;
    // The figures of each variant come from the exact scores of its runs; only where their
    // divisors are too different to be brought to one, from the rounded scores.
    let stats = per_group
        .iter()
        .map(|scores| match scores.common() {
            Some(numbers) => describe_exact(&scores.values, &numbers, options.confidence),
            None => describe(&scores.values, options.confidence),
        })
        .collect::<Result<Vec<_>, _>>()?;
    let (verdicts, adjusted_confidence, caveats) =
        verdicts::judge(groups, &per_group, options, (first, last))?;
    Ok(Numbers {
        results: Results {
            score: options.score,
            first_common_step: first,
            last_common_step: last,
            run_scores,
            at_steps: rows,
            leaders,
            lead_changes,
            adjusted_confidence,
            verdicts,
        },
        stats,
        caveats,
    })
}
