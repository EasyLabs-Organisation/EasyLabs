//! Element-wise operations whose derivatives the engine computes itself.
//!
//! The value of each operation is Burn's, computed by one plain operation as before. Its
//! derivative follows one rule, the same for every operation here: `exp`, `log`, `sqrt`,
//! `tanh`, the sigmoid, `abs`, `relu`, GELU, the product and the quotient. With `g` the
//! gradient that reaches the result and `x` an operand:
//!
//! - **A zero stays zero.** Where `g` is 0 (of either sign), the operand receives exactly
//!   +0, whatever the operands hold. A path that does not count is never spoiled: not by
//!   an infinite derivative (the logarithm at 0, a quotient by 0), not by an operand that
//!   is infinite or NaN. This is a choice for `0 * inf`, which has no value.
//! - **Exact where it exists.** Where the operands are finite and inside the domain, the
//!   operand receives `g f'(x)` rounded to `f32`: correct to a few units in its last place,
//!   relative to itself, down to the smallest subnormal number, and plus or minus infinity
//!   where it lies beyond the largest `f32`. No intermediate value leaves the range on the
//!   way: `exp(89)` with `g = 0.5` gives about `2.2e38`, the quotient `a / b` with
//!   `a = b = 1e-30` gives `-1e30` for `b`.
//! - **Limits at infinity.** For an infinite operand, the limit: `exp` at minus infinity
//!   gives 0 and at infinity infinity (times the sign of `g`), `tanh` and the sigmoid give
//!   0, `log` and `sqrt` at infinity give 0, `abs` gives `g` times the sign, GELU gives `g`
//!   at infinity and 0 at minus infinity, a product gives `g` times the other operand, a
//!   quotient by infinity 0 and the derivative for the divisor of an infinite dividend
//!   plus or minus infinity.
//! - **An infinite slope.** `log` and `sqrt` at 0 (of either sign), the quotient by 0:
//!   infinity times the sign of `g` (and of the other operand).
//! - **No derivative: NaN.** Where the derivative does not exist, the operand receives NaN:
//!   an operand that is NaN, `log` and `sqrt` of a negative number or of minus infinity,
//!   the quotient `0 / 0` and `inf / inf` and the product `0 * inf` for the operand that
//!   meets the other one. A step whose gradient holds NaN is refused by the optimizers.
//! - **Kinks.** `abs` at 0 gives 0, a subgradient; `relu` passes `g` where `x` is above 0
//!   and 0 where it is 0 or below.
//!
//! Composed operations follow from these by the chain rule, with every gradient on the way
//! an `f32`: `c * log(x)` at `c = x = 1e-39` gives the derivative 1, `exp(log(x))` at
//! `x = 1e-39` gives 1 (to the rounding of the logarithm on the way). Where a gradient on
//! the way lies beyond the largest `f32`, it is infinite, and the composition does not
//! repair it: `log(exp(x))` at `x = -90` passes back the reciprocal of `e^-90`, about
//! `1.2e39`, so its derivative is infinite, not 1. Where a value on the way is not
//! representable, the same holds: `exp(90)` is infinite and so is its derivative,
//! whatever comes after it. An infinite or NaN gradient is never a finite number that is
//! wrong; the optimizers refuse a step with one.
//!
//! On the processor, every derivative is computed in one pass in main memory, in `f64`
//! where `f32` could leave its range. On a graphics card, the same rule is followed with
//! operations in `f32`, arranged so that no intermediate value leaves the range where the
//! result does not; see [`Cube`] below for the one place where it is less exact.

use crate::tensor::FloatTensor;
use burn::backend::{
    Autodiff, Backend, BackendTypes, Cube, DispatchKindConversion, DispatchTensor,
    DispatchTensorKind, Flex, TensorMetadata,
    autodiff::{
        checkpoint::{base::Checkpointer, strategy::NoCheckpointing},
        grads::Gradients,
        ops::{Backward, Ops, OpsKind, binary, unary},
    },
    flex::{FlexTensor, ops::unary::erf_f64},
};
use burn::tensor::{Tensor, TensorData, activation};
use std::f64::consts::{FRAC_1_SQRT_2, PI};

/// The floating point primitive of the backend `B`.
type Primitive<B> = <B as BackendTypes>::FloatTensorPrimitive;

/// An element-wise operation of one operand.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Curve {
    Exp,
    Log,
    Sqrt,
    Tanh,
    Sigmoid,
    Abs,
    Relu,
    Gelu,
}

/// An element-wise operation of two operands of the same shape.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Pair {
    Product,
    Quotient,
}

/// Which operand of a [`Pair`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Side {
    Left,
    Right,
}

/// `curve` of every element of `input`, with the derivative of the rule above recorded
/// through it. A tensor on neither of the two backends of the engine, which does not
/// happen, is given Burn's own derivative.
pub(super) fn curve(curve: Curve, input: FloatTensor) -> FloatTensor {
    if let Ok(recorded) = input.clone().try_into_primitive::<Autodiff<Flex>>() {
        return Tensor::from_primitive::<Autodiff<Flex>>(record_curve::<Flex>(curve, recorded));
    }
    if let Ok(recorded) = input.clone().try_into_primitive::<Autodiff<Cube>>() {
        return Tensor::from_primitive::<Autodiff<Cube>>(record_curve::<Cube>(curve, recorded));
    }
    value(curve, input)
}

/// `curve` of every element, without recording a derivative through it: Burn's operation,
/// and for GELU on a graphics card [`bounded_gelu`].
pub(super) fn value(curve: Curve, input: FloatTensor) -> FloatTensor {
    if curve == Curve::Gelu && !on_processor(&input) {
        bounded_gelu(input)
    } else {
        plain_curve(curve, input)
    }
}

/// Whether `tensor` lies in main memory, with or without the recording.
pub(super) fn on_processor(tensor: &FloatTensor) -> bool {
    match tensor.clone().into_dispatch().kind {
        DispatchTensorKind::Flex(_) => true,
        DispatchTensorKind::Autodiff(inner) => matches!(*inner, DispatchTensorKind::Flex(_)),
        _ => false,
    }
}

/// `pair` of matching elements of `left` and `right`, which have the same shape, with the
/// derivative of the rule above recorded through both.
pub(super) fn pair(pair: Pair, left: FloatTensor, right: FloatTensor) -> FloatTensor {
    // A constant without the recording joins it, as Burn would do for the operation.
    let (left, right) = if left.is_autodiff() || right.is_autodiff() {
        (left.autodiff(), right.autodiff())
    } else {
        (left, right)
    };
    if let (Ok(one), Ok(other)) = (
        left.clone().try_into_primitive::<Autodiff<Flex>>(),
        right.clone().try_into_primitive::<Autodiff<Flex>>(),
    ) {
        return Tensor::from_primitive::<Autodiff<Flex>>(record_pair::<Flex>(pair, one, other));
    }
    if let (Ok(one), Ok(other)) = (
        left.clone().try_into_primitive::<Autodiff<Cube>>(),
        right.clone().try_into_primitive::<Autodiff<Cube>>(),
    ) {
        return Tensor::from_primitive::<Autodiff<Cube>>(record_pair::<Cube>(pair, one, other));
    }
    plain_pair(pair, left, right)
}

/// `curve` as the engine has always computed it: one operation of Burn.
fn plain_curve(curve: Curve, input: FloatTensor) -> FloatTensor {
    match curve {
        Curve::Exp => input.exp(),
        Curve::Log => input.log(),
        Curve::Sqrt => input.sqrt(),
        Curve::Tanh => input.tanh(),
        Curve::Sigmoid => activation::sigmoid(input),
        Curve::Abs => input.abs(),
        Curve::Relu => activation::relu(input),
        Curve::Gelu => activation::gelu(input),
    }
}

/// `pair` as the engine has always computed it: one operation of Burn.
fn plain_pair(pair: Pair, left: FloatTensor, right: FloatTensor) -> FloatTensor {
    match pair {
        Pair::Product => left.mul(right),
        Pair::Quotient => left.div(right),
    }
}

/// The step that passes the gradient of a [`Curve`] back, with its input and its result.
#[derive(Debug)]
struct CurveStep(Curve);

impl<B: Slopes> Backward<B, 1> for CurveStep {
    type State = (Primitive<B>, Primitive<B>);

    fn backward(
        self,
        ops: Ops<Self::State, 1>,
        grads: &mut Gradients,
        _checkpointer: &mut Checkpointer,
    ) {
        let (input, output) = ops.state;
        unary::<B, _>(ops.parents, ops.node, grads, |grad| {
            B::curve_slope(self.0, input, output, grad)
        });
    }
}

/// The step that passes the gradient of a [`Pair`] back, with both operands.
#[derive(Debug)]
struct PairStep(Pair);

impl<B: Slopes> Backward<B, 2> for PairStep {
    type State = (Primitive<B>, Primitive<B>);

    fn backward(
        self,
        ops: Ops<Self::State, 2>,
        grads: &mut Gradients,
        _checkpointer: &mut Checkpointer,
    ) {
        let (left, right) = ops.state;
        let (left_again, right_again) = (left.clone(), right.clone());
        binary::<B, _, _>(
            ops.parents,
            ops.node,
            grads,
            |grad| B::pair_slope(self.0, Side::Left, left, right, grad),
            |grad| B::pair_slope(self.0, Side::Right, left_again, right_again, grad),
        );
    }
}

/// Computes `curve` of `input` and records [`CurveStep`] for it.
fn record_curve<B: Slopes>(curve: Curve, input: Primitive<Autodiff<B>>) -> Primitive<Autodiff<B>> {
    let (primitive, node) = input.into_parts();
    let output = B::curve(curve, primitive.clone());
    match CurveStep(curve)
        .prepare::<NoCheckpointing>([node])
        .compute_bound()
        .stateful()
    {
        OpsKind::Tracked(prep) => prep.finish((primitive, output.clone()), output),
        OpsKind::UnTracked(prep) => prep.finish(output),
    }
}

/// Computes `pair` of `left` and `right` and records [`PairStep`] for it.
fn record_pair<B: Slopes>(
    pair: Pair,
    left: Primitive<Autodiff<B>>,
    right: Primitive<Autodiff<B>>,
) -> Primitive<Autodiff<B>> {
    let (left, left_node) = left.into_parts();
    let (right, right_node) = right.into_parts();
    let output = B::pair(pair, left.clone(), right.clone());
    match PairStep(pair)
        .prepare::<NoCheckpointing>([left_node, right_node])
        .compute_bound()
        .stateful()
    {
        OpsKind::Tracked(prep) => prep.finish((left, right), output),
        OpsKind::UnTracked(prep) => prep.finish(output),
    }
}

/// A backend for which this module computes values and derivatives.
trait Slopes: Backend {
    /// `curve` of every element.
    fn curve(curve: Curve, input: Primitive<Self>) -> Primitive<Self>;
    /// The gradient `grad` of the result of `curve` passed back to its input.
    fn curve_slope(
        curve: Curve,
        input: Primitive<Self>,
        output: Primitive<Self>,
        grad: Primitive<Self>,
    ) -> Primitive<Self>;
    /// `pair` of matching elements.
    fn pair(pair: Pair, left: Primitive<Self>, right: Primitive<Self>) -> Primitive<Self>;
    /// The gradient `grad` of the result of `pair` passed back to the operand on `side`.
    fn pair_slope(
        pair: Pair,
        side: Side,
        left: Primitive<Self>,
        right: Primitive<Self>,
        grad: Primitive<Self>,
    ) -> Primitive<Self>;
}

/// The tensor of the high-level interface for a primitive of `B`, without the recording.
fn lift<B>(primitive: Primitive<B>) -> FloatTensor
where
    B: Backend,
    DispatchTensor: DispatchKindConversion<B>,
{
    Tensor::from_primitive::<B>(primitive)
}

/// The primitive of `B` of a tensor made by [`lift`] and plain operations on it.
fn lower<B>(tensor: FloatTensor) -> Primitive<B>
where
    B: Backend,
    DispatchTensor: DispatchKindConversion<B>,
{
    match tensor.try_into_primitive::<B>() {
        Ok(primitive) => primitive,
        // Operations on a tensor of one backend give a tensor of that backend.
        Err(error) => unreachable!("a tensor changed its backend: {error:?}"),
    }
}

impl Slopes for Flex {
    fn curve(curve: Curve, input: FlexTensor) -> FlexTensor {
        lower::<Flex>(plain_curve(curve, lift::<Flex>(input)))
    }

    fn curve_slope(
        curve: Curve,
        input: FlexTensor,
        output: FlexTensor,
        grad: FlexTensor,
    ) -> FlexTensor {
        match curve {
            Curve::Exp => each(&[&input, &output], &grad, |[x, y], g| exp_slope(x, y, g)),
            Curve::Log => each(&[&input], &grad, |[x], g| log_slope(x, g)),
            Curve::Sqrt => each(&[&output], &grad, |[y], g| sqrt_slope(y, g)),
            Curve::Tanh => each(&[&input], &grad, |[x], g| tanh_slope(x, g)),
            Curve::Sigmoid => each(&[&input], &grad, |[x], g| sigmoid_slope(x, g)),
            Curve::Abs => each(&[&input], &grad, |[x], g| abs_slope(x, g)),
            Curve::Relu => each(&[&input], &grad, |[x], g| relu_slope(x, g)),
            Curve::Gelu => each(&[&input], &grad, |[x], g| gelu_slope(x, g)),
        }
    }

    fn pair(pair: Pair, left: FlexTensor, right: FlexTensor) -> FlexTensor {
        lower::<Flex>(plain_pair(pair, lift::<Flex>(left), lift::<Flex>(right)))
    }

    fn pair_slope(
        pair: Pair,
        side: Side,
        left: FlexTensor,
        right: FlexTensor,
        grad: FlexTensor,
    ) -> FlexTensor {
        match (pair, side) {
            (Pair::Product, Side::Left) => each(&[&right], &grad, |[b], g| product_slope(b, g)),
            (Pair::Product, Side::Right) => each(&[&left], &grad, |[a], g| product_slope(a, g)),
            (Pair::Quotient, Side::Left) => each(&[&right], &grad, |[b], g| dividend_slope(b, g)),
            (Pair::Quotient, Side::Right) => {
                each(&[&left, &right], &grad, |[a, b], g| divisor_slope(a, b, g))
            }
        }
    }
}

/// The values of a tensor of the processor, in the order of its shape.
fn contiguous(tensor: &FlexTensor) -> FlexTensor {
    if tensor.as_slice::<f32>().is_some() {
        tensor.clone()
    } else {
        tensor.to_contiguous()
    }
}

/// A tensor of the shape of `grad` whose every element is `slope` of the matching elements
/// of `operands` and of `grad`. All of them have the same shape.
fn each<const N: usize>(
    operands: &[&FlexTensor; N],
    grad: &FlexTensor,
    slope: impl Fn([f32; N], f32) -> f32,
) -> FlexTensor {
    let shape = grad.shape();
    let operands = operands.map(contiguous);
    let grad = contiguous(grad);
    let (Some(gradient), Some(values)) = (grad.as_slice::<f32>(), slices(&operands)) else {
        unreachable!("the engine keeps floating point numbers as f32 only")
    };
    let result: Vec<f32> = gradient
        .iter()
        .enumerate()
        .map(|(index, &g)| slope(values.map(|operand| operand[index]), g))
        .collect();
    FlexTensor::from_data(TensorData::new(result, shape))
}

/// The values of each tensor, if all hold `f32` in order.
fn slices<const N: usize>(tensors: &[FlexTensor; N]) -> Option<[&[f32]; N]> {
    let mut values = [&[][..]; N];
    for (value, tensor) in values.iter_mut().zip(tensors) {
        *value = tensor.as_slice::<f32>()?;
    }
    Some(values)
}

/// The gradient `g` times a derivative computed in `f64`, rounded once to `f32`. A zero
/// gradient gives +0 whatever the derivative.
fn times(g: f32, derivative: f64) -> f32 {
    if g == 0.0 {
        0.0
    } else {
        (f64::from(g) * derivative) as f32
    }
}

/// `exp` at `x` with the result `y`: `g e^x`.
fn exp_slope(x: f32, y: f32, g: f32) -> f32 {
    if g == 0.0 {
        0.0
    } else if y.is_normal() {
        // Exact: the product of two f32 is rounded once.
        g * y
    } else {
        // Beyond the largest f32, near or below the smallest normal one, at an infinite x,
        // or NaN: e^x in f64 holds what f32 cannot, and the product is rounded once.
        (f64::from(g) * f64::from(x).exp()) as f32
    }
}

/// `log` at `x`: `g / x`, NaN below 0.
fn log_slope(x: f32, g: f32) -> f32 {
    if g == 0.0 {
        0.0
    } else if x < 0.0 {
        f32::NAN
    } else {
        // One division, rounded once. Its size is that of `x`, so -0 counts as 0 and
        // gives infinity with the sign of `g`; infinity gives 0; NaN stays NaN.
        g / x.abs()
    }
}

/// `sqrt` with the result `y`: `g / (2 y)`.
fn sqrt_slope(y: f32, g: f32) -> f32 {
    if g == 0.0 {
        0.0
    } else {
        // The root of an f32 is a normal number, so doubling it is exact; the root of -0 is
        // -0 and counts as 0. The root of a negative number is NaN, and so is this.
        g / (2.0 * y.abs())
    }
}

/// `tanh` at `x`: `g (1 - tanh(x)^2) = g 4t / (1 + t)^2` with `t = e^(-2|x|)`, which keeps
/// its digits where `tanh(x)` is 1 in `f32`.
fn tanh_slope(x: f32, g: f32) -> f32 {
    let t = (-2.0 * f64::from(x).abs()).exp();
    times(g, 4.0 * t / ((1.0 + t) * (1.0 + t)))
}

/// The sigmoid at `x`: `g s(x) (1 - s(x)) = g t / (1 + t)^2` with `t = e^(-|x|)`.
fn sigmoid_slope(x: f32, g: f32) -> f32 {
    let t = (-f64::from(x).abs()).exp();
    times(g, t / ((1.0 + t) * (1.0 + t)))
}

/// `abs` at `x`: `g` times the sign of `x`, 0 at 0.
fn abs_slope(x: f32, g: f32) -> f32 {
    if g == 0.0 {
        0.0
    } else if x.is_nan() {
        f32::NAN
    } else if x == 0.0 {
        0.0
    } else {
        g * x.signum()
    }
}

/// `relu` at `x`: `g` above 0, 0 at 0 and below, NaN at NaN, which has no sign.
fn relu_slope(x: f32, g: f32) -> f32 {
    if g == 0.0 {
        0.0
    } else if x.is_nan() {
        f32::NAN
    } else if x > 0.0 {
        g
    } else {
        0.0
    }
}

/// GELU at `x`: `g (Phi(x) + x phi(x))`.
fn gelu_slope(x: f32, g: f32) -> f32 {
    times(g, gelu_derivative(f64::from(x)))
}

/// The derivative of GELU, `Phi(x) + x phi(x)`, to a few units in the last place of `f32`
/// relative to itself: the normal distribution `Phi` below -3 from its tail
/// ([`mills_ratio`]), where `1 + erf` would cancel.
pub(super) fn gelu_derivative(x: f64) -> f64 {
    if x == f64::INFINITY {
        return 1.0;
    }
    if x == f64::NEG_INFINITY {
        return 0.0;
    }
    // The square of a size above about 1e154 is infinite, and the density then 0, as it
    // is to the precision of f64 from a size of about 40 on.
    let density = (-0.5 * x * x).exp() / (2.0 * PI).sqrt();
    let below = if x < -3.0 {
        density * mills_ratio(-x)
    } else {
        0.5 * (1.0 + erf_f64(x * FRAC_1_SQRT_2))
    };
    below + x * density
}

/// The Mills ratio of the normal distribution at `y >= 3`: how much of it lies above `y`,
/// divided by its density at `y`. It is the continued fraction of Laplace, `1 / (y + 1 / (y + 2
/// / (y + 3 / ...)))`, evaluated from the back; with 40 levels its relative error is below
/// `1e-14` from 3 on.
fn mills_ratio(y: f64) -> f64 {
    const LEVELS: u32 = 40;
    let mut fraction = y;
    for level in (1..=LEVELS).rev() {
        fraction = y + f64::from(level) / fraction;
    }
    1.0 / fraction
}

/// The product with `other` for the gradient `g`: `g` times the other operand.
fn product_slope(other: f32, g: f32) -> f32 {
    if g == 0.0 { 0.0 } else { g * other }
}

/// The quotient by `b` for the dividend: `g / b`.
fn dividend_slope(b: f32, g: f32) -> f32 {
    if g == 0.0 { 0.0 } else { g / b }
}

/// The quotient `a / b` for the divisor: `-g a / b^2`. Each product of two f32 is exact in
/// `f64`, whose range holds the square of every f32, so only the quotient and the final
/// conversion round.
fn divisor_slope(a: f32, b: f32, g: f32) -> f32 {
    if g == 0.0 {
        0.0
    } else {
        let (a, b, g) = (f64::from(a), f64::from(b), f64::from(g));
        (-(g * a) / (b * b)) as f32
    }
}

impl Slopes for Cube {
    fn curve(curve: Curve, input: Primitive<Cube>) -> Primitive<Cube> {
        let input = lift::<Cube>(input);
        let result = match curve {
            Curve::Gelu => bounded_gelu(input),
            other => plain_curve(other, input),
        };
        lower::<Cube>(result)
    }

    fn curve_slope(
        curve: Curve,
        input: Primitive<Cube>,
        output: Primitive<Cube>,
        grad: Primitive<Cube>,
    ) -> Primitive<Cube> {
        let (x, y, g) = (
            lift::<Cube>(input),
            lift::<Cube>(output),
            lift::<Cube>(grad),
        );
        let slope = match curve {
            Curve::Exp => {
                // e^x in two halves: the product passes neither end of the range where the
                // result does not.
                let half = x.div_scalar(2.0).exp();
                g.clone().mul(half.clone()).mul(half)
            }
            Curve::Log => {
                let negative = x.clone().lower_elem(0.0);
                g.clone().div(x.abs()).mask_fill(negative, f32::NAN)
            }
            Curve::Sqrt => g.clone().div(y.abs().mul_scalar(2.0)),
            Curve::Tanh => {
                // g 4t^2 / (1 + t^2)^2 with t = e^(-|x|), the product in two halves.
                let t = x.abs().neg().exp();
                let twice = t.clone().mul_scalar(2.0);
                let below = t.clone().mul(t).add_scalar(1.0);
                g.clone()
                    .mul(twice.clone())
                    .mul(twice)
                    .div(below.clone().mul(below))
            }
            Curve::Sigmoid => {
                // g t / (1 + t)^2 with t = e^(-|x|), the product in two halves.
                let half = x.abs().div_scalar(-2.0).exp();
                let below = half.clone().mul(half.clone()).add_scalar(1.0);
                g.clone()
                    .mul(half.clone())
                    .mul(half)
                    .div(below.clone().mul(below))
            }
            Curve::Abs => {
                let undefined = x.clone().is_nan();
                g.clone().mul(x.sign()).mask_fill(undefined, f32::NAN)
            }
            Curve::Relu => {
                let undefined = x.clone().is_nan();
                g.clone()
                    .mask_fill(x.lower_equal_elem(0.0), 0.0)
                    .mask_fill(undefined, f32::NAN)
            }
            Curve::Gelu => g.clone().mul(gelu_derivative_on_device(x)),
        };
        lower::<Cube>(zero_stays_zero(slope, g))
    }

    fn pair(pair: Pair, left: Primitive<Cube>, right: Primitive<Cube>) -> Primitive<Cube> {
        lower::<Cube>(plain_pair(pair, lift::<Cube>(left), lift::<Cube>(right)))
    }

    fn pair_slope(
        pair: Pair,
        side: Side,
        left: Primitive<Cube>,
        right: Primitive<Cube>,
        grad: Primitive<Cube>,
    ) -> Primitive<Cube> {
        let (a, b, g) = (lift::<Cube>(left), lift::<Cube>(right), lift::<Cube>(grad));
        let slope = match (pair, side) {
            (Pair::Product, Side::Left) => g.clone().mul(b),
            (Pair::Product, Side::Right) => g.clone().mul(a),
            (Pair::Quotient, Side::Left) => g.clone().div(b),
            (Pair::Quotient, Side::Right) => divisor_slope_on_device(a, b, g.clone()),
        };
        lower::<Cube>(zero_stays_zero(slope, g))
    }
}

/// `slope` with +0 wherever `grad` is 0.
fn zero_stays_zero(slope: FloatTensor, grad: FloatTensor) -> FloatTensor {
    slope.mask_fill(grad.equal_elem(0.0), 0.0)
}

/// `-g a / b^2` in `f32`, from the candidate that keeps its digits: `-g (q / b)` with the
/// quotient `q = a / b` where `q / b` is a normal number, else `-((g a) / b) / b` where
/// `g a` is, else `-(g q) / b`. On a graphics card, without `f64`, this is the one
/// derivative of this module that can lose digits: where none of these is a normal number
/// while the result is, which needs operands near both ends of the range at once.
fn divisor_slope_on_device(a: FloatTensor, b: FloatTensor, g: FloatTensor) -> FloatTensor {
    let quotient = a.clone().div(b.clone());
    let twice = quotient.clone().div(b.clone());
    let first = g.clone().mul(twice.clone()).neg();
    let product = g.clone().mul(a);
    let second = product.clone().div(b.clone()).div(b.clone()).neg();
    let third = g.mul(quotient).div(b).neg();
    let normal = |tensor: FloatTensor| {
        let size = tensor.abs();
        size.clone()
            .greater_equal_elem(f32::MIN_POSITIVE)
            .bool_and(size.lower_equal_elem(f32::MAX))
    };
    third
        .mask_where(normal(product), second)
        .mask_where(normal(twice), first)
}

/// GELU on a graphics card as on the processor: Burn's GELU within `±10`, the input
/// itself above and 0 (of the sign of the input) below, where Burn's would double the
/// input on the way and pass the largest f32 from about `1.7e38` on.
fn bounded_gelu(input: FloatTensor) -> FloatTensor {
    const FLAT: f32 = 10.0;
    let outside = input.clone().abs().lower_equal_elem(FLAT).bool_not();
    let above = input.clone().greater_elem(FLAT);
    let near = input.clone().mask_fill(outside.clone(), 0.0);
    let vanished = input.clone().mul_scalar(0.0);
    activation::gelu(near)
        .mask_where(outside, vanished)
        .mask_where(above, input)
}

/// The derivative of GELU on a graphics card, in `f32`: as [`gelu_derivative`], with the
/// tail of the normal distribution below -3 from the same continued fraction. With 14 levels
/// its relative error is below that of the rounding.
fn gelu_derivative_on_device(x: FloatTensor) -> FloatTensor {
    const LEVELS: u8 = 14;
    let root_half = std::f32::consts::FRAC_1_SQRT_2;
    let density = x
        .clone()
        .mul(x.clone())
        .mul_scalar(-0.5)
        .exp()
        .mul_scalar(1.0 / (2.0 * std::f32::consts::PI).sqrt());
    let near = x
        .clone()
        .mul_scalar(root_half)
        .erf()
        .add_scalar(1.0)
        .mul_scalar(0.5);
    // Every input takes this way here. One that lies above -3 does not use the result and is
    // computed as -3, so that no division is by a number near 0.
    let in_tail = x.clone().lower_elem(-3.0);
    let y = x.clone().neg().mask_fill(in_tail.clone().bool_not(), 3.0);
    let mut fraction = y.clone();
    for level in (1..=LEVELS).rev() {
        fraction = fraction.recip().mul_scalar(f32::from(level)).add(y.clone());
    }
    let tail = density.clone().mul(fraction.recip());
    let below = near.mask_where(in_tail, tail);
    let finite = x.clone().abs().lower_equal_elem(f32::MAX);
    let sum = below.add(x.clone().mul(density));
    // At an infinite input the density times the input is NaN: the limits are 1 and 0.
    let limit = x.clone().greater_elem(0.0).float();
    sum.mask_where(finite.bool_not().bool_and(x.is_nan().bool_not()), limit)
}
