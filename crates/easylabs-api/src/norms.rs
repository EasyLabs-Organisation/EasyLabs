//! The norms that [`Ops`] composes from its operations.
//!
//! A norm squares its values. The squares of values above about 2^64 pass the largest
//! `f32`, and those of values below about 2^-75 vanish below the smallest. So for the
//! Euclidean and the root mean square norm a line whose largest value lies outside 2^-40
//! to 2^40 is first divided by that largest value (by at least `sqrt(epsilon)`), and
//! `epsilon` with it.
//!
//! The layer norm subtracts the mean, and the mean of numbers far from zero but close to
//! each other carries a rounding error as large as their spread; so does any division of
//! such numbers by a scale. So it first subtracts the smallest number of the line, which
//! is exact for numbers that close (a line reaching beyond 2^126 is halved before, which
//! is exact as well), and only then divides by the largest of what is left, but at least
//! by `sqrt(epsilon)`: the line then lies within 0 and 1 and the share of `epsilon` within
//! 1, so no square passes the largest `f32` and none that matters vanishes. None of these
//! steps changes the result in exact arithmetic, so none carries a derivative.
//!
//! A line with no spread at all becomes zero. With `epsilon` 0 its quotient is 0 / 0;
//! zero is its limit as `epsilon` goes to 0.

use crate::{Comparison, Ops, OpsError, Reduction, TensorHandle, element_count};

/// Lines whose largest size lies between `1 / SQUARED_AS_IS` and `SQUARED_AS_IS` are
/// squared as they are: 2^40.
const SQUARED_AS_IS: f32 = 1_099_511_627_776.0;

/// Lines of the layer norm whose largest size lies beyond this are halved: 2^126.
const HALVED_ABOVE: f32 = 85_070_591_730_234_615_865_843_651_857_942_052_864.0;

/// The Euclidean norm of the whole tensor.
pub(crate) fn norm<O: Ops + ?Sized>(
    ops: &mut O,
    input: TensorHandle,
) -> Result<TensorHandle, OpsError> {
    if element_count(&ops.shape(input)?) == Some(0) {
        // The norm of nothing is 0, and nothing has no largest value to scale by.
        let total = ops.sum(input)?;
        return ops.sqrt(total);
    }
    let magnitude = ops.abs(input)?;
    let largest = ops.reduce(Reduction::Max, magnitude, None)?;
    let scale = scale_of(ops, largest, f32::MIN_POSITIVE)?;
    let scaled = ops.div(input, scale)?;
    let squares = ops.square(scaled)?;
    let total = ops.sum(squares)?;
    let root = ops.sqrt(total)?;
    ops.mul(root, scale)
}

/// Layer normalization over the last axis; see [`Ops::layer_norm`].
pub(crate) fn layer_norm<O: Ops + ?Sized>(
    ops: &mut O,
    input: TensorHandle,
    gain: TensorHandle,
    bias: TensorHandle,
    epsilon: f32,
) -> Result<TensorHandle, OpsError> {
    let axis = last_axis("layer_norm", &ops.shape(input)?)?;
    let (zero, one) = (ops.scalar(0.0)?, ops.scalar(1.0)?);
    // Lines that reach beyond 2^126 are halved, so that no difference of two of their
    // numbers passes the largest `f32`. Halving changes no digit.
    let plain = ops.detach(input)?;
    let magnitude = ops.abs(plain)?;
    let largest = ops.reduce(Reduction::Max, magnitude, Some(axis))?;
    let limit = ops.scalar(HALVED_ABOVE)?;
    let huge = ops.compare(Comparison::Greater, largest, limit)?;
    let half = ops.scalar(0.5)?;
    let factor = ops.where_(huge, half, one)?;
    let halved = ops.mul(input, factor)?;
    // The smallest number of every line, as a constant: the result does not depend on it.
    let plain = ops.detach(halved)?;
    let flipped = ops.neg(plain)?;
    let flipped = ops.reduce(Reduction::Max, flipped, Some(axis))?;
    let smallest = ops.neg(flipped)?;
    let lifted = ops.sub(halved, smallest)?;
    // Divided by the largest of what is left, but at least by the root of `epsilon` (in
    // the same units), the line lies within 0 and 1 and the share of `epsilon` within 1.
    let root = ops.scalar(epsilon.max(0.0).sqrt())?;
    let root = ops.mul(root, factor)?;
    let plain = ops.detach(lifted)?;
    let spread = ops.reduce(Reduction::Max, plain, Some(axis))?;
    let size = ops.maximum(spread, root)?;
    let positive = ops.compare(Comparison::Greater, size, zero)?;
    let size = ops.where_(positive, size, one)?;
    let unit = ops.div(lifted, size)?;
    let mean = ops.mean_axis(unit, axis)?;
    let centered = ops.sub(unit, mean)?;
    let fraction = ops.div(root, size)?;
    let share = ops.square(fraction)?;
    let squares = ops.square(centered)?;
    let variance = ops.mean_axis(squares, axis)?;
    let normalized = divided_by_root(ops, centered, variance, share)?;
    let scaled = ops.mul(normalized, gain)?;
    ops.add(scaled, bias)
}

/// Root mean square normalization over the last axis; see [`Ops::rms_norm`].
pub(crate) fn rms_norm<O: Ops + ?Sized>(
    ops: &mut O,
    input: TensorHandle,
    gain: TensorHandle,
    epsilon: f32,
) -> Result<TensorHandle, OpsError> {
    let axis = last_axis("rms_norm", &ops.shape(input)?)?;
    let (scaled, scale) = scaled_lines(ops, input, axis, epsilon)?;
    let epsilon = ops.scalar(epsilon)?;
    let once = ops.div(epsilon, scale)?;
    let share = ops.div(once, scale)?;
    let squares = ops.square(scaled)?;
    let mean = ops.mean_axis(squares, axis)?;
    let normalized = divided_by_root(ops, scaled, mean, share)?;
    ops.mul(normalized, gain)
}

/// `values` divided by the square root of `mean` plus `share`. Where that sum is 0 the
/// line is all zeros, and it stays so.
fn divided_by_root<O: Ops + ?Sized>(
    ops: &mut O,
    values: TensorHandle,
    mean: TensorHandle,
    share: TensorHandle,
) -> Result<TensorHandle, OpsError> {
    let shifted = ops.add(mean, share)?;
    let size = ops.sqrt(shifted)?;
    let zero = ops.scalar(0.0)?;
    let one = ops.scalar(1.0)?;
    let positive = ops.compare(Comparison::Greater, size, zero)?;
    let size = ops.where_(positive, size, one)?;
    ops.div(values, size)
}

/// Every line along `axis` divided by its scale, and that scale.
fn scaled_lines<O: Ops + ?Sized>(
    ops: &mut O,
    input: TensorHandle,
    axis: usize,
    epsilon: f32,
) -> Result<(TensorHandle, TensorHandle), OpsError> {
    let magnitude = ops.abs(input)?;
    let largest = ops.reduce(Reduction::Max, magnitude, Some(axis))?;
    let floor = epsilon.sqrt().max(f32::MIN_POSITIVE);
    let scale = scale_of(ops, largest, floor)?;
    let scaled = ops.div(input, scale)?;
    Ok((scaled, scale))
}

/// What the values whose largest size is `largest` are divided by: 1 inside the range
/// that is squared as it is, `largest` above it, and `largest` but at least `floor` below
/// it. The result of a norm does not depend on it, so it carries no derivative.
fn scale_of<O: Ops + ?Sized>(
    ops: &mut O,
    largest: TensorHandle,
    floor: f32,
) -> Result<TensorHandle, OpsError> {
    let largest = ops.detach(largest)?;
    let high = ops.scalar(SQUARED_AS_IS)?;
    let low = ops.scalar(SQUARED_AS_IS.recip())?;
    let above = ops.compare(Comparison::Greater, largest, high)?;
    let below = ops.compare(Comparison::Greater, low, largest)?;
    let floor = ops.scalar(floor)?;
    let lifted = ops.maximum(largest, floor)?;
    let one = ops.scalar(1.0)?;
    let inside = ops.where_(below, lifted, one)?;
    ops.where_(above, largest, inside)
}

/// The last axis of a tensor with this shape; a tensor without axes has none.
fn last_axis(operation: &'static str, shape: &[usize]) -> Result<usize, OpsError> {
    shape.len().checked_sub(1).ok_or_else(|| OpsError::Shape {
        operation,
        reason: "the tensor has no axis to normalize over".to_owned(),
    })
}
