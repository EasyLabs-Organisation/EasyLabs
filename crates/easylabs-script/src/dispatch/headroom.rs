//! Whether the sums a reduction or a normalization forms stay inside the range of `f32`.
//!
//! The tensor operations add `f32` values. A mean or a norm whose result fits can still
//! pass through a sum that does not: the mean of 2e38 and 2e38 adds up to 4e38, beyond the
//! largest `f32` (about 3.4028235e38), and becomes infinite; a normalization that squares
//! large values divides by an infinite size and gives 0 where the true result is about 1.
//!
//! So before such an operation runs, its input is read and every sum it forms is bounded
//! in `f64`, for every order of adding. A sum of some of the values lies between the sum
//! of the negative ones and the sum of the positive ones; each of the `k` roundings on the
//! way changes a partial sum by at most a factor `1 + u`, `u = 2^-24`, so the computed sum
//! stays within `(1 + u)^k` of those bounds (Higham, Accuracy and Stability of Numerical
//! Algorithms, 2nd ed., 2002, section 4.2). An operation whose bound leaves the range of
//! `f32` is refused. The bound is taken line by line, along the axis the operation works
//! on: a line that already holds an infinity or "not a number" passes, because its result
//! cannot be finite then either, and the other lines are still checked.

use super::budget::Shapes;
use super::refused;
use crate::error::Fault;
use crate::protocol::{Halt, Request};
use easylabs_api::{Ops, Reduction, TensorHandle};
use easylabs_ir::DType;

/// The unit roundoff of `f32`, `2^-24`: one rounding changes a number by at most this
/// share of it.
const ROUNDOFF: f64 = 1.0 / 16_777_216.0;

/// The largest `f32`.
const LARGEST: f64 = f32::MAX as f64;

/// The growth of a value through `roundings` roundings, `(1 + u)^roundings`.
fn growth(roundings: usize) -> f64 {
    (roundings as f64 * ROUNDOFF.ln_1p()).exp()
}

/// The operation `request` asks for, if it forms sums this module bounds: its name, its
/// input, the axis of its lines and the epsilon of a normalization.
fn subject(request: &Request) -> Option<(&'static str, TensorHandle, Option<usize>, Option<f32>)> {
    Some(match request {
        Request::Reduce(Reduction::Sum, x, axis) => ("sum", *x, *axis, None),
        Request::Reduce(Reduction::Mean, x, axis) => ("mean", *x, *axis, None),
        Request::Norm(x) => ("norm", *x, None, None),
        Request::LayerNorm(x, _, _, epsilon) => ("layer_norm", *x, None, Some(*epsilon as f32)),
        Request::RmsNorm(x, _, epsilon) => ("rms_norm", *x, None, Some(*epsilon as f32)),
        _ => return None,
    })
}

/// The tensor whose values [`check`] reads for `request`, if it reads one: the input of a
/// sum, a mean or a normalization of floats. Reading it is part of the work of the
/// operation.
pub(super) fn reads<S: Shapes + ?Sized>(
    ops: &S,
    request: &Request,
) -> Result<Option<TensorHandle>, Halt> {
    let Some((_, input, _, _)) = subject(request) else {
        return Ok(None);
    };
    Ok((ops.dtype_of(input)? == DType::F32).then_some(input))
}

/// Refuses `request` if a sum it forms could leave the range of `f32`.
pub(super) fn check(ops: &mut dyn Ops, request: &Request) -> Result<(), Halt> {
    let Some((name, input, axis, epsilon)) = subject(request) else {
        return Ok(());
    };
    if reads(ops, request)?.is_none() {
        return Ok(());
    }
    let shape = ops.shape(input).map_err(refused)?;
    let axis = match (epsilon, axis) {
        // The normalizations work along the last axis.
        (Some(_), _) => shape.len().checked_sub(1),
        (None, axis) => axis,
    };
    let values = ops.read(input).map_err(refused)?;
    let largest = Lines::new(&values, &shape, axis)
        // A line that holds an infinity or "not a number" cannot give a finite result
        // anyway; every other line is checked on its own.
        .filter(|line| line.values.iter().all(|value| value.is_finite()))
        .map(|line| match (name, epsilon) {
            ("sum" | "mean", _) => line.sum_bound(),
            ("norm", _) => line.squares_bound(),
            ("rms_norm", Some(epsilon)) => {
                line.squares_bound().max(line.mean_square_bound(epsilon))
            }
            (_, epsilon) => line.centered_bound(epsilon.unwrap_or_default()),
        })
        .fold(0.0, f64::max);
    if largest <= LARGEST {
        return Ok(());
    }
    let what = match name {
        "sum" | "mean" => {
            format!("the {name} of these values passes through sums of up to about {largest:.3e}")
        }
        _ => {
            format!("`{name}` squares these values and adds the squares up to about {largest:.3e}")
        }
    };
    Err(Halt::new(
        Fault::Inexact,
        format!(
            "{what}, beyond the range of f32 (about 3.4e38); the result would be infinite, or \
             0 after a normalization"
        ),
        "scale the values down first, for example divide them by `max(abs(x))`, and scale \
         the result back where that is meaningful",
    ))
}

/// The values of a tensor, row-major, split into lines along one axis: each line holds
/// the values that differ only in their position along that axis. Without an axis, all
/// values form one line.
struct Lines<'a> {
    values: &'a [f32],
    /// The length of the axis: the number of values of a line.
    length: usize,
    /// The number of values between two neighbours of a line.
    stride: usize,
    /// The next line, counted from 0.
    next: usize,
    /// The number of lines.
    count: usize,
}

impl<'a> Lines<'a> {
    fn new(values: &'a [f32], shape: &[usize], axis: Option<usize>) -> Self {
        let (length, stride) = match axis.and_then(|axis| Some((*shape.get(axis)?, axis))) {
            Some((length, axis)) => {
                let later = shape.get(axis + 1..).unwrap_or_default();
                // The lengths after the axis multiply to at most the number of values,
                // unless there are none: then their product may not even be a number, and
                // there is no line to check.
                let stride = later
                    .iter()
                    .try_fold(1_usize, |product, length| product.checked_mul(*length));
                (length, stride.unwrap_or(0))
            }
            None => (values.len(), 1),
        };
        let count = match stride {
            0 => 0,
            _ => values.len().checked_div(length).unwrap_or(0),
        };
        Self {
            values,
            length,
            stride,
            next: 0,
            count,
        }
    }
}

impl Iterator for Lines<'_> {
    type Item = Line;

    fn next(&mut self) -> Option<Line> {
        if self.next >= self.count {
            return None;
        }
        let line = self.next;
        self.next += 1;
        // Line `line` starts in block `line / stride` at offset `line % stride`; a block
        // holds `length * stride` values.
        let block = line.checked_div(self.stride)?;
        let start = block
            .checked_mul(self.length)?
            .checked_mul(self.stride)?
            .checked_add(line % self.stride)?;
        let picked: Vec<f64> = (0..self.length)
            .filter_map(|step| {
                let at = step.checked_mul(self.stride)?.checked_add(start)?;
                self.values.get(at)
            })
            .map(|value| f64::from(*value))
            .collect();
        Some(Line::new(picked))
    }
}

/// One line of values, with the sums its bounds need.
struct Line {
    values: Vec<f64>,
    /// The sum of the positive values.
    positive: f64,
    /// The sum of the sizes of the negative values.
    negative: f64,
    /// The sum of the squares.
    squares: f64,
}

impl Line {
    fn new(values: Vec<f64>) -> Self {
        let positive = values.iter().filter(|value| **value > 0.0).sum();
        let negative = values
            .iter()
            .filter(|value| **value < 0.0)
            .map(|value| -value)
            .sum();
        let squares = values.iter().map(|value| value * value).sum();
        Self {
            values,
            positive,
            negative,
            squares,
        }
    }

    /// The number of values, as a float.
    fn length(&self) -> f64 {
        self.values.len() as f64
    }

    /// How far a computed sum of the line can reach from zero.
    fn sum_bound(&self) -> f64 {
        let growth = growth(self.values.len().saturating_sub(1));
        let (larger, smaller) = (
            self.positive.max(self.negative),
            self.positive.min(self.negative),
        );
        larger * growth + smaller * (growth - 1.0)
    }

    /// How far a computed sum of the squares can reach: each square is rounded once, and
    /// the sum adds them.
    fn squares_bound(&self) -> f64 {
        self.squares * growth(self.values.len())
    }

    /// How far the mean of the squares plus `epsilon` can reach.
    fn mean_square_bound(&self, epsilon: f32) -> f64 {
        let mean = self.squares_bound() / self.length() * growth(1);
        (mean + f64::from(epsilon).abs()) * growth(1)
    }

    /// How far the sums of a layer normalization can reach: the sum for the mean, the sum
    /// of the squares of the values minus the computed mean, and that mean plus `epsilon`.
    fn centered_bound(&self, epsilon: f32) -> f64 {
        let length = self.length();
        if self.values.is_empty() {
            return 0.0;
        }
        let mean = (self.positive - self.negative) / length;
        // How far the computed mean can be from the true one: the roundings of the sum,
        // the division, and the rounding of the f64 sums used here.
        let size = self.positive + self.negative;
        let off = size * (growth(self.values.len()) - 1.0 + length * f64::EPSILON) / length
            + mean.abs() * ROUNDOFF;
        let squares: f64 = self
            .values
            .iter()
            .map(|value| {
                let distance = (value - mean).abs() + off;
                distance * distance
            })
            .sum();
        // The subtraction and the square round three times, the sum `length - 1` times.
        let squares = squares * growth(self.values.len() + 2);
        let variance = squares / length * growth(1);
        let shifted = (variance + f64::from(epsilon).abs()) * growth(1);
        self.sum_bound().max(squares).max(shifted)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(values: &[f32], shape: &[usize], axis: Option<usize>) -> Vec<Vec<f64>> {
        Lines::new(values, shape, axis)
            .map(|line| line.values)
            .collect()
    }

    #[test]
    fn lines_run_along_the_axis() {
        let values: Vec<f32> = (0..12).map(|value| value as f32).collect();
        assert_eq!(
            lines(&values[..6], &[2, 3], Some(0)),
            [[0.0, 3.0], [1.0, 4.0], [2.0, 5.0]]
        );
        assert_eq!(
            lines(&values[..6], &[2, 3], Some(1)),
            [[0.0, 1.0, 2.0], [3.0, 4.0, 5.0]]
        );
        assert_eq!(
            lines(&values, &[2, 3, 2], Some(1)),
            [
                [0.0, 2.0, 4.0],
                [1.0, 3.0, 5.0],
                [6.0, 8.0, 10.0],
                [7.0, 9.0, 11.0]
            ]
        );
        assert_eq!(lines(&values[..3], &[3], None), [[0.0, 1.0, 2.0]]);
        assert!(lines(&[], &[2, 0], Some(1)).is_empty());
        assert!(lines(&[], &[0, 2], Some(1)).is_empty());
        // No values, and lengths after the axis whose product is beyond any number.
        let huge = 1_usize << (usize::BITS / 2);
        assert!(lines(&[], &[0, 1, huge, huge], Some(1)).is_empty());
        assert!(lines(&[], &[0, 1, huge, huge], Some(0)).is_empty());
        assert!(lines(&[], &[huge, huge, 0], None).is_empty());
    }

    #[test]
    fn the_bounds_follow_the_sums_of_the_line() {
        let line = Line::new(vec![3e38, -3e38, 1.0]);
        // The positive values sum to about 3e38, the negative ones to 3e38: no order of
        // adding leaves the range.
        assert!(line.sum_bound() < 3.0001e38, "{}", line.sum_bound());
        assert!(Line::new(vec![2e38, 2e38]).sum_bound() > LARGEST);
        // A single value is not rounded on its way through a sum.
        assert_eq!(Line::new(vec![LARGEST]).sum_bound(), LARGEST);
        // Values close to their mean have small squares after centering.
        let close = Line::new(vec![1e19, 1e19 + 1e12]);
        assert!(
            close.centered_bound(0.0) < 1e33,
            "{}",
            close.centered_bound(0.0)
        );
        assert!(Line::new(vec![2e19, -2e19]).centered_bound(0.0) > LARGEST);
        assert!(Line::new(vec![1e19, 1e19]).mean_square_bound(3.4e38) > LARGEST);
    }
}
