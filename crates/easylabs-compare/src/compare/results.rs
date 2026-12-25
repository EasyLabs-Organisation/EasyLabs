//! The numbers and verdicts of a comparison.

use super::types::{Design, ScoreKind};
use crate::{Interval, Method};
use serde::{Deserialize, Serialize};

/// What one run scores.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RunScore {
    /// The variant of the run.
    pub variant: String,
    /// The run.
    pub run_id: String,
    /// The seed of the run.
    pub seed: u64,
    /// The loss at the last common step, after smoothing.
    pub final_loss: f64,
    /// Whether that value lies on a line between two points because the run has no point at
    /// exactly that step.
    pub final_interpolated: bool,
    /// The area under the loss curve over the common range; `None` if the range is a
    /// single step.
    pub area: Option<f64>,
    /// The area divided by the length of the range.
    pub mean_loss: Option<f64>,
}

/// The loss of a variant at one step: the mean over its runs.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StepValue {
    /// The variant.
    pub variant: String,
    /// The mean loss of the variant's runs at the step; `None` if the step is outside the
    /// common range.
    pub mean: Option<f64>,
    /// Whether a run had no point at exactly this step and its value was read from the line
    /// between its neighbours.
    pub interpolated: bool,
}

/// The losses of all variants at one step.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StepRow {
    /// The step.
    pub step: u64,
    /// One value per variant, in the order of the variants.
    pub values: Vec<StepValue>,
}

/// A stretch of steps over which one variant has the lowest loss.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LeadSpan {
    /// The first step of the stretch.
    pub from_step: u64,
    /// The last step of the stretch.
    pub to_step: u64,
    /// The variant with the lowest mean loss; `None` if two or more are exactly equal.
    pub leader: Option<String>,
}

/// Why a difference between two variants is not established.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum NotEstablishedReason {
    /// A variant has fewer runs than the options ask for. With one run each, whatever
    /// difference there is may be the seed alone.
    TooFewRuns {
        /// The runs each variant needs.
        needed: usize,
    },
    /// Two runs of a variant have the same seed, so they are not independent repeats.
    RepeatedSeeds {
        /// The variant.
        variant: String,
    },
    /// A variant gave exactly the same score in every run: its measured spread is 0, so the
    /// t interval is not defined and any certainty would be made up. The observed
    /// difference next to the verdict is real, but nothing says how sure it is.
    NoSpread {
        /// The variants without spread, one or both of the pair.
        variants: Vec<String>,
    },
    /// A run did not reach the last step its recipe plans, so the steps all runs share end
    /// before the end the runs of this pair reached, and a verdict there would not be the
    /// one planned. The runs named are the unfinished runs of the pair, or, if the pair
    /// finished, the runs of other variants that end early: a run of a third variant can
    /// keep a verdict from being given, never change it. The numbers up to the common end
    /// are still shown.
    RunsNotFinished {
        /// The runs that did not finish.
        runs: Vec<String>,
    },
    /// The score is the mean loss, and runs of other variants have their first point
    /// after the first step all runs of this pair share: the range the scores are read on
    /// then starts later than this pair allows, and a verdict there would rest on a part
    /// of the curves chosen by other runs. A run of another variant can keep a verdict
    /// from being given, never change it. The numbers over the shorter range are still
    /// shown.
    RunsStartLate {
        /// The runs of other variants that start after the first common step of the pair.
        runs: Vec<String>,
    },
    /// The variants share seeds and the options do not say whether runs with the same seed
    /// are independent or pairs ([`Design::Unstated`]).
    DesignNotStated {
        /// The seeds both variants have.
        shared_seeds: Vec<u64>,
    },
    /// The runs are read as pairs by seed, and there are fewer pairs than the options ask for.
    TooFewPairs {
        /// The pairs needed.
        needed: usize,
        /// The pairs there are.
        pairs: usize,
    },
    /// The runs are read as pairs by seed, and every pair differs by exactly the same
    /// amount: the spread of the differences is 0 and the t interval is not defined.
    NoSpreadOfDifferences,
    /// An end of the interval lies so close to 0 (within a relative 1e-8 of its half
    /// width) that the accuracy of its computation cannot tell on which side: the t
    /// quantile is the one number not computed exactly. Neither a difference nor its
    /// absence is claimed.
    AtTheBorder,
    /// The interval or a score could not be computed in floating point: it overflows; a
    /// score was rounded below the normal range of floats, where its rounding would depend
    /// on the size of the values; an end of an interval that lies on one side of zero
    /// would be shown as zero or beyond it once rounded; or the exact scores of the runs
    /// have divisors too different to be brought to one (widths between points that share
    /// no factor and need thousands of bits together), and the figures of each variant are
    /// then those of the scores rounded one by one.
    NotComputable {
        /// What could not be computed.
        what: String,
    },
}

/// The verdict on one pair of variants.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "verdict", rename_all = "snake_case", deny_unknown_fields)]
pub enum Judgement {
    /// A difference cannot be judged from these runs. The numbers next to it are what was
    /// seen, not what is proven.
    NotEstablished {
        /// Why not.
        reason: NotEstablishedReason,
    },
    /// The interval of the difference, computed on the exact scores of the runs, lies on
    /// one side of zero: the variants differ. Both ends as shown lie strictly on that side.
    /// Whether a variant may be called better takes more than that; see
    /// [`Comparison::reading`](super::Comparison::reading).
    Different {
        /// The variant with the lower loss.
        better: String,
        /// The interval of the difference of the mean scores, second minus first.
        interval: Interval,
        /// The confidence of the interval.
        confidence: f64,
        /// The degrees of freedom of the t quantile.
        degrees_of_freedom: f64,
        /// How the interval was computed.
        method: Method,
    },
    /// The interval of the difference holds zero: with these runs no difference can be
    /// shown. This is not proof that the variants are equal.
    NoDifferenceShown {
        /// The interval of the difference of the mean scores, second minus first.
        interval: Interval,
        /// The confidence of the interval.
        confidence: f64,
        /// The degrees of freedom of the t quantile.
        degrees_of_freedom: f64,
        /// How the interval was computed.
        method: Method,
    },
}

/// The means of the runs that entered a paired interval: the runs that have a partner with
/// the same seed in the other variant.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PairedMeans {
    /// The mean score of the first variant over its runs with a partner.
    pub mean_a: f64,
    /// The mean score of the second variant over its runs with a partner.
    pub mean_b: f64,
    /// The mean of the differences second minus first within the pairs; the interval is
    /// centred on it.
    pub difference: f64,
}
/// The verdict on one pair of variants, with the numbers it rests on.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PairVerdict {
    /// The first variant.
    pub a: String,
    /// The second variant.
    pub b: String,
    /// What the runs were reduced to.
    pub score: ScoreKind,
    /// The number of runs of the first variant.
    pub n_a: usize,
    /// The number of runs of the second variant.
    pub n_b: usize,
    /// The mean score of the first variant.
    pub mean_a: f64,
    /// The mean score of the second variant.
    pub mean_b: f64,
    /// The mean score of the second variant minus that of the first, as observed.
    pub observed_difference: f64,
    /// How the pair was read: as independent groups, as pairs by seed, or `Unstated` if the
    /// variants share seeds and the options do not say.
    pub design: Design,
    /// The seeds both variants have.
    pub shared_seeds: Vec<u64>,
    /// The pairs of runs with the same seed that entered the interval, when read as pairs.
    pub pairs: Option<usize>,
    /// The runs of the two variants that did not enter the interval: runs without a partner
    /// when read as pairs.
    pub left_out: usize,
    /// Read as pairs, the means of the runs that entered the interval; `None` for
    /// independent groups, where the interval is about `mean_a` and `mean_b`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub paired_means: Option<PairedMeans>,
    /// What follows from it.
    pub judgement: Judgement,
}

/// The numbers of a comparison. Only there if the runs can be compared.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Results {
    /// What the verdicts rest on.
    pub score: ScoreKind,
    /// The first step all runs have a loss for: the largest of their first steps.
    pub first_common_step: u64,
    /// The last step all runs have a loss for: the smallest of their last steps.
    pub last_common_step: u64,
    /// The score of every run, in the order of the variants, then seed, then run id.
    pub run_scores: Vec<RunScore>,
    /// The losses side by side at the steps asked for and at the last common step.
    pub at_steps: Vec<StepRow>,
    /// Who has the lowest loss where, over the steps every run has a point of its own for.
    pub leaders: Vec<LeadSpan>,
    /// How often the lead changed hands between the stretches of `leaders`.
    pub lead_changes: usize,
    /// The confidence each pair is judged at.
    pub adjusted_confidence: f64,
    /// One verdict per pair of variants, in the order (1,2), (1,3), ..., (2,3), ...
    pub verdicts: Vec<PairVerdict>,
}
