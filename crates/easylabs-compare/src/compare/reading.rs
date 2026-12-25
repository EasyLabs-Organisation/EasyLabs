//! How the verdict on a pair is told to a person: the one rule for every place that shows
//! it, the report and the window alike.
//!
//! The interval of a difference narrows with every run, so with enough runs it leaves zero
//! out even where the difference is small against the luck of a single seed. A variant is
//! called better only where the difference is also larger than the spread between the seeds
//! of either variant.

use super::{
    results::{Judgement, NotEstablishedReason, PairVerdict},
    types::Comparison,
};
use crate::GroupStats;

/// How the verdict on one pair is to be read.
#[derive(Debug, Clone, PartialEq)]
pub enum Reading {
    /// No verdict, and why.
    NotEstablished {
        /// Why not.
        reason: NotEstablishedReason,
    },
    /// The interval lies on one side of zero, and the difference is larger than the spread
    /// between the seeds of either variant.
    Better {
        /// The variant with the lower loss.
        better: String,
    },
    /// The interval lies on one side of zero, but the difference is not larger than the
    /// spread between the seeds of a variant: no variant is called better.
    WithinSpread {
        /// The larger standard deviation of the two variants; `None` if neither has one.
        spread: Option<f64>,
    },
    /// With these runs no difference can be shown; that does not make the variants equal.
    NoDifferenceShown,
}

/// The numbers a verdict on a pair is told with. [`Comparison::reading`] decides with `gap`
/// and `spread`, so whoever shows them shows what the verdict was given on.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PairNumbers {
    /// How far the two variants lie apart: the size of [`PairVerdict::difference_judged`].
    pub gap: f64,
    /// The larger standard deviation of the two variants, over all their runs; `None` if
    /// neither has one. A variant is called better only where `gap` is larger.
    pub spread: Option<f64>,
    /// How far two runs of the same variant lie apart at most: the larger distance from the
    /// lowest to the highest score of the two variants; `None` if neither has two runs. It
    /// decides nothing, and with many runs it can be larger than the gap of a variant that
    /// is rightly called better.
    pub within: Option<f64>,
}

impl PairVerdict {
    /// The difference, second minus first, that the interval of the pair is about: read as
    /// pairs by seed, the mean difference within the pairs; otherwise the difference of the
    /// means over all runs.
    pub fn difference_judged(&self) -> f64 {
        self.paired_means
            .map_or(self.observed_difference, |means| means.difference)
    }
}

impl Comparison {
    /// How the verdict on `pair`, one of [`Results::verdicts`](super::Results::verdicts) of
    /// this comparison, is to be read. Whoever shows a verdict shows this, not the bare
    /// [`Judgement`].
    pub fn reading(&self, pair: &PairVerdict) -> Reading {
        let better = match &pair.judgement {
            Judgement::NotEstablished { reason } => {
                return Reading::NotEstablished {
                    reason: reason.clone(),
                };
            }
            Judgement::NoDifferenceShown { .. } => return Reading::NoDifferenceShown,
            Judgement::Different { better, .. } => better,
        };
        let numbers = self.numbers(pair);
        match numbers.spread {
            Some(spread) if numbers.gap > spread => Reading::Better {
                better: better.clone(),
            },
            // Without a spread there is no footing for a winner.
            spread => Reading::WithinSpread { spread },
        }
    }

    /// The numbers to tell the verdict on `pair` with, one of
    /// [`Results::verdicts`](super::Results::verdicts) of this comparison.
    pub fn numbers(&self, pair: &PairVerdict) -> PairNumbers {
        let scores: Vec<&GroupStats> = self
            .variants
            .iter()
            .filter(|variant| variant.label == pair.a || variant.label == pair.b)
            .filter_map(|variant| variant.score.as_ref())
            .collect();
        PairNumbers {
            gap: pair.difference_judged().abs(),
            spread: scores
                .iter()
                .filter_map(|score| score.std_dev)
                .reduce(f64::max),
            within: scores
                .iter()
                .filter(|score| score.n > 1)
                .map(|score| score.max - score.min)
                .reduce(f64::max),
        }
    }
}
