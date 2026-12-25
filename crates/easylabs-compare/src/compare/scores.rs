//! The numbers read from the curves: the common range, the score of each run, the losses
//! side by side, and who leads where.

use super::{
    checks::Group,
    results::{LeadSpan, RunScore, StepRow, StepValue},
};
use crate::{
    CompareError, LossCurve,
    error::finite,
    exact::{Fraction, Fractions},
    sum::compare_means,
};
use std::cmp::Ordering;

/// The curves of every run of every group, smoothed, in the order of the groups.
pub(super) type Curves = Vec<Vec<LossCurve>>;

/// The steps all curves have in common, or why there are none.
pub(super) enum Range {
    /// From the largest first step to the smallest last step.
    Common {
        /// The first step: the largest of the first steps, and the group that has it.
        first: (u64, usize),
        /// The last step: the smallest of the last steps, and the group that has it.
        last: (u64, usize),
    },
    /// The largest first step lies beyond the smallest last step.
    Empty {
        /// The largest of the first steps and the group that has it.
        latest_first: (u64, usize),
        /// The smallest of the last steps and the group that has it.
        earliest_last: (u64, usize),
    },
}

/// Finds the common range of non-empty curves.
pub(super) fn common_range(curves: &Curves) -> Range {
    let mut latest_first = (0, 0);
    let mut earliest_last = (u64::MAX, 0);
    for (group, runs) in curves.iter().enumerate() {
        for curve in runs {
            let points = curve.points();
            if let (Some(first), Some(last)) = (points.first(), points.last()) {
                if first.step > latest_first.0 {
                    latest_first = (first.step, group);
                }
                if last.step < earliest_last.0 {
                    earliest_last = (last.step, group);
                }
            }
        }
    }
    if latest_first.0 <= earliest_last.0 {
        Range::Common {
            first: latest_first,
            last: earliest_last,
        }
    } else {
        Range::Empty {
            latest_first,
            earliest_last,
        }
    }
}

fn missing() -> CompareError {
    CompareError::Statistics {
        reason: "a curve has no value inside the common range",
    }
}

/// The exact final loss of a run at `step`: the value of the curve there, over the width
/// of the steps between its neighbouring points (1 at a point of the curve).
fn exact_value(curve: &LossCurve, step: u64) -> Option<Fraction> {
    let (numerator, width) = curve.exact_value_at(step)?;
    Some(Fraction {
        numerator,
        shared: Vec::new(),
        own: vec![width],
    })
}

/// The scores of a run as exact numbers, for the statistics: nothing is rounded before
/// the result of a statistic is.
#[derive(Debug, Clone)]
pub(super) struct ExactScores {
    /// The final loss.
    pub final_loss: Fraction,
    /// The mean loss: the exact area over twice the length of the range and the widths of
    /// the steps around its two ends; `None` for a range of one step.
    pub mean_loss: Option<Fraction>,
}

/// The score of every run over the range `first..=last`, shown rounded, and as exact
/// numbers.
///
/// The area and the mean loss are computed exactly from the curve and rounded once, the
/// mean loss straight from the exact area, not from the rounded one.
pub(super) fn run_scores(
    groups: &[Group<'_>],
    curves: &Curves,
    first: u64,
    last: u64,
) -> Result<(Vec<RunScore>, Vec<ExactScores>), CompareError> {
    let mut scores = Vec::new();
    let mut exact = Vec::new();
    for (group, runs) in groups.iter().zip(curves) {
        for (run, curve) in group.runs.iter().zip(runs) {
            let end = curve.value_at(last).ok_or_else(missing)?;
            let final_loss = exact_value(curve, last).ok_or_else(missing)?;
            let (area, mean_loss) = match curve.exact_area(first, last) {
                Some((sum, widths)) => {
                    let area = sum.round(&[2, widths[0], widths[1]]);
                    let mean = Fraction {
                        numerator: sum,
                        shared: vec![2, last - first],
                        own: widths.to_vec(),
                    };
                    (
                        Some(finite(area.value, "area under the curve")?),
                        Some(mean),
                    )
                }
                None => (None, None),
            };
            let mean_value = match &mean_loss {
                Some(mean) => Some(finite(mean.round().value, "mean loss")?),
                None => None,
            };
            exact.push(ExactScores {
                final_loss,
                mean_loss,
            });
            scores.push(RunScore {
                variant: group.label.to_owned(),
                run_id: run.run_id().to_owned(),
                seed: run.recipe().seed,
                final_loss: end.value,
                final_interpolated: !end.exact,
                area,
                mean_loss: mean_value,
            });
        }
    }
    Ok((scores, exact))
}

/// The mean of the values of `curves` at `step`, exactly and rounded once. Where the
/// values have divisors too different to be brought to one (it takes widths between
/// points that share no factor and differ in thousands of bits), the mean of the values
/// rounded one by one.
fn mean_at(curves: &[LossCurve], step: u64, values: &[f64]) -> Result<f64, CompareError> {
    let exact: Option<Vec<Fraction>> = curves
        .iter()
        .map(|curve| exact_value(curve, step))
        .collect();
    match exact.as_deref().and_then(Fractions::common) {
        Some(numbers) => crate::stats::mean_exact(&numbers, "mean loss"),
        None => crate::sum::mean(values, "mean loss"),
    }
}

/// The losses side by side at the given steps and at `last`.
pub(super) fn step_rows(
    groups: &[Group<'_>],
    curves: &Curves,
    range: (u64, u64),
    asked: &[u64],
) -> Result<Vec<StepRow>, CompareError> {
    let mut steps: Vec<u64> = asked.to_vec();
    steps.push(range.1);
    steps.sort_unstable();
    steps.dedup();
    let mut rows = Vec::with_capacity(steps.len());
    for step in steps {
        let mut values = Vec::with_capacity(groups.len());
        for (group, runs) in groups.iter().zip(curves) {
            let inside = step >= range.0 && step <= range.1;
            let samples: Vec<_> = runs
                .iter()
                .filter_map(|curve| curve.value_at(step))
                .filter(|_| inside)
                .collect();
            let (mean, interpolated) = if samples.len() == runs.len() && inside {
                let values: Vec<f64> = samples.iter().map(|sample| sample.value).collect();
                (
                    Some(mean_at(runs, step, &values)?),
                    samples.iter().any(|sample| !sample.exact),
                )
            } else {
                (None, false)
            };
            values.push(StepValue {
                variant: group.label.to_owned(),
                mean,
                interpolated,
            });
        }
        rows.push(StepRow { step, values });
    }
    Ok(rows)
}

/// Who has the lowest mean loss at each step that every run has a point of its own for,
/// merged into stretches. Also the number of changes between stretches.
pub(super) fn leaders(
    groups: &[Group<'_>],
    curves: &Curves,
    range: (u64, u64),
) -> Result<(Vec<LeadSpan>, usize), CompareError> {
    let Some(base) = curves.first().and_then(|runs| runs.first()) else {
        return Ok((Vec::new(), 0));
    };
    let shared = base
        .points()
        .iter()
        .map(|point| point.step)
        .filter(|step| *step >= range.0 && *step <= range.1)
        .filter(|step| {
            curves.iter().flatten().all(|curve| {
                curve
                    .points()
                    .binary_search_by_key(step, |p| p.step)
                    .is_ok()
            })
        });
    let mut spans: Vec<(Option<usize>, u64, u64)> = Vec::new();
    for step in shared {
        let mut groups_at = Vec::with_capacity(curves.len());
        for runs in curves {
            let values: Vec<f64> = runs
                .iter()
                .filter_map(|curve| curve.value_at(step))
                .map(|sample| sample.value)
                .collect();
            if values.is_empty() || values.iter().any(|value| !value.is_finite()) {
                return Err(CompareError::NotFiniteResult { what: "mean loss" });
            }
            groups_at.push(values);
        }
        // The means are compared exactly, not after rounding: two means that round to the
        // same float but differ have a leader, and rounding never swaps two means.
        let mut lowest = vec![0];
        for index in 1..groups_at.len() {
            match compare_means(&groups_at[index], &groups_at[lowest[0]]) {
                Ordering::Less => lowest = vec![index],
                Ordering::Equal => lowest.push(index),
                Ordering::Greater => {}
            }
        }
        let leader = match lowest[..] {
            [only] => Some(only),
            _ => None,
        };
        match spans.last_mut() {
            Some(span) if span.0 == leader => span.2 = step,
            _ => spans.push((leader, step, step)),
        }
    }
    let changes = spans.len().saturating_sub(1);
    let spans = spans
        .into_iter()
        .map(|(leader, from_step, to_step)| LeadSpan {
            from_step,
            to_step,
            leader: leader.map(|index| groups[index].label.to_owned()),
        })
        .collect();
    Ok((spans, changes))
}
