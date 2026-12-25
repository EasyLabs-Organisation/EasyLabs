//! Repeats of one recipe with different seeds: what a group of such runs says about one
//! measured value, such as the loss on held-out data at the end, and whether two groups
//! differ in it.
//!
//! Why several seeds. The seed decides the starting weights and the order of the batches.
//! Two runs of the same recipe with different seeds end at different losses, so a single run
//! cannot tell whether a result belongs to the recipe or to the luck of its seed. A group of
//! runs that differ only in the seed shows both: the mean is the best guess for the recipe,
//! and the spread between the runs is the size of the luck.
//!
//! What a summary states, and what it refuses to state.
//!
//! - Only runs with a finite measured value are counted. Every other run of the group is
//!   named with its reason ([`LeftOutReason`]): not finished, failed, not measured, or a value
//!   that is not finite (NaN or infinite), which is reported and never averaged. A summary
//!   with a run left out is marked as incomplete; no run is ever left out silently.
//! - The spread is the sample standard deviation (divisor `n - 1`). With one counted run there
//!   is no spread at all: the summary says so instead of stating 0.
//! - The interval of the mean is the Student t interval with `n - 1` degrees of freedom,
//!   `mean ± t · s / √n` ([`crate::describe`]). It is only given from
//!   [`MIN_RUNS_FOR_INTERVAL`] counted runs on: with two runs the t quantile at 95 % is 12.7,
//!   so the interval would mostly show how little two runs say. Below that, and where every
//!   counted run has the same value, the summary names the reason instead.
//!
//! Two groups are compared on the same value by [`compare_seed_groups`]: paired by seed when
//! both groups have exactly the same seeds (runs with the same seed share their starting
//! weights and batches, as far as the recipes allow, and the paired t interval of
//! [`crate::paired`] uses that), and as independent groups with Welch's interval of
//! [`crate::welch`] when they share no seed. [`design_for_seed_groups`] makes the same choice
//! for a comparison of the loss curves with [`crate::compare`]. The values of both groups have
//! to be numbers of the same thing: losses measured in different ways ([`LossMeasure`]) differ
//! for that reason alone, so there is no verdict on them.
//!
//! Where 0 lies is decided before the interval is rounded, as in [`crate::compare`]: an end
//! too close to 0 to tell its side gives no verdict ([`SeedNotJudged::AtTheBorder`]). The
//! confidence holds for one comparison. A caller that compares many groups, or the same
//! ones on several values, and picks from the results finds a difference by luck more often
//! than the confidence says; it has to raise the confidence and say so.

use crate::{
    CompareError, CompareLimits, Design, DifferenceInterval, Interval, describe,
    exact::Fractions,
    stats::{Side, paired_exact, welch_exact},
};
use easylabs_ir::LossMeasure;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// The fewest counted runs a summary needs for an interval of the mean.
pub const MIN_RUNS_FOR_INTERVAL: usize = 3;

/// Where a run of a group stands, when it has no value to count.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SeedRunState {
    /// The run of this seed has not been started yet.
    NotStarted,
    /// A job works on the run now.
    Running,
    /// The run stopped without a final event; it can be continued.
    Interrupted,
    /// The run was stopped on request; it can be continued.
    Cancelled,
    /// The run stopped with an error.
    Failed,
    /// The files of the run cannot be read or contradict each other.
    Damaged,
}

/// What is known of one run of a group.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum SeedOutcome {
    /// The run is finished and its value was measured. A value that is not finite is
    /// reported, not counted.
    Measured {
        /// The measured value.
        value: f64,
    },
    /// The run is not finished.
    NotFinished {
        /// Where it stands.
        state: SeedRunState,
    },
    /// The run is finished, but its value could not be measured.
    NotMeasured {
        /// The code of the error that stopped the measurement.
        code: String,
    },
}

/// One run of a group: its seed, its name and what is known of it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SeedRun {
    /// The seed of the run.
    pub seed: u64,
    /// The name of the run; empty for a run that was not started yet.
    pub run_id: String,
    /// What is known of it.
    pub outcome: SeedOutcome,
}

/// A run whose value is counted.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CountedRun {
    /// The seed of the run.
    pub seed: u64,
    /// The name of the run.
    pub run_id: String,
    /// Its value.
    pub value: f64,
}

/// Why a run of a group is not counted.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum LeftOutReason {
    /// The run is not finished.
    NotFinished {
        /// Where it stands.
        state: SeedRunState,
    },
    /// The run is finished, but its value could not be measured.
    NotMeasured {
        /// The code of the error that stopped the measurement.
        code: String,
    },
    /// The measured value is not a finite number.
    NotFinite {
        /// The value as text: `NaN`, `inf` or `-inf`.
        value: String,
    },
}

/// A run that is not counted, and why.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LeftOutRun {
    /// The seed of the run.
    pub seed: u64,
    /// The name of the run; empty for a run that was not started yet.
    pub run_id: String,
    /// Why it is not counted.
    pub reason: LeftOutReason,
}

/// Why a summary has no spread or no interval.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum SeedNoInterval {
    /// No run of the group has a value to count.
    NoRuns,
    /// One run is counted: there is no spread to measure.
    SingleRun,
    /// Fewer runs are counted than an interval needs ([`MIN_RUNS_FOR_INTERVAL`]).
    TooFewRuns {
        /// The runs counted.
        counted: usize,
        /// The runs an interval needs.
        needed: usize,
    },
    /// Every counted run has the same value, so the spread is 0 and the t interval is not
    /// defined.
    NoSpread,
}

/// What a group of runs says about one value.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SeedSummary {
    /// The number of runs of the group, counted or not.
    pub runs: usize,
    /// The counted runs, by rising seed.
    pub counted: Vec<CountedRun>,
    /// The runs that are not counted, by rising seed, each with its reason.
    pub left_out: Vec<LeftOutRun>,
    /// The mean of the counted values; none if no run is counted.
    pub mean: Option<f64>,
    /// The sample standard deviation of the counted values (divisor `n - 1`); none with
    /// fewer than two counted runs, never 0 for a single run.
    pub std_dev: Option<f64>,
    /// The interval of the mean at `confidence`; none with fewer than
    /// [`MIN_RUNS_FOR_INTERVAL`] counted runs or without spread.
    pub interval: Option<Interval>,
    /// Why `std_dev` or `interval` is none.
    pub no_interval: Option<SeedNoInterval>,
    /// The smallest counted value.
    pub min: Option<f64>,
    /// The largest counted value.
    pub max: Option<f64>,
    /// The confidence of the interval.
    pub confidence: f64,
}

impl SeedSummary {
    /// Whether every run of the group is counted.
    pub fn is_complete(&self) -> bool {
        self.left_out.is_empty()
    }

    /// The seeds of the group, counted or not, rising.
    pub fn seeds(&self) -> BTreeSet<u64> {
        self.counted
            .iter()
            .map(|run| run.seed)
            .chain(self.left_out.iter().map(|run| run.seed))
            .collect()
    }

    /// Half the width of the interval, the `x` of `mean ± x`; none without an interval.
    pub fn half_width(&self) -> Option<f64> {
        let interval = self.interval?;
        Some((interval.high - interval.low) / 2.0)
    }
}

/// `value` as text, for a value that is not finite.
fn not_finite_text(value: f64) -> String {
    if value.is_nan() {
        "NaN".to_owned()
    } else if value > 0.0 {
        "inf".to_owned()
    } else {
        "-inf".to_owned()
    }
}

/// Checks the runs of a group: at least one, at most `limits.max_runs`, no seed and no run
/// name twice. A run that was not started has an empty name, which may repeat.
fn check_group(runs: &[SeedRun], limits: &CompareLimits) -> Result<(), CompareError> {
    if runs.is_empty() {
        return Err(CompareError::EmptySeedGroup);
    }
    if runs.len() > limits.max_runs {
        return Err(CompareError::TooManyRuns {
            found: runs.len(),
            maximum: limits.max_runs,
        });
    }
    let mut seeds = BTreeSet::new();
    let mut names = BTreeSet::new();
    for run in runs {
        if !seeds.insert(run.seed) {
            return Err(CompareError::DuplicateSeed { seed: run.seed });
        }
        if !run.run_id.is_empty() && !names.insert(run.run_id.as_str()) {
            return Err(CompareError::DuplicateRun {
                run_id: crate::text::preview(&run.run_id),
            });
        }
    }
    Ok(())
}

/// Summarizes one value over the runs of a group that differ only in their seed: mean,
/// spread and the interval of the mean at `confidence`, with every run that is not counted
/// named. See the module text for the rules.
///
/// Fails for a group without runs, with more runs than `limits.max_runs`, with a seed or a
/// run name twice, with a confidence that is not between 0 and 1, and where a sum overflows.
pub fn summarize_seeds(
    runs: &[SeedRun],
    confidence: f64,
    limits: &CompareLimits,
) -> Result<SeedSummary, CompareError> {
    crate::stats::check_confidence(confidence)?;
    check_group(runs, limits)?;
    let mut ordered: Vec<&SeedRun> = runs.iter().collect();
    ordered.sort_by_key(|run| run.seed);
    let mut counted = Vec::new();
    let mut left_out = Vec::new();
    for run in ordered {
        let left = |reason| LeftOutRun {
            seed: run.seed,
            run_id: run.run_id.clone(),
            reason,
        };
        match &run.outcome {
            SeedOutcome::Measured { value } if value.is_finite() => counted.push(CountedRun {
                seed: run.seed,
                run_id: run.run_id.clone(),
                value: *value,
            }),
            SeedOutcome::Measured { value } => left_out.push(left(LeftOutReason::NotFinite {
                value: not_finite_text(*value),
            })),
            SeedOutcome::NotFinished { state } => {
                left_out.push(left(LeftOutReason::NotFinished { state: *state }));
            }
            SeedOutcome::NotMeasured { code } => {
                left_out.push(left(LeftOutReason::NotMeasured { code: code.clone() }));
            }
        }
    }
    let values: Vec<f64> = counted.iter().map(|run| run.value).collect();
    let mut summary = SeedSummary {
        runs: runs.len(),
        counted,
        left_out,
        mean: None,
        std_dev: None,
        interval: None,
        no_interval: Some(SeedNoInterval::NoRuns),
        min: None,
        max: None,
        confidence,
    };
    if values.is_empty() {
        return Ok(summary);
    }
    let stats = describe(&values, confidence)?;
    summary.mean = Some(stats.mean);
    summary.min = Some(stats.min);
    summary.max = Some(stats.max);
    summary.std_dev = stats.std_dev;
    let n = values.len();
    summary.no_interval = if n == 1 {
        Some(SeedNoInterval::SingleRun)
    } else if Fractions::floats(&values).is_constant() {
        Some(SeedNoInterval::NoSpread)
    } else if n < MIN_RUNS_FOR_INTERVAL {
        Some(SeedNoInterval::TooFewRuns {
            counted: n,
            needed: MIN_RUNS_FOR_INTERVAL,
        })
    } else {
        None
    };
    if summary.no_interval.is_none() {
        summary.interval = stats.interval;
    }
    Ok(summary)
}

/// How the runs of two different variants relate, for a comparison of two groups that
/// differ only in their seeds within each group: paired by seed where both groups have
/// exactly the same seeds, independent where they share none, and not stated where they
/// share some seeds but not all, since then neither reading covers every run.
pub fn design_for_seed_groups(a: &BTreeSet<u64>, b: &BTreeSet<u64>) -> Design {
    if !a.is_empty() && a == b {
        Design::PairedBySeed
    } else if a.is_disjoint(b) {
        Design::Independent
    } else {
        Design::Unstated
    }
}

/// Why two groups were not judged.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum SeedNotJudged {
    /// Some of the runs learned from preference pairs, the others from the loss of their
    /// recipe.
    PairsAndLoss,
    /// The values are losses of different blocks, or of one block with different settings or
    /// in different versions.
    DifferentLoss,
    /// The values were measured on different data, such as another part of a dataset.
    DifferentData,
    /// A run of the first or second group is not counted; the verdict waits until every run
    /// is.
    Incomplete,
    /// The groups share some seeds but not all, so they are neither pairs nor independent.
    PartlySharedSeeds,
    /// A group has fewer counted runs (or pairs) than [`MIN_RUNS_FOR_INTERVAL`].
    TooFewRuns {
        /// The runs or pairs there are.
        counted: usize,
        /// The runs or pairs a verdict needs.
        needed: usize,
    },
    /// The values (or the differences of the pairs) have no spread, so no interval can be
    /// formed.
    NoSpread,
    /// An end of the interval lies so close to 0 that the accuracy of the computation cannot
    /// tell on which side, or it rounds to 0. Neither a difference nor its absence is
    /// claimed.
    AtTheBorder,
}

/// Whether two groups differ in a value.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SeedGroupComparison {
    /// How the runs of the two groups were read.
    pub design: Design,
    /// The interval of the difference second minus first, if one could be formed.
    pub difference: Option<DifferenceInterval>,
    /// Whether the interval lies wholly above or below 0: then the groups differ at the
    /// confidence of the interval. None without an interval, and where an end of it lies too
    /// close to 0.
    pub differ: Option<bool>,
    /// Why there is no verdict.
    pub not_judged: Option<SeedNotJudged>,
}

/// Why values measured as `measures` say cannot be compared; none if all were measured in the
/// same way.
fn measured_otherwise(measures: &[LossMeasure]) -> Option<SeedNotJudged> {
    let (first, others) = measures.split_first()?;
    let any = |differs: fn(&LossMeasure, &LossMeasure) -> bool| {
        others.iter().any(|other| differs(first, other))
    };
    if any(|a, b| a.from_pairs != b.from_pairs) {
        Some(SeedNotJudged::PairsAndLoss)
    } else if any(|a, b| a.loss != b.loss || a.loss_sha256 != b.loss_sha256) {
        Some(SeedNotJudged::DifferentLoss)
    } else if any(|a, b| a.data_sha256 != b.data_sha256) {
        Some(SeedNotJudged::DifferentData)
    } else {
        None
    }
}

/// Compares the values of two group summaries: the interval of the difference `b - a` at
/// `confidence`, paired by seed or for independent groups as [`design_for_seed_groups`]
/// chooses. `measures` says of every counted run of both groups how its value was measured;
/// there is no verdict unless all were measured in the same way. A verdict needs
/// every run of both groups counted and at least [`MIN_RUNS_FOR_INTERVAL`] runs (or pairs);
/// otherwise the result names why it has none.
/// `confidence` holds for this one comparison and is not adjusted for others; see the module
/// text.
pub fn compare_seed_groups(
    a: &SeedSummary,
    b: &SeedSummary,
    measures: &[LossMeasure],
    confidence: f64,
) -> Result<SeedGroupComparison, CompareError> {
    crate::stats::check_confidence(confidence)?;
    let design = design_for_seed_groups(&a.seeds(), &b.seeds());
    let not_judged = |design, reason| SeedGroupComparison {
        design,
        difference: None,
        differ: None,
        not_judged: Some(reason),
    };
    if let Some(reason) = measured_otherwise(measures) {
        return Ok(not_judged(design, reason));
    }
    if !a.is_complete() || !b.is_complete() {
        return Ok(not_judged(design, SeedNotJudged::Incomplete));
    }
    let values = |summary: &SeedSummary| -> Vec<f64> {
        summary.counted.iter().map(|run| run.value).collect()
    };
    let (first, second) = (values(a), values(b));
    let counted = first.len().min(second.len());
    if design == Design::Unstated {
        return Ok(not_judged(design, SeedNotJudged::PartlySharedSeeds));
    }
    if counted < MIN_RUNS_FOR_INTERVAL {
        return Ok(not_judged(
            design,
            SeedNotJudged::TooFewRuns {
                counted,
                needed: MIN_RUNS_FOR_INTERVAL,
            },
        ));
    }
    // Both summaries list their counted runs by rising seed, so with the same seeds the
    // values stand in pairs already.
    let (first, second) = (Fractions::floats(&first), Fractions::floats(&second));
    let tested = match design {
        Design::PairedBySeed => paired_exact(&first, &second, confidence),
        _ => welch_exact(&first, &second, confidence),
    };
    match tested {
        Ok(tested) => {
            let differ = match tested.side {
                Side::Below | Side::Above => Some(true),
                Side::Inside => Some(false),
                Side::Border | Side::Unshown => None,
            };
            Ok(SeedGroupComparison {
                design,
                differ,
                difference: Some(tested.interval),
                not_judged: differ.is_none().then_some(SeedNotJudged::AtTheBorder),
            })
        }
        Err(CompareError::NoSpread { .. }) => Ok(not_judged(design, SeedNotJudged::NoSpread)),
        Err(other) => Err(other),
    }
}
