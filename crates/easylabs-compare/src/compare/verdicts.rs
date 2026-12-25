//! The verdict on each pair of variants.
//!
//! A difference is only judged on a sufficient basis: each variant needs enough runs with
//! different seeds, every run of the pair has to have reached the end its recipe plans and
//! the scores have to be read there (a run of another variant that stopped early keeps the
//! verdict from being given, since the shared steps then end too soon; for the mean loss a
//! run of another variant that starts late does the same, since the shared steps then start
//! too late), the caller has
//! to say how runs with the same seed in two variants relate ([`Design`]), and the scores
//! need some spread. Then the scores are compared with Welch's interval for independent
//! groups, or with the paired t interval for runs paired by seed (see [`crate::stats`]), at
//! a level that takes the number of pairs into account: with several pairs the chance that
//! at least one looks different by luck grows, so the risk `1 - confidence` is shared
//! equally among the pairs (Bonferroni), which is simple and errs on the side of caution.
//! Whatever is missing is named in the verdict as data, and the observed difference is
//! still given, as what was seen.

use super::{
    checks::Group,
    results::{Judgement, NotEstablishedReason, PairVerdict, PairedMeans, RunScore},
    scores::ExactScores,
    types::{Caveat, CompareOptions, Design, ScoreKind},
};
use crate::{
    CompareError, Correction, RunState,
    exact::{Fraction, Fractions},
    stats::{
        Side, Tested, difference_of_means, mean_exact, mean_of_differences, paired_exact,
        welch_exact,
    },
};
use std::collections::{BTreeMap, BTreeSet};

/// The scores of the runs of one group, for the score the options ask for, in the order of
/// the runs of the group.
#[derive(Debug, Clone)]
pub(super) struct GroupScores {
    /// Each score rounded once to the nearest float, as the report shows it.
    pub values: Vec<f64>,
    /// Each score exactly: the statistics are computed from these.
    pub exact: Vec<Fraction>,
    /// Whether a score was rounded below the normal range of floats: such a score has
    /// fewer than 53 bits, and its rounding depends on the size of the values, not only
    /// on their ratios, so a verdict that shows it could change when all values are
    /// scaled.
    pub rounded_below_normal: bool,
}

impl GroupScores {
    /// The exact scores over one common divisor; `None` where the divisors are too
    /// different to be brought to one.
    pub(super) fn common(&self) -> Option<Fractions> {
        Fractions::common(&self.exact)
    }
}

/// The scores of the runs of each group.
pub(super) fn group_scores(
    groups: &[Group<'_>],
    run_scores: &[RunScore],
    exact: &[ExactScores],
    kind: ScoreKind,
) -> Result<Vec<GroupScores>, CompareError> {
    let single_step = || CompareError::Statistics {
        reason: "the common range is a single step, it has no mean loss",
    };
    let mut all = Vec::with_capacity(groups.len());
    for group in groups {
        let mut scores = GroupScores {
            values: Vec::new(),
            exact: Vec::new(),
            rounded_below_normal: false,
        };
        for (score, exact) in run_scores.iter().zip(exact) {
            if score.variant != group.label {
                continue;
            }
            let (value, fraction) = match kind {
                ScoreKind::FinalLoss => (score.final_loss, exact.final_loss.clone()),
                ScoreKind::MeanLoss => (
                    score.mean_loss.ok_or_else(single_step)?,
                    exact.mean_loss.clone().ok_or_else(single_step)?,
                ),
            };
            scores.rounded_below_normal |= fraction.round().lost_below_normal();
            scores.values.push(value);
            scores.exact.push(fraction);
        }
        all.push(scores);
    }
    Ok(all)
}

/// The level each pair is judged at, for `pairs` pairs.
pub(super) fn adjusted_confidence(confidence: f64, pairs: usize) -> f64 {
    if pairs <= 1 {
        confidence
    } else {
        1.0 - (1.0 - confidence) / pairs as f64
    }
}

/// The verdicts on every pair, and the cautions that came up on the way.
pub(super) fn judge(
    groups: &[Group<'_>],
    scores: &[GroupScores],
    options: &CompareOptions,
    (first_common_step, last_common_step): (u64, u64),
) -> Result<(Vec<PairVerdict>, f64, Vec<Caveat>), CompareError> {
    let pairs = groups.len() * (groups.len() - 1) / 2;
    let level = adjusted_confidence(options.confidence, pairs);
    let correction = if pairs > 1 {
        Correction::Bonferroni {
            comparisons: pairs,
            overall_confidence: options.confidence,
        }
    } else {
        Correction::None
    };
    let mut verdicts = Vec::with_capacity(pairs);
    let mut caveats = Vec::new();
    for first in 0..groups.len() {
        for second in first + 1..groups.len() {
            let pair = Pair {
                groups,
                scores,
                exact: Fractions::common(
                    &[&scores[first].exact[..], &scores[second].exact[..]].concat(),
                )
                .map(|both| {
                    let count = scores[first].exact.len();
                    (both.pick(0..count), both.pick(count..both.values.len()))
                }),
                options,
                level,
                correction,
                indices: (first, second),
                common: (first_common_step, last_common_step),
            };
            let verdict = pair.verdict()?;
            if matches!(
                verdict.judgement,
                Judgement::NotEstablished {
                    reason: NotEstablishedReason::NoSpread { .. }
                }
            ) {
                caveats.push(Caveat::NoSpread {
                    a: verdict.a.clone(),
                    b: verdict.b.clone(),
                });
            }
            verdicts.push(verdict);
        }
    }
    Ok((verdicts, level, caveats))
}

/// One pair of variants and what its verdict needs.
struct Pair<'a> {
    groups: &'a [Group<'a>],
    scores: &'a [GroupScores],
    /// The exact scores of the two groups over one common divisor; `None` where their
    /// divisors are too different to be brought to one.
    exact: Option<(Fractions, Fractions)>,
    options: &'a CompareOptions,
    level: f64,
    correction: Correction,
    indices: (usize, usize),
    /// The first and the last step all runs share.
    common: (u64, u64),
}

/// What the verdict rests on, besides the judgement itself.
struct Reading {
    judgement: Judgement,
    pairs: Option<usize>,
    left_out: usize,
    paired_means: Option<PairedMeans>,
}

impl Reading {
    fn not_established(reason: NotEstablishedReason) -> Self {
        Self {
            judgement: Judgement::NotEstablished { reason },
            pairs: None,
            left_out: 0,
            paired_means: None,
        }
    }
}

impl Pair<'_> {
    /// The exact scores of the two groups, or where they cannot be brought to one common
    /// divisor, the rounded scores, which then only give the numbers shown next to a
    /// verdict that is not given.
    fn numbers(&self) -> (Fractions, Fractions) {
        let (first, second) = self.indices;
        self.exact.clone().unwrap_or_else(|| {
            (
                Fractions::floats(&self.scores[first].values),
                Fractions::floats(&self.scores[second].values),
            )
        })
    }

    fn verdict(&self) -> Result<PairVerdict, CompareError> {
        let (first, second) = self.indices;
        let (a, b) = self.numbers();
        let (mean_a, mean_b) = (mean_exact(&a, "mean")?, mean_exact(&b, "mean")?);
        let shared_seeds = self.shared_seeds();
        let design = match self.options.design {
            Design::Unstated if shared_seeds.is_empty() => Design::Independent,
            stated => stated,
        };
        let reading = self.read(design, &shared_seeds)?;
        Ok(PairVerdict {
            a: self.groups[first].label.to_owned(),
            b: self.groups[second].label.to_owned(),
            score: self.options.score,
            n_a: a.values.len(),
            n_b: b.values.len(),
            mean_a,
            mean_b,
            observed_difference: difference_of_means(&a, &b)?,
            design,
            shared_seeds,
            pairs: reading.pairs,
            left_out: reading.left_out,
            paired_means: reading.paired_means,
            judgement: reading.judgement,
        })
    }

    /// The judgement and what it rests on, after every condition for a verdict is checked.
    fn read(&self, design: Design, shared_seeds: &[u64]) -> Result<Reading, CompareError> {
        let (first, second) = self.indices;
        let (a, b) = (&self.scores[first].values, &self.scores[second].values);
        let needed = self.options.min_runs_per_variant;
        if let Some(repeated) = [first, second]
            .into_iter()
            .find(|index| has_repeated_seeds(&self.groups[*index]))
        {
            return Ok(Reading::not_established(
                NotEstablishedReason::RepeatedSeeds {
                    variant: self.groups[repeated].label.to_owned(),
                },
            ));
        }
        if a.len() < needed || b.len() < needed {
            return Ok(Reading::not_established(NotEstablishedReason::TooFewRuns {
                needed,
            }));
        }
        let mut runs = self.unfinished_runs();
        if runs.is_empty() {
            runs = self.runs_that_cut_the_range_short();
        }
        if !runs.is_empty() {
            return Ok(Reading::not_established(
                NotEstablishedReason::RunsNotFinished { runs },
            ));
        }
        if self.options.score == ScoreKind::MeanLoss {
            let runs = self.runs_that_start_late();
            if !runs.is_empty() {
                return Ok(Reading::not_established(
                    NotEstablishedReason::RunsStartLate { runs },
                ));
            }
        }
        if self.scores[first].rounded_below_normal || self.scores[second].rounded_below_normal {
            let what = match self.options.score {
                ScoreKind::FinalLoss => "final loss above the smallest normal float",
                ScoreKind::MeanLoss => "mean loss above the smallest normal float",
            };
            return Ok(Reading::not_established(
                NotEstablishedReason::NotComputable { what: what.into() },
            ));
        }
        if self.exact.is_none() {
            return Ok(Reading::not_established(
                NotEstablishedReason::NotComputable {
                    what: "exact scores of runs logged at such different steps".into(),
                },
            ));
        }
        match design {
            Design::Unstated => Ok(Reading::not_established(
                NotEstablishedReason::DesignNotStated {
                    shared_seeds: shared_seeds.to_vec(),
                },
            )),
            Design::Independent => self.independent(),
            Design::PairedBySeed => self.paired(shared_seeds),
        }
    }

    fn independent(&self) -> Result<Reading, CompareError> {
        let (first, second) = self.indices;
        let (a, b) = self.numbers();
        let variants: Vec<String> = [(first, &a), (second, &b)]
            .into_iter()
            .filter(|(_, numbers)| numbers.is_constant())
            .map(|(index, _)| self.groups[index].label.to_owned())
            .collect();
        if !variants.is_empty() {
            return Ok(Reading::not_established(NotEstablishedReason::NoSpread {
                variants,
            }));
        }
        let judgement = self.decide(welch_exact(&a, &b, self.level))?;
        Ok(Reading {
            judgement,
            pairs: None,
            left_out: 0,
            paired_means: None,
        })
    }

    fn paired(&self, shared_seeds: &[u64]) -> Result<Reading, CompareError> {
        let (first, second) = self.indices;
        let by_seed = |index: usize| -> BTreeMap<u64, usize> {
            self.groups[index]
                .runs
                .iter()
                .enumerate()
                .map(|(position, run)| (run.recipe().seed, position))
                .collect()
        };
        let (a, b) = (by_seed(first), by_seed(second));
        let (left, right): (Vec<usize>, Vec<usize>) = shared_seeds
            .iter()
            .filter_map(|seed| Some((*a.get(seed)?, *b.get(seed)?)))
            .unzip();
        let (all_a, all_b) = self.numbers();
        let (left, right) = (all_a.pick(left), all_b.pick(right));
        let pairs = left.values.len();
        let left_out = a.len() + b.len() - 2 * pairs;
        let needed = self.options.min_runs_per_variant;
        let judgement = if pairs < needed {
            Judgement::NotEstablished {
                reason: NotEstablishedReason::TooFewPairs { needed, pairs },
            }
        } else {
            match paired_exact(&left, &right, self.level) {
                Err(CompareError::NoSpread { .. }) => Judgement::NotEstablished {
                    reason: NotEstablishedReason::NoSpreadOfDifferences,
                },
                result => self.decide(result)?,
            }
        };
        Ok(Reading {
            judgement,
            pairs: Some(pairs),
            left_out,
            paired_means: paired_means(&left, &right)?,
        })
    }

    /// The verdict an interval of the difference (second minus first) gives.
    fn decide(&self, result: Result<Tested, CompareError>) -> Result<Judgement, CompareError> {
        let Tested {
            interval: result,
            side,
        } = match result {
            Ok(result) => result,
            Err(CompareError::NotFiniteResult { what }) => {
                return Ok(Judgement::NotEstablished {
                    reason: NotEstablishedReason::NotComputable { what: what.into() },
                });
            }
            Err(error) => return Err(error),
        };
        let (first, second) = self.indices;
        let mut method = result.method;
        method.correction = self.correction;
        if side == Side::Unshown {
            return Ok(Judgement::NotEstablished {
                reason: NotEstablishedReason::NotComputable {
                    what: "interval apart from zero".into(),
                },
            });
        }
        Ok(if let Side::Below | Side::Above = side {
            let lower = if side == Side::Below { second } else { first };
            Judgement::Different {
                better: self.groups[lower].label.to_owned(),
                interval: result.interval,
                confidence: result.confidence,
                degrees_of_freedom: result.degrees_of_freedom,
                method,
            }
        } else if side == Side::Border {
            Judgement::NotEstablished {
                reason: NotEstablishedReason::AtTheBorder,
            }
        } else {
            Judgement::NoDifferenceShown {
                interval: result.interval,
                confidence: result.confidence,
                degrees_of_freedom: result.degrees_of_freedom,
                method,
            }
        })
    }

    /// The seeds both variants have, in rising order.
    fn shared_seeds(&self) -> Vec<u64> {
        let seeds = |index: usize| -> BTreeSet<u64> {
            self.groups[index]
                .runs
                .iter()
                .map(|run| run.recipe().seed)
                .collect()
        };
        let (first, second) = self.indices;
        seeds(first).intersection(&seeds(second)).copied().collect()
    }

    /// The runs of the pair that did not reach the last step their recipe plans.
    fn unfinished_runs(&self) -> Vec<String> {
        let (first, second) = self.indices;
        [first, second]
            .into_iter()
            .flat_map(|index| &self.groups[index].runs)
            .filter(|run| {
                let summary = run.summary();
                summary.state != RunState::Finished || summary.steps_done < run.recipe().steps
            })
            .map(|run| run.run_id().to_owned())
            .collect()
    }

    /// The runs of any variant that end before the last step every run of this pair
    /// reached, if the steps all runs share end there: the scores of this pair are then
    /// read before the end its runs reached, so a verdict on them would not be the one at
    /// the planned end. Empty if the shared steps reach the end of this pair.
    fn runs_that_cut_the_range_short(&self) -> Vec<String> {
        let (first, second) = self.indices;
        let last_step =
            |run: &&crate::RunRecord| run.curve().points().last().map_or(0, |point| point.step);
        let own_end = [first, second]
            .into_iter()
            .flat_map(|index| &self.groups[index].runs)
            .map(last_step)
            .min()
            .unwrap_or(0);
        if self.common.1 >= own_end {
            return Vec::new();
        }
        self.groups
            .iter()
            .flat_map(|group| &group.runs)
            .filter(|run| last_step(run) < own_end)
            .map(|run| run.run_id().to_owned())
            .collect()
    }
}

impl Pair<'_> {
    /// The runs of other variants whose first point lies after the first step every run
    /// of this pair has, if the steps all runs share start there: the mean loss of this
    /// pair is then read over a range that other runs chose. Empty if the shared steps
    /// start where this pair's do.
    fn runs_that_start_late(&self) -> Vec<String> {
        let (first, second) = self.indices;
        let first_step =
            |run: &&crate::RunRecord| run.curve().points().first().map_or(0, |point| point.step);
        let own_start = [first, second]
            .into_iter()
            .flat_map(|index| &self.groups[index].runs)
            .map(first_step)
            .max()
            .unwrap_or(0);
        if self.common.0 <= own_start {
            return Vec::new();
        }
        self.groups
            .iter()
            .flat_map(|group| &group.runs)
            .filter(|run| first_step(run) > own_start)
            .map(|run| run.run_id().to_owned())
            .collect()
    }
}

fn has_repeated_seeds(group: &Group<'_>) -> bool {
    let mut seen = BTreeSet::new();
    group.runs.iter().any(|run| !seen.insert(run.recipe().seed))
}

/// The means of the runs with a partner, and the mean of the differences within the pairs,
/// formed exactly as the paired interval forms it; `None` without a pair.
fn paired_means(left: &Fractions, right: &Fractions) -> Result<Option<PairedMeans>, CompareError> {
    if left.values.is_empty() {
        return Ok(None);
    }
    Ok(Some(PairedMeans {
        mean_a: mean_exact(left, "mean")?,
        mean_b: mean_exact(right, "mean")?,
        difference: mean_of_differences(left, right)?,
    }))
}
