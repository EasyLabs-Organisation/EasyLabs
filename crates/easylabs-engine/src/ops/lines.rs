//! The layer norm and the root mean square norm on the processor: the value and the
//! derivative of every line computed in `f64`, in one pass over the line each.
//!
//! # Value
//!
//! For the layer norm, `c` is the line minus its mean; for the root mean square norm, the
//! line itself. With `A` the mean of the squares of `c` and `s = sqrt(A + epsilon)`, the
//! result is `c / s`, rounded once to `f32`. In `f64` no square of an `f32`, no sum of a
//! line and no cube of `s` leaves the range, so no line has to be scaled first. The line
//! minus its mean is formed as `n x_j` minus the sum of the line in numbers of about 106
//! bits ([`Wide`]), so that a line like `[1e38, 1, -1e38]` keeps its 1 and a line whose
//! numbers lie a unit in the last place apart keeps every digit of their differences.
//!
//! # Derivative
//!
//! For the gradient `u` that reaches the line (centered as well, for the layer norm), the
//! gradient of the line is, component by component,
//!
//! ```text
//! (epsilon u_i + mean_j c_j (u_i c_j - u_j c_i)) / s^3
//! ```
//!
//! The usual form, `(u_i (A + epsilon) - c_i mean(u c)) / s^3`, subtracts two large
//! numbers where `u` is parallel to `c`, and loses the small part `epsilon u_i` where it is
//! all there is: a whole direction of the derivative for a small line and a small
//! epsilon. Here `u` is first split at the largest number `c_r` of the line into a
//! multiple of `c` and a rest `d_j = (u_j c_r - u_r c_j) / c_r`, which is 0 at `r`. The
//! multiple drops out of the bracket, which becomes `d_i A - c_i mean(c d)`: where `u` is
//! parallel to `c` the rest is 0, and only `epsilon u_i / s^3` is left, as it should be.
//! For the root mean square norm the rest is exactly 0 then (each product of two `f32` is
//! exact in `f64`); for the layer norm, whose `u` and `c` are centred first, it is formed
//! in [`Wide`] numbers and is 0 to about 2^-104 of `u`. So `epsilon u_i / s^3` is right
//! to the rounding of `f32` until the variance of the line exceeds epsilon about 2^80
//! times; beyond that it is below 2^-80 of the derivative as a whole.
//!
//! # Lines out of range and lines without a derivative
//!
//! A line that holds a number that is not finite is NaN in every place, and its gradient
//! is NaN in every place, unless the gradient that reaches it is 0 everywhere: then it is
//! +0, as everywhere in the engine. With `epsilon` 0, a line without spread (all its
//! numbers equal for the layer norm, all zero for the other) has the value 0 and no
//! derivative: when derivatives are recorded through it, it is refused, as is a line
//! whose derivative would pass the largest `f32` for every direction, so that no step
//! uses a derivative that does not exist. A layer norm of single numbers is always 0, and
//! so is its derivative.

use crate::tensor::FloatTensor;
use burn::backend::{
    Autodiff, Flex, TensorMetadata,
    autodiff::{
        checkpoint::{base::Checkpointer, strategy::NoCheckpointing},
        grads::Gradients,
        ops::{Backward, Ops, OpsKind, unary},
    },
    flex::FlexTensor,
};
use burn::tensor::{Tensor, TensorData};

/// Which norm.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Norm {
    /// The line minus its mean, divided by its deviation.
    Layer,
    /// The line divided by the root of its mean square.
    RootMeanSquare,
}

/// A line refused because it has no derivative with `epsilon` 0.
#[derive(Debug)]
pub(super) struct Singular;

/// `norm` of every line along the last axis of `input`, which lies in main memory, without
/// gain and bias. `None` if `input` does not lie in main memory. When `recorded`, the
/// derivative of the module documentation is recorded through `input`.
pub(super) fn normalize(
    norm: Norm,
    input: &FloatTensor,
    width: usize,
    epsilon: f32,
    recorded: bool,
) -> Option<Result<FloatTensor, Singular>> {
    let step = LineStep {
        norm,
        width,
        epsilon,
    };
    if let Ok(tracked) = input.clone().try_into_primitive::<Autodiff<Flex>>() {
        let (primitive, node) = tracked.into_parts();
        let output = match step.forward(&primitive, recorded) {
            Ok(output) => output,
            Err(singular) => return Some(Err(singular)),
        };
        let result = match step
            .prepare::<NoCheckpointing>([node])
            .compute_bound()
            .stateful()
        {
            OpsKind::Tracked(prep) => prep.finish(primitive, output),
            OpsKind::UnTracked(prep) => prep.finish(output),
        };
        return Some(Ok(Tensor::from_primitive::<Autodiff<Flex>>(result)));
    }
    let plain = input.clone().try_into_primitive::<Flex>().ok()?;
    Some(
        step.forward(&plain, false)
            .map(Tensor::from_primitive::<Flex>),
    )
}

/// The norm of lines of `width` numbers, as a step that passes its gradient back.
#[derive(Debug, Clone, Copy)]
struct LineStep {
    norm: Norm,
    width: usize,
    epsilon: f32,
}

impl LineStep {
    /// The norm of every line of `input`. With `refuse_singular`, a line without a
    /// derivative is refused.
    fn forward(&self, input: &FlexTensor, refuse_singular: bool) -> Result<FlexTensor, Singular> {
        let shape = input.shape();
        let input = contiguous(input);
        let values = floats(&input);
        let mut result = Vec::with_capacity(values.len());
        let mut centered = Vec::with_capacity(self.width);
        for line in values.chunks(self.width.max(1)) {
            let statistics = self.statistics(line, &mut centered);
            if refuse_singular && self.singular(&statistics) {
                return Err(Singular);
            }
            match statistics {
                Statistics::Broken => result.extend(line.iter().map(|_| f32::NAN)),
                Statistics::Sound { deviation, .. } => {
                    result.extend(centered.iter().map(|&c| {
                        if deviation > 0.0 {
                            (c / deviation) as f32
                        } else {
                            // Without spread and with epsilon 0: the limit 0.
                            0.0
                        }
                    }));
                }
            }
        }
        Ok(FlexTensor::from_data(TensorData::new(result, shape)))
    }

    /// The statistics of a line, with `centered` set to the line minus its mean (the line
    /// itself for the root mean square norm), each to the rounding of `f64`.
    fn statistics(&self, line: &[f32], centered: &mut Vec<f64>) -> Statistics {
        centered.clear();
        if line.iter().any(|x| !x.is_finite()) {
            return Statistics::Broken;
        }
        let count = line.len() as f64;
        match self.norm {
            Norm::Layer => centered.extend(
                lifted(line)
                    .into_iter()
                    .map(|scaled| scaled.value() / count),
            ),
            Norm::RootMeanSquare => centered.extend(line.iter().map(|&x| f64::from(x))),
        }
        let squares = centered.iter().map(|c| c * c).sum::<f64>() / count;
        let total = squares + f64::from(self.epsilon);
        Statistics::Sound {
            squares,
            deviation: total.sqrt(),
        }
    }

    /// Whether a line has no derivative with `epsilon` 0, or one beyond `f32`.
    fn singular(&self, statistics: &Statistics) -> bool {
        let Statistics::Sound { deviation, .. } = *statistics else {
            return false;
        };
        if self.epsilon != 0.0 || (self.norm == Norm::Layer && self.width < 2) {
            return false;
        }
        // Of two numbers (layer norm) or one (root mean square norm) the derivative is
        // `epsilon / s^3` times a projection, 0 with epsilon 0: only a line without any
        // spread has none. Wider lines have a derivative of size `1 / s` besides.
        let narrow = match self.norm {
            Norm::Layer => self.width <= 2,
            Norm::RootMeanSquare => self.width <= 1,
        };
        deviation == 0.0 || (!narrow && 1.0 / deviation > f64::from(f32::MAX))
    }

    /// The gradient of `line` for the gradient `grad` that reaches its result; `centered`
    /// is room for the centred line.
    fn line_gradient(&self, line: &[f32], grad: &[f32], centered: &mut Vec<f64>) -> Vec<f32> {
        if grad.iter().all(|&g| g == 0.0) {
            return vec![0.0; line.len()];
        }
        let Statistics::Sound { squares, deviation } = self.statistics(line, centered) else {
            return vec![f32::NAN; line.len()];
        };
        if self.norm == Norm::Layer && line.len() < 2 {
            return vec![0.0; line.len()];
        }
        if deviation == 0.0 {
            // No derivative; such a line is refused before it is recorded.
            return vec![f32::NAN; line.len()];
        }
        let count = line.len() as f64;
        let epsilon = f64::from(self.epsilon);
        let cube = deviation * deviation * deviation;
        let (weights, rest) = match self.norm {
            Norm::Layer => layer_parts(line, grad),
            Norm::RootMeanSquare => square_parts(line, grad),
        };
        let mixed = compensated_sum(centered.iter().zip(&rest).map(|(&c, &d)| c * d)) / count;
        weights
            .iter()
            .zip(&rest)
            .zip(centered.iter())
            .map(|((&u, &d), &c)| ((epsilon * u + (d * squares - c * mixed)) / cube) as f32)
            .collect()
    }
}

/// The weights `u` of the root mean square norm and their rest `d` beside the line: with
/// `r` the place of the largest number of the line, `d_j = (u_j x_r - u_r x_j) / x_r`.
/// Each product of two `f32` is exact in `f64`, so where `u` is parallel to the line the
/// rest is exactly 0.
fn square_parts(line: &[f32], grad: &[f32]) -> (Vec<f64>, Vec<f64>) {
    let weights: Vec<f64> = grad.iter().map(|&g| f64::from(g)).collect();
    let r = largest(line.iter().map(|&x| f64::from(x)));
    let (pivot, at_pivot) = (f64::from(line[r]), weights[r]);
    let rest = if pivot == 0.0 {
        vec![0.0; line.len()]
    } else {
        line.iter()
            .zip(&weights)
            .map(|(&x, &u)| (u * pivot - at_pivot * f64::from(x)) / pivot)
            .collect()
    };
    (weights, rest)
}

/// The weights `u'` of the layer norm, minus their mean, and their rest `d` beside the
/// centred line `c`: `d_j = (u'_j c_r - u'_r c_j) / c_r`. Both `u'` and `c` are first
/// formed as `n` times themselves in [`Wide`] numbers, and so is each difference: where
/// `u'` is parallel to `c` the rest is 0 to about 2^-104 of `u'`, so that it does not
/// drown `epsilon u'` unless the variance of the line exceeds epsilon some 2^80 times.
fn layer_parts(line: &[f32], grad: &[f32]) -> (Vec<f64>, Vec<f64>) {
    let count = line.len() as f64;
    let lines = lifted(line);
    let weights = lifted(grad);
    let r = largest(lines.iter().map(|scaled| scaled.high));
    let (pivot, at_pivot) = (lines[r], weights[r]);
    let rest = if pivot.high == 0.0 {
        vec![0.0; line.len()]
    } else {
        let below = count * pivot.value();
        lines
            .iter()
            .zip(&weights)
            .map(|(&c, &u)| u.times(pivot).minus(at_pivot.times(c)).value() / below)
            .collect()
    };
    let weights = weights.iter().map(|u| u.value() / count).collect();
    (weights, rest)
}

/// The place of the first number of the largest size.
fn largest(values: impl Iterator<Item = f64>) -> usize {
    let mut best = (0, 0.0_f64);
    for (index, value) in values.enumerate() {
        if value.abs() > best.1 {
            best = (index, value.abs());
        }
    }
    best.0
}

/// `n` times every number of `values` minus their mean, `n` being their count: each `n x_j`
/// minus the sum of all, in [`Wide`] numbers.
fn lifted(values: &[f32]) -> Vec<Wide> {
    let count = values.len() as f64;
    let total = values
        .iter()
        .fold(Wide::of(0.0), |sum, &x| sum.plus(Wide::of(f64::from(x))));
    values
        .iter()
        .map(|&x| Wide::of(count * f64::from(x)).minus(total))
        .collect()
}

/// A number as the sum of two `f64` that do not overlap, `high + low`: about 106 bits.
/// Sums and products of [`Wide`] numbers are correct to about 2^-104 of their size, with
/// operations of plain `f64` (no fused multiply-add needed).
#[derive(Debug, Clone, Copy)]
struct Wide {
    high: f64,
    low: f64,
}

impl Wide {
    fn of(value: f64) -> Self {
        Self {
            high: value,
            low: 0.0,
        }
    }

    fn value(self) -> f64 {
        self.high + self.low
    }

    fn plus(self, other: Self) -> Self {
        let (sum, error) = two_sum(self.high, other.high);
        let (high, low) = quick_two_sum(sum, error + self.low + other.low);
        Self { high, low }
    }

    fn minus(self, other: Self) -> Self {
        self.plus(Self {
            high: -other.high,
            low: -other.low,
        })
    }

    fn times(self, other: Self) -> Self {
        let (product, error) = two_product(self.high, other.high);
        let cross = self.high * other.low + self.low * other.high;
        let (high, low) = quick_two_sum(product, error + cross);
        Self { high, low }
    }
}

/// `a + b` and its rounding error, exactly (Knuth).
fn two_sum(a: f64, b: f64) -> (f64, f64) {
    let sum = a + b;
    let part = sum - a;
    (sum, (a - (sum - part)) + (b - part))
}

/// `a + b` and its rounding error, for `|a|` at least `|b|` (Dekker).
fn quick_two_sum(a: f64, b: f64) -> (f64, f64) {
    let sum = a + b;
    (sum, b - (sum - a))
}

/// `a b` and its rounding error, exactly, by splitting both into halves (Dekker). Exact
/// for numbers far below 2^996, as every number here is.
fn two_product(a: f64, b: f64) -> (f64, f64) {
    let product = a * b;
    let (a_high, a_low) = split(a);
    let (b_high, b_low) = split(b);
    let error = ((a_high * b_high - product) + a_high * b_low + a_low * b_high) + a_low * b_low;
    (product, error)
}

/// `a` as two halves of 26 bits each that add up to it exactly.
fn split(a: f64) -> (f64, f64) {
    const FACTOR: f64 = 134_217_729.0; // 2^27 + 1
    let scaled = FACTOR * a;
    let high = scaled - (scaled - a);
    (high, a - high)
}

/// What the norm needs to know of a line.
#[derive(Debug, Clone, Copy)]
enum Statistics {
    /// The line holds a number that is not finite.
    Broken,
    /// A finite line: the mean of the squares of its numbers minus their mean (of the
    /// numbers themselves for the root mean square norm), and the root of that mean plus
    /// epsilon.
    Sound { squares: f64, deviation: f64 },
}
impl Backward<Flex, 1> for LineStep {
    type State = FlexTensor;

    fn backward(
        self,
        ops: Ops<Self::State, 1>,
        grads: &mut Gradients,
        _checkpointer: &mut Checkpointer,
    ) {
        let input = ops.state;
        unary::<Flex, _>(ops.parents, ops.node, grads, |grad| {
            let shape = grad.shape();
            let (input, grad) = (contiguous(&input), contiguous(&grad));
            let (values, gradient) = (floats(&input), floats(&grad));
            let width = self.width.max(1);
            let mut result = Vec::with_capacity(values.len());
            let mut centered = Vec::with_capacity(width);
            for (line, grad) in values.chunks(width).zip(gradient.chunks(width)) {
                result.extend(self.line_gradient(line, grad, &mut centered));
            }
            FlexTensor::from_data(TensorData::new(result, shape))
        });
    }
}

/// The sum of `values` with Neumaier's compensation: exact up to the rounding of the
/// result for sums whose parts cancel.
fn compensated_sum(values: impl Iterator<Item = f64>) -> f64 {
    let (mut sum, mut lost) = (0.0_f64, 0.0_f64);
    for value in values {
        let next = sum + value;
        lost += if sum.abs() >= value.abs() {
            (sum - next) + value
        } else {
            (value - next) + sum
        };
        sum = next;
    }
    sum + lost
}

/// The tensor with its values in order in memory.
fn contiguous(tensor: &FlexTensor) -> FlexTensor {
    if tensor.as_slice::<f32>().is_some() {
        tensor.clone()
    } else {
        tensor.to_contiguous()
    }
}

/// The values of a tensor made by [`contiguous`].
fn floats(tensor: &FlexTensor) -> &[f32] {
    match tensor.as_slice::<f32>() {
        Some(values) => values,
        None => unreachable!("the engine keeps floating point numbers as f32 only"),
    }
}
