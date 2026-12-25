//! The inputs and options of a comparison, what blocks or qualifies it, and its whole result.

use super::results::Results;
use crate::{
    BlockUseChange, GroupStats, RunDiff, RunRecord, RunState, RunSummary, SettingChange, Smoothing,
    SourceChange,
};
use serde::{Deserialize, Serialize};

/// One variant of a training recipe and the runs made with it.
///
/// The runs of a variant are repeats: they differ in the seed and in nothing else. That is
/// what lets the spread between them stand for the luck of the seed.
#[derive(Debug, Clone, PartialEq)]
pub struct Variant {
    /// The name of the variant, unique in a comparison and not empty.
    pub label: String,
    /// The runs, at least one.
    pub runs: Vec<RunRecord>,
}

/// What one run is reduced to for the verdict.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScoreKind {
    /// The loss at the last step all runs have reached.
    FinalLoss,
    /// The mean loss over the steps all runs have in common: the area under the curve
    /// divided by the length of the range.
    MeanLoss,
}

/// How the runs of two different variants relate to each other. The seeds alone cannot tell:
/// the same seed can tie two runs together (the same initial weights, the same order of
/// batches) or mean nothing at all (a changed model draws its weights differently), so the
/// caller states it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Design {
    /// Not stated. A pair of variants that shares no seed is read as two independent groups;
    /// a pair that shares a seed gets no verdict, because it could be read either way.
    #[default]
    Unstated,
    /// The runs of different variants are independent of each other, even where they share
    /// a seed: the verdict rests on Welch's interval for the difference of the means.
    Independent,
    /// Runs of two variants with the same seed form a pair that shares whatever the seed
    /// decides: the verdict rests on the paired t interval of the differences within the
    /// pairs. Runs without a partner are left out and counted.
    PairedBySeed,
}

/// The options of a comparison. They come from the caller.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CompareOptions {
    /// The confidence of the intervals, above 0 and below 1. With several pairs of variants
    /// the risk `1 - confidence` is shared among the pairs (Bonferroni), so each pair is
    /// judged at a higher level; the level used is in [`Results::adjusted_confidence`].
    pub confidence: f64,
    /// The fewest runs each variant needs before a difference between variants is judged,
    /// at least 2. Below it the verdict is "not established".
    pub min_runs_per_variant: usize,
    /// What a run is reduced to for the verdict.
    pub score: ScoreKind,
    /// How the curves are smoothed before any value is read from them.
    pub smoothing: Smoothing,
    /// Steps at which the losses are listed side by side, besides the last common step.
    pub at_steps: Vec<u64>,
    /// How the runs of different variants relate; see [`Design`].
    #[serde(default)]
    pub design: Design,
}

impl CompareOptions {
    /// A confidence of 0.95, at least 3 runs per variant, the final loss as the score, no
    /// smoothing, no extra steps and no stated design ([`Design::Unstated`]): a caller that
    /// compares variants run with the same seeds has to say how they relate.
    pub fn standard() -> Self {
        Self {
            confidence: 0.95,
            min_runs_per_variant: 3,
            score: ScoreKind::FinalLoss,
            smoothing: Smoothing::None,
            at_steps: Vec::new(),
            design: Design::Unstated,
        }
    }
}

/// What a variant shows by itself.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VariantReport {
    /// The name of the variant.
    pub label: String,
    /// The summaries of its runs, ordered by seed and run id.
    pub runs: Vec<RunSummary>,
    /// The seeds of its runs, in the same order.
    pub seeds: Vec<u64>,
    /// Mean, spread and interval of the runs' scores. Only given if the runs could be
    /// compared at all.
    pub score: Option<GroupStats>,
}

/// How two variants differ in what they were made from. The seed is left out if either
/// variant has several runs, because then the seeds are the repeats, not the difference.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VariantDifference {
    /// The first variant.
    pub a: String,
    /// The second variant.
    pub b: String,
    /// What differs between the first run of each.
    pub diff: RunDiff,
}

/// Why runs cannot be compared.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum BlockReason {
    /// The runs were made on different data. The checksums are those of the data manifests.
    DifferentData {
        /// The checksum of the first variant's data.
        a_sha256: String,
        /// The checksum of the second variant's data.
        b_sha256: String,
    },
    /// The recipes plan a different number of steps.
    DifferentSteps {
        /// The steps of the first variant.
        a_steps: u64,
        /// The steps of the second variant.
        b_steps: u64,
    },
    /// The loss is not the same, so its values are on different scales.
    DifferentLoss {
        /// The change in the recipe, if another block or other parameters were chosen.
        change: Option<BlockUseChange>,
        /// The change in the source of the loss block, if it has one and it differs.
        source: Option<SourceChange>,
        /// The change of the training on preference pairs. Its loss is not that of the recipe,
        /// and it holds `beta` as a factor.
        preference: Option<SettingChange>,
    },
    /// A run of a variant differs from the first run of the variant in more than the seed
    /// (the device name and the safety profile are allowed to differ).
    InconsistentVariant {
        /// The run that differs.
        run_id: String,
        /// What differs from the first run of the variant.
        diff: RunDiff,
    },
    /// A run has no loss at all.
    NoLossPoints {
        /// The run.
        run_id: String,
    },
    /// The runs have no step in common, or only one where a range is needed.
    NoCommonSteps {
        /// The largest of the first steps of the runs.
        latest_first_step: u64,
        /// The smallest of the last steps of the runs.
        earliest_last_step: u64,
    },
}

/// A reason that stops the comparison of numbers.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Blocker {
    /// The variant concerned, or the first of the two variants concerned.
    pub a: String,
    /// The second variant, if the reason concerns a pair.
    pub b: Option<String>,
    /// The reason.
    pub reason: BlockReason,
}

/// Something to keep in mind when reading the numbers, which does not stop them.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Caveat {
    /// A run did not reach its last step or did not finish. The comparison goes up to the
    /// last step all runs reached.
    RunNotFinished {
        /// The run.
        run_id: String,
        /// How the run stands.
        state: RunState,
        /// The steps it reached.
        steps_done: u64,
        /// The steps its recipe plans.
        planned_steps: u64,
    },
    /// The batch sizes differ, so a step covers a different number of examples.
    DifferentBatchSize {
        /// The first variant.
        a: String,
        /// The second variant.
        b: String,
        /// The batch size of the first.
        a_batch: u32,
        /// The batch size of the second.
        b_batch: u32,
    },
    /// The recipes ask for different kinds of device; results can differ in the last digits.
    DifferentDevice {
        /// The first variant.
        a: String,
        /// The second variant.
        b: String,
    },
    /// The engines differ in name or version.
    DifferentEngine {
        /// The first variant.
        a: String,
        /// The second variant.
        b: String,
    },
    /// A variant of the pair gave exactly the same score in every run, so its spread is 0 and
    /// no interval can be formed; the pair gets no verdict. Either the seed does not change
    /// what the runs compute, or the runs say nothing about the spread.
    NoSpread {
        /// The first variant.
        a: String,
        /// The second variant.
        b: String,
    },
}

/// The result of comparing variants.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Comparison {
    /// The version of this format.
    pub schema_version: u32,
    /// The options the comparison was made with.
    pub options: CompareOptions,
    /// What each variant shows by itself, in the order they were given.
    pub variants: Vec<VariantReport>,
    /// How each pair of variants differs in what it was made from.
    pub differences: Vec<VariantDifference>,
    /// Reasons that stop the numbers. If there is any, `results` is `None`.
    pub blockers: Vec<Blocker>,
    /// Things to keep in mind.
    pub caveats: Vec<Caveat>,
    /// The numbers, if the runs can be compared.
    pub results: Option<Results>,
}
