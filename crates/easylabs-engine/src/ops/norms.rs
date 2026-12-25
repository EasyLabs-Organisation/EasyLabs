//! The layer norm and the root mean square norm.
//!
//! On the processor every line is computed in main memory in one pass, right in value and
//! in every component of the derivative for every finite line and every epsilon of at
//! least 0: see [`lines`]. This file holds what both devices share (the checks, gain and
//! bias, lines that are not finite) and the composition of operations a graphics card
//! computes a line with, which the rest of this text describes. Its value is right for
//! every finite line; its derivative is right to its size `1/s`, but a component far
//! smaller than that can be lost, see below.
//!
//! # Value
//!
//! A norm squares its values, and the layer norm subtracts their mean. The squares of
//! values above about 2^64 pass the largest `f32`, those below about 2^-75 vanish, and the
//! mean of numbers far from zero but close to each other carries a rounding error as large
//! as their spread. So a line is first brought into `[0, 1]` (the layer norm: halved where
//! it reaches beyond 2^126, its smallest number subtracted, divided by what is left) or
//! into `[-1, 1]` (the root mean square norm: divided by its largest size), in both cases
//! by at least the root of `epsilon`, which is scaled with it. Halving and subtracting a
//! number that close are exact, and none of these steps changes the result in exact
//! arithmetic.
//!
//! # Derivative
//!
//! Its derivative with respect to the line is a symmetric matrix. For the layer norm, with
//! `c` the line minus its mean and `s` the root of its variance plus `epsilon`, it is
//! `(1/s) Q + (epsilon / s^3) c c^T / |c|^2`, with `Q` the projection onto what is
//! orthogonal to both the line of ones and `c`; for the root mean square norm, with `r`
//! the root of the mean square plus `epsilon`, it is `(1/r) (I - x x^T / |x|^2) +
//! (epsilon / r^3) x x^T / |x|^2`. Its size is `1/s` (or `1/r`) as long as the projection
//! is not zero, and the derivative the recording takes of the scaled line holds to that
//! size up to rounding. Where the projection is zero only the small second part is left,
//! and the recording would find it as the difference of two parts of size `1/s` and lose
//! it: for a layer norm of two numbers, and a root mean square norm of one. There the
//! second part is given directly. A layer norm of one number is always 0. In a longer
//! line the gradient that reaches it can be parallel to the line as well (the root mean
//! square norm of `[a, a, a]` with the gradient `[1, 1, 1]`): then this composition can
//! lose the small part, and the gradient can be 0 where it should be about
//! `epsilon / s^3`.
//!
//! With `epsilon` 0 the derivative does not exist for a line without spread, and passes
//! the largest `f32` for a line whose spread (or largest size) lies below about 2^-127:
//! when derivatives are recorded, the norm refuses such a line, with a message. Its value
//! is still 0, the limit as `epsilon` goes to 0.
//!
//! # Numbers out of range
//!
//! A line that holds a number that is not finite becomes NaN in every place. It is
//! computed with such numbers replaced by zero and its result replaced at the very end,
//! so that no gradient flows through it and a zero gradient stays exactly zero: neither
//! another line nor the gradient of `gain` or `bias` sees it.

use super::{
    BurnOps, derive, exact,
    lines::{self, Norm, Singular},
};
use crate::tensor::Stored;
use easylabs_api::{Comparison, Ops, OpsError, TensorHandle};

/// Lines of the layer norm whose largest size lies beyond this are halved: 2^126.
const HALVED_ABOVE: f32 = 85_070_591_730_234_615_865_843_651_857_942_052_864.0;

/// Layer normalization over the last axis; see [`Ops::layer_norm`].
pub(super) fn layer_norm(
    ops: &mut BurnOps,
    input: TensorHandle,
    gain: TensorHandle,
    bias: TensorHandle,
    epsilon: f32,
) -> Result<TensorHandle, OpsError> {
    const OPERATION: &str = "layer_norm";
    check_epsilon(OPERATION, epsilon)?;
    let (axis, count) = last_axis(OPERATION, &ops.shape(input)?)?;
    let tracked = recorded(ops, OPERATION, input)?;
    if let Some(normalized) = in_memory(ops, OPERATION, Norm::Layer, input, count, epsilon)? {
        let scaled = ops.mul(normalized, gain)?;
        return ops.add(scaled, bias);
    }
    let (sound, broken) = sound_lines(ops, input, axis)?;
    let normalized = if count == 1 {
        // A single number has no spread: it becomes 0, and so does its derivative.
        ops.zeros_like(sound)?
    } else {
        layer_lines(ops, sound, broken, axis, count, epsilon, tracked)?
    };
    let scaled = ops.mul(normalized, gain)?;
    let shifted = ops.add(scaled, bias)?;
    marked(ops, shifted, broken)
}

/// The layer norm of the finite lines `x`, of `count` numbers each, without gain and bias.
fn layer_lines(
    ops: &mut BurnOps,
    x: TensorHandle,
    broken: TensorHandle,
    axis: usize,
    count: usize,
    epsilon: f32,
    tracked: bool,
) -> Result<TensorHandle, OpsError> {
    const OPERATION: &str = "layer_norm";
    let (zero, one) = (ops.scalar(0.0)?, ops.scalar(1.0)?);
    // Lines that reach beyond 2^126 are halved, so that no difference of two of their
    // numbers passes the largest `f32`. Halving changes no digit.
    let plain = ops.detach(x)?;
    let magnitude = ops.abs(plain)?;
    let largest = ops.max_axis(magnitude, axis)?;
    let limit = ops.scalar(HALVED_ABOVE)?;
    let huge = ops.compare(Comparison::Greater, largest, limit)?;
    let half = ops.scalar(0.5)?;
    let factor = ops.where_(huge, half, one)?;
    let halved = ops.mul(x, factor)?;
    // The smallest number of every line, as a constant: the result does not depend on it.
    let plain = ops.detach(halved)?;
    let flipped = ops.neg(plain)?;
    let flipped = ops.max_axis(flipped, axis)?;
    let smallest = ops.neg(flipped)?;
    let lifted = ops.sub(halved, smallest)?;
    // Divided by the largest of what is left, but at least by the root of `epsilon` (in
    // the same units), the line lies within 0 and 1 and the share of `epsilon` within 1.
    let root = ops.scalar(epsilon.sqrt())?;
    let root = ops.mul(root, factor)?;
    let plain = ops.detach(lifted)?;
    let spread = ops.max_axis(plain, axis)?;
    let size = ops.maximum(spread, root)?;
    if epsilon == 0.0 && tracked {
        refuse_without_derivative(ops, OPERATION, size, broken, count > 2)?;
    }
    let positive = ops.compare(Comparison::Greater, size, zero)?;
    let size = ops.where_(positive, size, one)?;
    let unit = ops.div(lifted, size)?;
    let mean = ops.mean_axis(unit, axis)?;
    let centered = ops.sub(unit, mean)?;
    let fraction = ops.div(root, size)?;
    let share = ops.square(fraction)?;
    let squares = ops.square(centered)?;
    let variance = ops.mean_axis(squares, axis)?;
    let (normalized, deviation) = divided_by_root(ops, centered, variance, share)?;
    if count == 2 && tracked {
        // Of two numbers the projection is zero: the derivative is `share / deviation^3`
        // times the derivative of `centered`, given directly.
        return with_derivative(ops, normalized, centered, share, deviation, epsilon);
    }
    Ok(normalized)
}

/// Root mean square normalization over the last axis; see [`Ops::rms_norm`].
pub(super) fn rms_norm(
    ops: &mut BurnOps,
    input: TensorHandle,
    gain: TensorHandle,
    epsilon: f32,
) -> Result<TensorHandle, OpsError> {
    const OPERATION: &str = "rms_norm";
    check_epsilon(OPERATION, epsilon)?;
    let (axis, count) = last_axis(OPERATION, &ops.shape(input)?)?;
    let tracked = recorded(ops, OPERATION, input)?;
    if let Some(normalized) =
        in_memory(ops, OPERATION, Norm::RootMeanSquare, input, count, epsilon)?
    {
        return ops.mul(normalized, gain);
    }
    let (sound, broken) = sound_lines(ops, input, axis)?;
    let (zero, one) = (ops.scalar(0.0)?, ops.scalar(1.0)?);
    // Divided by its largest size, but at least by the root of `epsilon`, the line lies
    // within -1 and 1 and the share of `epsilon` within 1.
    let plain = ops.detach(sound)?;
    let magnitude = ops.abs(plain)?;
    let largest = ops.max_axis(magnitude, axis)?;
    let root = ops.scalar(epsilon.sqrt())?;
    let size = ops.maximum(largest, root)?;
    if epsilon == 0.0 && tracked {
        refuse_without_derivative(ops, OPERATION, size, broken, count > 1)?;
    }
    let positive = ops.compare(Comparison::Greater, size, zero)?;
    let size = ops.where_(positive, size, one)?;
    let unit = ops.div(sound, size)?;
    let fraction = ops.div(root, size)?;
    let share = ops.square(fraction)?;
    let squares = ops.square(unit)?;
    let mean = ops.mean_axis(squares, axis)?;
    let (mut normalized, deviation) = divided_by_root(ops, unit, mean, share)?;
    if count == 1 && tracked {
        // Of one number the projection is zero: the derivative is `share / deviation^3`.
        normalized = with_derivative(ops, normalized, unit, share, deviation, epsilon)?;
    }
    let scaled = ops.mul(normalized, gain)?;
    marked(ops, scaled, broken)
}

/// `values` divided by the square root of `mean` plus `share`, and that root. Where the sum
/// is 0 the line is all zeros: the root is taken of 1 instead, chosen before the root is
/// taken, so that no derivative of the root at 0 is ever formed.
fn divided_by_root(
    ops: &mut BurnOps,
    values: TensorHandle,
    mean: TensorHandle,
    share: TensorHandle,
) -> Result<(TensorHandle, TensorHandle), OpsError> {
    let (zero, one) = (ops.scalar(0.0)?, ops.scalar(1.0)?);
    let total = ops.add(mean, share)?;
    let positive = ops.compare(Comparison::Greater, total, zero)?;
    let total = ops.where_(positive, total, one)?;
    let root = ops.sqrt(total)?;
    Ok((ops.div(values, root)?, root))
}

/// `normalized` with the derivative `share / deviation^3` times that of `linear`, for the
/// lines whose projection is zero. With `epsilon` 0 that derivative is 0 (where the line
/// has a derivative at all), and no path is recorded.
fn with_derivative(
    ops: &mut BurnOps,
    normalized: TensorHandle,
    linear: TensorHandle,
    share: TensorHandle,
    deviation: TensorHandle,
    epsilon: f32,
) -> Result<TensorHandle, OpsError> {
    let value = ops.detach(normalized)?;
    if epsilon == 0.0 {
        return Ok(value);
    }
    let deviation = ops.detach(deviation)?;
    let share = ops.detach(share)?;
    let square = ops.mul(deviation, deviation)?;
    let cube = ops.mul(square, deviation)?;
    let factor = ops.div(share, cube)?;
    // Only the derivative of this product counts: its value is taken away again.
    let path = ops.mul(linear, factor)?;
    let still = ops.detach(path)?;
    let nothing = ops.sub(path, still)?;
    ops.add(value, nothing)
}

/// Refuses lines that have no derivative with `epsilon` 0: those whose `size` (the spread
/// or largest size, in the units the line is computed in) is 0, and, if `inverse_counts`,
/// those whose derivative of size `1 / size` passes the largest `f32`. Lines marked in
/// `broken` do not count. This asks the device for one number.
fn refuse_without_derivative(
    ops: &mut BurnOps,
    operation: &'static str,
    size: TensorHandle,
    broken: TensorHandle,
    inverse_counts: bool,
) -> Result<(), OpsError> {
    let (zero, one) = (ops.scalar(0.0)?, ops.scalar(1.0)?);
    let positive = ops.compare(Comparison::Greater, size, zero)?;
    let mut singular = ops.where_(positive, zero, one)?;
    if inverse_counts {
        let safe = ops.where_(positive, size, one)?;
        let inverse = ops.div(one, safe)?;
        let infinity = ops.scalar(f32::INFINITY)?;
        let finite = ops.compare(Comparison::Greater, infinity, inverse)?;
        let beyond = ops.where_(finite, zero, one)?;
        singular = ops.maximum(singular, beyond)?;
    }
    let out_of_range = ops.compare(Comparison::Greater, broken, zero)?;
    let singular = ops.where_(out_of_range, zero, singular)?;
    let any = ops.reduce(easylabs_api::Reduction::Max, singular, None)?;
    if ops.read(any)?.first().copied().unwrap_or(0.0) > 0.0 {
        return Err(no_derivative(operation));
    }
    Ok(())
}

/// The refusal of a line without a derivative.
fn no_derivative(operation: &'static str) -> OpsError {
    OpsError::Argument {
        operation,
        reason: "epsilon is 0 and a line has no spread, or so little that the derivative \
                 passes the largest f32: the norm has no derivative there; normalize with an \
                 epsilon above 0"
            .to_owned(),
    }
}

/// `norm` of the lines of `input`, of `count` numbers each, without gain and bias, if
/// `input` lies in main memory: computed there in one pass, see [`lines`]. On a graphics
/// card the composition of operations of this file computes it.
fn in_memory(
    ops: &mut BurnOps,
    operation: &'static str,
    norm: Norm,
    input: TensorHandle,
    count: usize,
    epsilon: f32,
) -> Result<Option<TensorHandle>, OpsError> {
    let stored = ops.operand(operation, input)?;
    let tensor = stored.as_float(operation)?.clone();
    if !exact::on_processor(&tensor) {
        return Ok(None);
    }
    let tracked = derive::derivable(&stored);
    let shape = stored.shape.clone();
    let handle = ops.run(operation, || {
        match lines::normalize(norm, &tensor, count, epsilon, tracked) {
            Some(Ok(normalized)) => Ok(Stored::float(shape, normalized)),
            Some(Err(Singular)) => Err(no_derivative(operation)),
            None => Err(OpsError::Backend {
                operation,
                reason: "the tensor left main memory during the operation".to_owned(),
            }),
        }
    })?;
    Ok(Some(handle))
}

/// `tensor` with every line that held a number that is not finite replaced by NaN. No
/// gradient flows through such a line.
fn marked(
    ops: &mut BurnOps,
    tensor: TensorHandle,
    broken: TensorHandle,
) -> Result<TensorHandle, OpsError> {
    let zero = ops.scalar(0.0)?;
    let out_of_range = ops.compare(Comparison::Greater, broken, zero)?;
    let nothing = ops.scalar(f32::NAN)?;
    ops.where_(out_of_range, nothing, tensor)
}

/// `tensor` with every number that is not finite replaced by zero, and per line along
/// `axis` 1 where the line held such a number and 0 elsewhere (that axis of length 1).
fn sound_lines(
    ops: &mut BurnOps,
    tensor: TensorHandle,
    axis: usize,
) -> Result<(TensorHandle, TensorHandle), OpsError> {
    let plain = ops.detach(tensor)?;
    let size = ops.abs(plain)?;
    let infinity = ops.scalar(f32::INFINITY)?;
    // NaN is not smaller than infinity either.
    let finite = ops.compare(Comparison::Greater, infinity, size)?;
    let (zero, one) = (ops.scalar(0.0)?, ops.scalar(1.0)?);
    let kept = ops.where_(finite, tensor, zero)?;
    let flags = ops.where_(finite, zero, one)?;
    Ok((kept, ops.max_axis(flags, axis)?))
}

/// Whether derivatives can flow back through `input`: it comes from `watch` or from a
/// tensor that does.
fn recorded(ops: &BurnOps, operation: &'static str, input: TensorHandle) -> Result<bool, OpsError> {
    Ok(derive::derivable(ops.stored(operation, input)?))
}

/// Refuses an `epsilon` that is negative or not finite: the root of the variance plus
/// such a number is not a deviation.
fn check_epsilon(operation: &'static str, epsilon: f32) -> Result<(), OpsError> {
    if epsilon.is_finite() && epsilon >= 0.0 {
        Ok(())
    } else {
        Err(OpsError::Argument {
            operation,
            reason: format!("epsilon is {epsilon}, a finite number of at least 0 is needed"),
        })
    }
}

/// The last axis of a tensor with this shape and its length; a tensor without axes has
/// none.
fn last_axis(operation: &'static str, shape: &[usize]) -> Result<(usize, usize), OpsError> {
    match shape.split_last() {
        Some((&count, leading)) => Ok((leading.len(), count)),
        None => Err(OpsError::Shape {
            operation,
            reason: "the tensor has no axis to normalize over".to_owned(),
        }),
    }
}
