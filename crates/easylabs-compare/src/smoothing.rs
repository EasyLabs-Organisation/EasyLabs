//! Smoothing of a loss curve: moving average and exponential average.

use crate::{CompareError, CurvePoint, error::finite, exact::Exact};
use serde::{Deserialize, Serialize};

/// How a curve is smoothed. The width comes from the caller.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Smoothing {
    /// The curve as it is.
    None,
    /// Every point becomes the mean of itself and the points before it, at most `window`
    /// points in all. Near the start the window is shorter. A window of 1 changes nothing.
    MovingAverage {
        /// The number of points in the window, at least 1.
        window: usize,
    },
    /// Every point becomes the weighted mean of itself and the points before it, where a
    /// point `age` points back weighs `(1 - alpha)^age` with `alpha = 2 / (span + 1)`.
    /// The weights are divided by their sum, so the first points are not pulled toward the
    /// first value or toward zero; this is the adjusted exponential mean (`ewm(span,
    /// adjust=True)` in pandas, the bias correction of Adam). The first point stays as it
    /// is, a span of 1 changes nothing, and a larger span reaches further back, as a window
    /// of `span` points does.
    Exponential {
        /// The width in points, at least 1.
        span: usize,
    },
}

/// Smooths `points` as `smoothing` says.
pub(crate) fn apply(
    smoothing: &Smoothing,
    points: &[CurvePoint],
) -> Result<Vec<CurvePoint>, CompareError> {
    let values: Vec<f64> = match *smoothing {
        Smoothing::None => return Ok(points.to_vec()),
        Smoothing::MovingAverage { window: 0 } => {
            return Err(CompareError::InvalidSmoothing {
                reason: "the window of a moving average has to be at least 1",
            });
        }
        Smoothing::Exponential { span: 0 } => {
            return Err(CompareError::InvalidSmoothing {
                reason: "the span of an exponential average has to be at least 1",
            });
        }
        Smoothing::MovingAverage { window } => moving_average(points, window)?,
        Smoothing::Exponential { span } => exponential(points, span)?,
    };
    Ok(points
        .iter()
        .zip(values)
        .map(|(point, value)| CurvePoint {
            step: point.step,
            value,
        })
        .collect())
}

/// The mean of every window: the exact sum of its values divided by its length and rounded
/// once. Windows of equal values give that value, the order of the values does not matter,
/// and the mean of finite values never leaves the range of floats.
fn moving_average(points: &[CurvePoint], window: usize) -> Result<Vec<f64>, CompareError> {
    let mut sum = Exact::default();
    let mut result = Vec::with_capacity(points.len());
    for (index, point) in points.iter().enumerate() {
        sum.add_times(finite(point.value, "smoothed loss")?, 1);
        if let Some(left) = index.checked_sub(window).and_then(|left| points.get(left)) {
            sum.add_times(-left.value, 1);
        }
        let length = window.min(index + 1) as u64;
        result.push(finite(sum.round(&[length]).value, "smoothed loss")?);
    }
    Ok(result)
}

/// The adjusted exponential mean. With `d` the sum of the weights so far, which grows as
/// `d = 1 + (1 - alpha) * d`, the newest value weighs `1 / d` and the mean so far the rest.
/// Every step is a weighted mean of two numbers, so no long sum can overflow; a result that
/// is still not finite is an error.
fn exponential(points: &[CurvePoint], span: usize) -> Result<Vec<f64>, CompareError> {
    let keep = 1.0 - 2.0 / (span as f64 + 1.0);
    let mut result = Vec::with_capacity(points.len());
    let (mut smoothed, mut weights) = (0.0, 0.0);
    for point in points {
        weights = 1.0 + keep * weights;
        let newest = 1.0 / weights;
        smoothed = smoothed * (1.0 - newest) + point.value * newest;
        result.push(finite(smoothed, "smoothed loss")?);
    }
    Ok(result)
}
