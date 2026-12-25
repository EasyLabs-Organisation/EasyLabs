//! The sentences of the report: verdicts, reasons that stop a comparison, and cautions.

use super::{
    reading::Reading,
    report::Shown,
    results::{Judgement, NotEstablishedReason, PairVerdict},
    types::{BlockReason, Blocker, Caveat, Comparison, ScoreKind},
};
use crate::{
    Correction, Estimate, Method, RunState,
    text::{join_and, markdown, number, short_hash},
};

pub(super) fn verdict_text(
    verdict: &PairVerdict,
    comparison: &Comparison,
    shown: &Shown<'_>,
) -> String {
    let (a, b) = (shown.text(&verdict.a), shown.text(&verdict.b));
    let over_all = format!(
        "{a} scores {} and {b} scores {}",
        number(verdict.mean_a),
        number(verdict.mean_b),
    );
    // Read as pairs, the interval is about the runs with a partner; the sentence names
    // their means, so that it explains the verdict next to it, and says what was left out.
    let observed = match (&verdict.paired_means, verdict.pairs) {
        (Some(means), Some(pairs)) => {
            let left_out = match verdict.left_out {
                0 => String::new(),
                1 => format!("; 1 run without a partner is left out; over all runs {over_all}"),
                count => {
                    format!(
                        "; {count} runs without a partner are left out; over all runs {over_all}"
                    )
                }
            };
            format!(
                "over the {pairs} pairs of runs with the same seed, {a} scores {} and {b} scores \
                 {}, a difference of {} ({b} minus {a}){left_out}",
                number(means.mean_a),
                number(means.mean_b),
                number(means.difference),
            )
        }
        _ => format!(
            "{over_all}, a difference of {} ({b} minus {a})",
            number(verdict.observed_difference),
        ),
    };
    match &verdict.judgement {
        Judgement::NotEstablished {
            reason: NotEstablishedReason::TooFewRuns { needed },
        } => format!(
            "**{a}** and **{b}**: **not established**. Each variant needs at least {needed} runs \
             with different seeds, there are {} and {}. Seen: {observed}, which the seed alone \
             could have caused.",
            verdict.n_a, verdict.n_b
        ),
        Judgement::NotEstablished {
            reason: NotEstablishedReason::RepeatedSeeds { variant },
        } => format!(
            "**{a}** and **{b}**: **not established**. Two runs of the variant {} share a seed, \
             so they are not independent repeats. Seen: {observed}.",
            shown.text(variant)
        ),
        Judgement::NotEstablished {
            reason: NotEstablishedReason::NoSpread { variants },
        } => format!(
            "**{a}** and **{b}**: **not established**. Every run of {} gave exactly the same \
             score, so there is no spread to build an interval from, and how sure the difference \
             is cannot be told. Seen: {observed}.",
            join_and(
                &variants
                    .iter()
                    .map(|label| shown.text(label))
                    .collect::<Vec<_>>()
            )
        ),
        Judgement::NotEstablished {
            reason: NotEstablishedReason::RunsNotFinished { runs },
        } => format!(
            "**{a}** and **{b}**: **not established**. The runs {} did not reach the last step \
             their recipe plans, so the runs are compared only up to where all of them came, \
             not at the planned end. Seen there: {observed}.",
            join_and(&runs.iter().map(|run| shown.text(run)).collect::<Vec<_>>())
        ),
        Judgement::NotEstablished {
            reason: NotEstablishedReason::RunsStartLate { runs },
        } => format!(
            "**{a}** and **{b}**: **not established**. The runs {} have no loss before a later \
             step than the runs of this pair, so the mean loss is read over a shorter range \
             than the runs of this pair share. Seen there: {observed}.",
            join_and(&runs.iter().map(|run| shown.text(run)).collect::<Vec<_>>())
        ),
        Judgement::NotEstablished {
            reason: NotEstablishedReason::DesignNotStated { shared_seeds },
        } => format!(
            "**{a}** and **{b}**: **not established**. Both variants have runs with the seeds {}. \
             Whether runs with the same seed are independent or pairs that share what the seed \
             decides changes the verdict, and it was not stated. Seen: {observed}.",
            join_and(&shared_seeds.iter().map(u64::to_string).collect::<Vec<_>>())
        ),
        Judgement::NotEstablished {
            reason: NotEstablishedReason::TooFewPairs { needed, pairs },
        } => format!(
            "**{a}** and **{b}**: **not established**. The runs are read as pairs by seed, and \
             {pairs} pairs are fewer than the {needed} needed. Seen: {observed}."
        ),
        Judgement::NotEstablished {
            reason: NotEstablishedReason::NoSpreadOfDifferences,
        } => format!(
            "**{a}** and **{b}**: **not established**. Every pair of runs with the same seed \
             differs by exactly the same amount, so there is no spread to build an interval \
             from. Seen: {observed}."
        ),
        Judgement::NotEstablished {
            reason: NotEstablishedReason::AtTheBorder,
        } => format!(
            "**{a}** and **{b}**: **not established**. An end of the interval lies so close \
             to zero that the accuracy of its computation cannot tell on which side. Seen: \
             {observed}."
        ),
        Judgement::NotEstablished {
            reason: NotEstablishedReason::NotComputable { what },
        } => format!(
            "**{a}** and **{b}**: **not established**. The {} could not be computed with \
             floating-point numbers. Seen: {observed}.",
            shown.text(what)
        ),
        Judgement::Different {
            better,
            interval,
            confidence,
            degrees_of_freedom,
            method,
        } => {
            let lower = format!(
                "{} has the lower {}",
                shown.text(better),
                short_score(verdict.score)
            );
            let finding = match comparison.reading(verdict) {
                Reading::Better { .. } => {
                    format!("**different**. {lower}, by more than the spread between seeds")
                }
                Reading::WithinSpread { spread } => format!(
                    "**different**, but **no variant is named better**: the difference is not \
                     larger than the spread between the seeds of a variant ({}). {lower}",
                    spread.map_or("unknown".to_owned(), number)
                ),
                Reading::NotEstablished { .. } | Reading::NoDifferenceShown => lower,
            };
            format!(
                "**{a}** and **{b}**: {finding}: {observed}. The interval of the difference at \
                 {}% is {} to {} ({}).",
                number(confidence * 100.0),
                number(interval.low),
                number(interval.high),
                method_text(method, *degrees_of_freedom)
            )
        }
        Judgement::NoDifferenceShown {
            interval,
            confidence,
            degrees_of_freedom,
            method,
        } => format!(
            "**{a}** and **{b}**: **no difference shown**. Seen: {observed}. The interval of the \
             difference at {}% is {} to {} ({}), which includes 0. That does not show that the \
             variants are equal; more runs could separate them.",
            number(confidence * 100.0),
            number(interval.low),
            number(interval.high),
            method_text(method, *degrees_of_freedom)
        ),
    }
}

/// The method of an interval in words: the test, the sides, the degrees of freedom and the
/// correction for several pairs.
fn method_text(method: &Method, degrees_of_freedom: f64) -> String {
    let test = match method.estimate {
        Estimate::Mean => "t interval of the mean",
        Estimate::WelchDifference => "Welch's t interval",
        Estimate::PairedDifference => "paired t interval",
    };
    let correction = match method.correction {
        Correction::None => "no correction for several pairs".to_owned(),
        Correction::Bonferroni {
            comparisons,
            overall_confidence,
        } => format!(
            "Bonferroni over {comparisons} pairs for {}% overall",
            number(overall_confidence * 100.0)
        ),
    };
    format!(
        "{test}, two-sided, {} degrees of freedom, {correction}",
        number(degrees_of_freedom)
    )
}

fn short_score(score: ScoreKind) -> &'static str {
    match score {
        ScoreKind::FinalLoss => "final loss",
        ScoreKind::MeanLoss => "mean loss",
    }
}

pub(super) fn blocker_text(blocker: &Blocker, shown: &Shown<'_>) -> String {
    let a = shown.text(&blocker.a);
    let pair = match &blocker.b {
        Some(b) => format!("**{a}** and **{}**", shown.text(b)),
        None => format!("**{a}**"),
    };
    match &blocker.reason {
        BlockReason::DifferentData { a_sha256, b_sha256 } => format!(
            "{pair} were made on different data (checksums {} and {}).",
            short_hash(a_sha256),
            short_hash(b_sha256)
        ),
        BlockReason::DifferentSteps { a_steps, b_steps } => format!(
            "{pair} plan different numbers of steps ({a_steps} and {b_steps}), so the same step \
             means a different point in training."
        ),
        BlockReason::DifferentLoss { .. } => {
            format!("{pair} use a different loss, so their loss values are on different scales.")
        }
        BlockReason::InconsistentVariant { run_id, diff } => format!(
            "In variant {pair} the run {} differs from the first run in more than the seed: {} \
             The runs of one variant have to be repeats.",
            shown.text(run_id),
            markdown(&diff.describe(shown.options))
        ),
        BlockReason::NoLossPoints { run_id } => {
            format!(
                "In variant {pair} the run {} has no loss yet.",
                shown.text(run_id)
            )
        }
        BlockReason::NoCommonSteps {
            latest_first_step,
            earliest_last_step,
        } => format!(
            "{pair}: the runs have no usable range of steps in common (the latest first step is \
             {latest_first_step}, the earliest last step is {earliest_last_step})."
        ),
    }
}

pub(super) fn caveat_text(caveat: &Caveat, shown: &Shown<'_>) -> String {
    match caveat {
        Caveat::RunNotFinished {
            run_id,
            state,
            steps_done,
            planned_steps,
        } => {
            let state = match state {
                RunState::Finished => "finished",
                RunState::Failed => "failed",
                RunState::Cancelled => "paused",
                RunState::Incomplete => "not finished",
            };
            format!(
                "The run {} stopped at step {steps_done} of {planned_steps} ({state}). The comparison \
                 goes only as far as every run has come.",
                shown.text(run_id)
            )
        }
        Caveat::DifferentBatchSize {
            a,
            b,
            a_batch,
            b_batch,
        } => format!(
            "**{}** and **{}** use different batch sizes ({a_batch} and {b_batch}): a step covers \
             a different number of examples.",
            shown.text(a),
            shown.text(b)
        ),
        Caveat::DifferentDevice { a, b } => format!(
            "**{}** and **{}** ask for different kinds of device; results can differ in the last \
             digits.",
            shown.text(a),
            shown.text(b)
        ),
        Caveat::DifferentEngine { a, b } => format!(
            "**{}** and **{}** were computed by different engines or engine versions.",
            shown.text(a),
            shown.text(b)
        ),
        Caveat::NoSpread { a, b } => format!(
            "Of **{}** and **{}**, a variant gave exactly the same score in every run. Either the \
             seed does not change what the runs compute, or there are too few runs to see a \
             spread; no interval and no verdict are given for the pair.",
            shown.text(a),
            shown.text(b)
        ),
    }
}
