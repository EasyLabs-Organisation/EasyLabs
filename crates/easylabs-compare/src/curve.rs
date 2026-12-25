//! The loss curve of a run: a list of points on rising steps.

use crate::{CompareError, Smoothing, decimate, exact::Exact, smoothing};
use serde::{Deserialize, Serialize};

/// One point of a loss curve.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CurvePoint {
    /// The number of training steps done.
    pub step: u64,
    /// The loss at that step. Always a finite number inside a [`LossCurve`].
    pub value: f64,
}

/// How a curve is prepared for display.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CurveOptions {
    /// How the curve is smoothed first.
    pub smoothing: Smoothing,
    /// The most points to return, at least 4. None keeps every point.
    pub max_points: Option<usize>,
}

impl CurveOptions {
    /// Every point, unsmoothed.
    pub fn none() -> Self {
        Self {
            smoothing: Smoothing::None,
            max_points: None,
        }
    }
}

/// A value read from a curve.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sample {
    /// The value.
    pub value: f64,
    /// Whether the curve has a point at exactly this step. If not, the value lies on the
    /// straight line between the two neighbouring points.
    pub exact: bool,
}

/// A loss curve: finite values on strictly rising steps.
///
/// The rule is checked when the curve is made, so everything built on a curve can rely on it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct LossCurve {
    points: Vec<CurvePoint>,
}

impl LossCurve {
    /// Makes a curve from points. Fails with [`CompareError::InvalidCurve`] if a value is
    /// not finite or a step does not rise above the one before.
    pub fn new(points: Vec<CurvePoint>) -> Result<Self, CompareError> {
        for (index, point) in points.iter().enumerate() {
            let reason = if !point.value.is_finite() {
                Some("the value is not a finite number")
            } else if index > 0 && points[index - 1].step >= point.step {
                Some("the step does not rise above the step before")
            } else {
                None
            };
            if let Some(reason) = reason {
                return Err(CompareError::InvalidCurve {
                    point: index + 1,
                    reason,
                });
            }
        }
        Ok(Self { points })
    }

    /// The points, on rising steps.
    pub fn points(&self) -> &[CurvePoint] {
        &self.points
    }

    /// The lowest point; the first one if several have the same value.
    pub fn minimum(&self) -> Option<CurvePoint> {
        self.points.iter().copied().reduce(|best, point| {
            if point.value < best.value {
                point
            } else {
                best
            }
        })
    }

    /// The value at `step`: the stored value if the curve has a point there, otherwise the
    /// value on the straight line between the neighbouring points, rounded once from the
    /// exact value on that line. `None` outside the range from the first to the last step.
    pub fn value_at(&self, step: u64) -> Option<Sample> {
        let (numerator, width, exact) = self.exact_at(step)?;
        // A stored value is returned as it is, the sign of a zero included.
        let value = match exact {
            true => self.points[self.points.partition_point(|point| point.step < step)].value,
            false => numerator.round(&[width]).value,
        };
        Some(Sample { value, exact })
    }

    /// The value at `step` as an exact numerator and the whole width it is divided by;
    /// `None` outside the range of the curve.
    pub(crate) fn exact_value_at(&self, step: u64) -> Option<(Exact, u64)> {
        let (numerator, width, _) = self.exact_at(step)?;
        Some((numerator, width))
    }

    /// The value at `step` as an exact numerator and a whole width it is divided by, and
    /// whether the curve has a point there. Between two points the line is
    /// `(before * (after.step - step) + after * (step - before.step)) / (after.step -
    /// before.step)`, which needs no difference of the values and so never overflows.
    fn exact_at(&self, step: u64) -> Option<(Exact, u64, bool)> {
        let after = self.points.partition_point(|point| point.step < step);
        let found = *self.points.get(after)?;
        if found.step == step {
            return Some((Exact::sum([found.value]), 1, true));
        }
        let before = *self.points.get(after.checked_sub(1)?)?;
        let mut numerator = Exact::default();
        numerator.add_times(before.value, found.step - step);
        numerator.add_times(found.value, step - before.step);
        Some((numerator, found.step - before.step, false))
    }

    /// The area under the curve from step `from` to step `to`, with the curve read as
    /// straight lines between its points (the trapezoid rule). `None` unless `from < to` and
    /// both lie inside the range of the curve. The area is computed exactly, the ends
    /// between two points included, and rounded once, ties to even: it does not depend on
    /// the order of anything, a value next to the smallest float is never halved away, two
    /// curves with the same exact area get the same number, and scaling every value by a
    /// power of two scales the area by exactly that power, as long as the area stays in the
    /// normal range of floats. An area beyond the largest float is infinite; callers check
    /// it.
    pub fn area(&self, from: u64, to: u64) -> Option<f64> {
        let (sum, widths) = self.exact_area(from, to)?;
        Some(sum.round(&[2, widths[0], widths[1]]).value)
    }

    /// The area from `from` to `to` as an exact numerator and the widths `w` of the steps
    /// around the two ends: the area is the numerator divided by `2 * w[0] * w[1]`. A width
    /// is 1 where the end is a point of the curve.
    pub(crate) fn exact_area(&self, from: u64, to: u64) -> Option<(Exact, [u64; 2])> {
        if from >= to {
            return None;
        }
        let (start, start_width, _) = self.exact_at(from)?;
        let (end, end_width, _) = self.exact_at(to)?;
        let first_inside = self.points.partition_point(|point| point.step <= from);
        let end_inside = self.points.partition_point(|point| point.step < to);
        let inside = &self.points[first_inside..end_inside];
        // Twice the area, times both widths of the ends: each trapezoid adds its width
        // times the sum of its two ends.
        let mut between = Exact::default();
        for pair in inside.windows(2) {
            let width = pair[1].step - pair[0].step;
            between.add_times(pair[0].value, width);
            between.add_times(pair[1].value, width);
        }
        let (first_width, last_width) = match (inside.first(), inside.last()) {
            (Some(first), Some(last)) => {
                let (first_width, last_width) = (first.step - from, to - last.step);
                between.add_times(first.value, first_width);
                between.add_times(last.value, last_width);
                (first_width, last_width)
            }
            _ => (to - from, to - from),
        };
        let mut sum = between.times(start_width).times(end_width);
        sum.add(&start.times(first_width).times(end_width));
        sum.add(&end.times(last_width).times(start_width));
        Some((sum, [start_width, end_width]))
    }

    /// The curve smoothed as `smoothing` says. The steps stay the same.
    pub fn smoothed(&self, smoothing: &Smoothing) -> Result<Self, CompareError> {
        Ok(Self {
            points: smoothing::apply(smoothing, &self.points)?,
        })
    }

    /// The curve thinned to at most `max_points` points for display.
    ///
    /// The points are cut into `max_points / 4` sections of equal length (they differ by at
    /// most one point), and of each section the first, the last, the lowest and the highest
    /// point stay, in the order of their steps; a point that is two of these stays once.
    /// So the first and the last point of the curve stay, no peak and no dip is lost, and
    /// the line keeps where each section begins and ends (the M4 rule of Jugel et al., VLDB
    /// 2014). Of equal values the first counts as the lowest and the highest. A curve that
    /// is not longer than the budget is returned unchanged. The budget has to be at least 4;
    /// a budget that is not a multiple of 4 is used down to the multiple below it.
    pub fn thinned(&self, max_points: usize) -> Result<Self, CompareError> {
        Ok(Self {
            points: decimate::thin(&self.points, max_points)?,
        })
    }

    /// The points for display: smoothed as options say, then thinned to the point budget
    /// if there is one. Smoothing comes first, so the thinned curve shows the peaks of the
    /// smoothed curve.
    pub fn display_points(&self, options: &CurveOptions) -> Result<Vec<CurvePoint>, CompareError> {
        let smoothed = self.smoothed(&options.smoothing)?;
        match options.max_points {
            Some(budget) => Ok(smoothed.thinned(budget)?.points),
            None => Ok(smoothed.points),
        }
    }
}
