//! How an interval was computed, as data: what it is for, which spread formula and which
//! distribution it uses, whether it bounds both sides, and whether its level was raised
//! because several comparisons were made at once.

use serde::{Deserialize, Serialize};

/// What an interval is an interval of.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Estimate {
    /// The mean of one group of values.
    Mean,
    /// The difference of the means of two independent groups (Welch's interval with the
    /// Welch-Satterthwaite degrees of freedom).
    WelchDifference,
    /// The mean of the differences within pairs (the paired t interval, `pairs - 1`
    /// degrees of freedom).
    PairedDifference,
}

/// Which divisor a standard deviation uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SpreadFormula {
    /// The sample standard deviation: the divisor is `n - 1`, because the mean was taken
    /// from the same values.
    Sample,
}

/// The distribution the quantile of an interval comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Distribution {
    /// Student's t distribution, at the degrees of freedom stated next to the interval.
    StudentT,
}

/// Which sides an interval bounds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Sides {
    /// Both: the risk `1 - confidence` is split equally between the two tails.
    TwoSided,
}

/// Whether the level of an interval was raised because several comparisons were made.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Correction {
    /// No correction: the interval stands alone.
    None,
    /// Bonferroni: the risk `1 - overall_confidence` was shared equally among the
    /// comparisons made in one call. It does not protect against choosing afterwards among
    /// several calls, end points, scores or smoothings.
    Bonferroni {
        /// The number of comparisons the risk was shared among.
        comparisons: usize,
        /// The confidence asked for all comparisons together.
        overall_confidence: f64,
    },
}

/// How an interval was computed.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Method {
    /// What the interval is for.
    pub estimate: Estimate,
    /// The spread formula.
    pub spread: SpreadFormula,
    /// The distribution of the quantile.
    pub distribution: Distribution,
    /// The sides the interval bounds.
    pub sides: Sides,
    /// The correction for several comparisons.
    pub correction: Correction,
}

impl Method {
    /// The method of this crate for `estimate`: sample spread, Student's t, two-sided, with
    /// the given correction.
    pub fn of(estimate: Estimate, correction: Correction) -> Self {
        Self {
            estimate,
            spread: SpreadFormula::Sample,
            distribution: Distribution::StudentT,
            sides: Sides::TwoSided,
            correction,
        }
    }
}
