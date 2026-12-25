//! Matrix products: the same bits on every core of the processor, zeros kept in their
//! derivative, and the scores of a router with a gradient that keeps its digits.
//!
//! # The same bits on every core
//!
//! The library Burn multiplies matrices with on the processor (`gemm`) sums a product
//! over the shared axis in blocks whose length it takes from the size of the first level
//! cache of the core it first runs on: up to 512 numbers on every core, more on cores
//! with a larger cache. On a processor with cores of two kinds a product over more than
//! 512 numbers thus rounds differently depending on where the program started. Here every
//! product over more than 512 numbers is split into equal parts of at most 512 (the last
//! one shorter), each part is multiplied on its own and the parts are added in order. A
//! product over at most 512 numbers is one product, as before, bit for bit. The same holds
//! for the two products of the derivative: the gradient of the left side sums over the
//! columns of the result, that of the right side over its rows.
//!
//! On a graphics card a product is one product of Burn, as before; the engine does not
//! promise the same bits there.
//!
//! # Zeros in the derivative
//!
//! On the processor the two products of the derivative keep zeros, as the element-wise
//! operations do (see `exact.rs`): a term whose factor from the gradient is zero counts as
//! exactly +0, also where the other factor is infinite or NaN, so a position whose
//! gradient is zero adds nothing to the gradient of a matrix that all positions share.
//! Each product is computed as above. Only where its result holds a number that is not
//! finite, which zero times infinity or NaN always leaves behind, and the other factor
//! holds one too, the entries where such a factor meets a gradient of zero are computed
//! again:
//!
//! - where every factor that is not finite meets a gradient of zero, the entry is the
//!   product with those factors set to zero: the bits of the sum of its other terms;
//! - where one of them meets a gradient that is not zero, the entry is not finite: the sum
//!   in `f64` of the terms whose gradient is not zero. Its finite terms cannot leave the
//!   range there, so it is infinite with the sign of its infinite terms where they share
//!   one, and NaN where they do not or one of them is NaN.
//!
//! For finite factors nothing changes, bit for bit; the one extra pass reads the result.
//! The router's gradient with respect to its weight is such a product as well.
//!
//! # Router scores
//!
//! See [`easylabs_api::Ops::router_scores`].

use super::exact::on_processor;
use crate::tensor::{FloatTensor, RANK};
use burn::backend::{
    Autodiff, BackendTypes, Cube, Flex, TensorMetadata,
    autodiff::{
        checkpoint::{base::Checkpointer, strategy::NoCheckpointing},
        grads::Gradients,
        ops::{Backward, Ops, OpsKind, binary},
    },
    flex::FlexTensor,
};
use burn::tensor::{Int, Tensor, TensorData};

/// The longest part of a sum over the shared axis that is computed as one product.
pub(crate) const LONGEST_PART: usize = 512;

/// The floating point primitive of the backend `B`.
type Primitive<B> = <B as BackendTypes>::FloatTensorPrimitive;

/// The axis of the rows of a matrix in a tensor of the engine.
const ROWS: usize = RANK - 2;
/// The axis of the columns.
const COLUMNS: usize = RANK - 1;

/// The product of `left` `[.., n, k]` and `right` `[.., k, m]`, whose leading axes are
/// equal: on the processor split as described above, with a derivative whose two
/// products are split the same way.
pub(super) fn matmul(left: FloatTensor, right: FloatTensor) -> FloatTensor {
    if !on_processor(&left) {
        return left.matmul(right);
    }
    let (left, right) = joined(left, right);
    let recorded = (
        left.clone().try_into_primitive::<Autodiff<Flex>>(),
        right.clone().try_into_primitive::<Autodiff<Flex>>(),
    );
    if let (Ok(one), Ok(other)) = recorded {
        let (one, one_node) = one.into_parts();
        let (other, other_node) = other.into_parts();
        let output = lower(split_product(lift(one.clone()), lift(other.clone())));
        let result = match ProductStep
            .prepare::<NoCheckpointing>([one_node, other_node])
            .compute_bound()
            .stateful()
        {
            OpsKind::Tracked(prep) => prep.finish((one, other), output),
            OpsKind::UnTracked(prep) => prep.finish(output),
        };
        return Tensor::from_primitive::<Autodiff<Flex>>(result);
    }
    split_product(left.inner(), right.inner())
}

/// Both tensors with the recording if one of them has it, as Burn joins them for an
/// operation; both as they are otherwise.
fn joined(left: FloatTensor, right: FloatTensor) -> (FloatTensor, FloatTensor) {
    if left.is_autodiff() || right.is_autodiff() {
        (left.autodiff(), right.autodiff())
    } else {
        (left, right)
    }
}

/// The product of two plain tensors of the processor, split over the shared axis into
/// parts of at most [`LONGEST_PART`] numbers that are added in order.
fn split_product(left: FloatTensor, right: FloatTensor) -> FloatTensor {
    let shared = left.dims()[COLUMNS];
    if shared <= LONGEST_PART {
        return left.matmul(right);
    }
    let parts = shared.div_ceil(LONGEST_PART);
    let length = shared.div_ceil(parts);
    let mut start = 0;
    let mut sum: Option<FloatTensor> = None;
    while start < shared {
        let part = length.min(shared - start);
        let product = left
            .clone()
            .narrow(COLUMNS, start, part)
            .matmul(right.clone().narrow(ROWS, start, part));
        sum = Some(match sum {
            Some(sum) => sum.add(product),
            None => product,
        });
        start += part;
    }
    sum.unwrap_or_else(|| left.matmul(right))
}

/// The tensor of the high-level interface for a primitive of the processor.
fn lift(primitive: FlexTensor) -> FloatTensor {
    Tensor::from_primitive::<Flex>(primitive)
}

/// The primitive of the processor of a tensor made by [`lift`] and plain operations.
fn lower(tensor: FloatTensor) -> FlexTensor {
    match tensor.try_into_primitive::<Flex>() {
        Ok(primitive) => primitive,
        Err(error) => unreachable!("a tensor left main memory: {error:?}"),
    }
}

/// The step that passes the gradient of a split product back, with both sides.
#[derive(Debug)]
struct ProductStep;

impl Backward<Flex, 2> for ProductStep {
    type State = (FlexTensor, FlexTensor);

    fn backward(
        self,
        ops: Ops<Self::State, 2>,
        grads: &mut Gradients,
        _checkpointer: &mut Checkpointer,
    ) {
        let (left, right) = ops.state;
        binary::<Flex, _, _>(
            ops.parents,
            ops.node,
            grads,
            |grad| derivative_product(grad, right, Gradient::Left),
            |grad| derivative_product(grad, left, Gradient::Right),
        );
    }
}

/// Which factor of a product of the derivative is the gradient.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Gradient {
    Left,
    Right,
}

/// A product of the derivative of a product on the processor: `grad factor^T` for the
/// gradient of the left side (`factor` is the right side) or `factor^T grad` for that of
/// the right side (`factor` is the left side), over the last two axes with equal leading
/// axes. It is [`split_product`], with the zeros kept as described at the top.
fn derivative_product(grad: FlexTensor, factor: FlexTensor, gradient: Gradient) -> FlexTensor {
    // In order in memory, so that the product again with some numbers set to zero (below)
    // meets the same layout and rounds the same way, bit for bit.
    let factor = contiguous(&factor);
    let operands = |factor: &FlexTensor| {
        let turned = lift(factor.clone()).swap_dims(ROWS, COLUMNS);
        let grad = lift(grad.clone());
        match gradient {
            Gradient::Left => (grad, turned),
            Gradient::Right => (turned, grad),
        }
    };
    let product = |factor: &FlexTensor| {
        let (left, right) = operands(factor);
        contiguous(&lower(split_product(left, right)))
    };
    let plain = product(&factor);
    if floats(&plain).iter().all(|value| value.is_finite())
        || floats(&factor).iter().all(|value| value.is_finite())
    {
        return plain;
    }
    let zeroed: Vec<f32> = floats(&factor)
        .iter()
        .map(|&value| if value.is_finite() { value } else { 0.0 })
        .collect();
    let zeroed = FlexTensor::from_data(TensorData::new(zeroed, factor.shape().dims::<RANK>()));
    let kept = product(&zeroed);
    let (left, right) = operands(&factor);
    kept_zeros(&plain, &kept, left, right, gradient)
}

/// `plain`, the product `left right` of [`derivative_product`], with its entries where a
/// factor that is not finite meets a gradient of zero computed again; `kept` is the same
/// product with every factor that is not finite set to zero.
fn kept_zeros(
    plain: &FlexTensor,
    kept: &FlexTensor,
    left: FloatTensor,
    right: FloatTensor,
    gradient: Gradient,
) -> FlexTensor {
    let dims = left.dims();
    let (rows, shared, columns) = (dims[ROWS], dims[COLUMNS], right.dims()[COLUMNS]);
    let batches: usize = dims[..ROWS].iter().product();
    let (one, other) = (contiguous(&lower(left)), contiguous(&lower(right)));
    let (one, other, kept) = (floats(&one), floats(&other), floats(kept));
    // Entry `[b, r, c]` sums `one[b, r, s] other[b, s, c]` over `s`.
    let at_one = |b: usize, r: usize, s: usize| (b * rows + r) * shared + s;
    let at_other = |b: usize, s: usize, c: usize| (b * shared + s) * columns + c;
    let at_result = |b: usize, r: usize, c: usize| (b * rows + r) * columns + c;
    let mut again = vec![false; batches * rows * columns];
    for b in 0..batches {
        for s in 0..shared {
            match gradient {
                Gradient::Right => {
                    for r in (0..rows).filter(|&r| !one[at_one(b, r, s)].is_finite()) {
                        for c in (0..columns).filter(|&c| other[at_other(b, s, c)] == 0.0) {
                            again[at_result(b, r, c)] = true;
                        }
                    }
                }
                Gradient::Left => {
                    for c in (0..columns).filter(|&c| !other[at_other(b, s, c)].is_finite()) {
                        for r in (0..rows).filter(|&r| one[at_one(b, r, s)] == 0.0) {
                            again[at_result(b, r, c)] = true;
                        }
                    }
                }
            }
        }
    }
    let mut result = floats(plain).to_vec();
    for (place, _) in again.iter().enumerate().filter(|(_, again)| **again) {
        let (b, r, c) = (
            place / (rows * columns),
            place / columns % rows,
            place % columns,
        );
        let mut sum = 0.0_f64;
        let mut meets = false;
        for s in 0..shared {
            let (x, y) = (one[at_one(b, r, s)], other[at_other(b, s, c)]);
            let (from_gradient, from_factor) = match gradient {
                Gradient::Left => (x, y),
                Gradient::Right => (y, x),
            };
            if from_gradient == 0.0 {
                continue;
            }
            meets |= !from_factor.is_finite();
            sum += f64::from(x) * f64::from(y);
        }
        result[place] = if meets { sum as f32 } else { kept[place] };
    }
    FlexTensor::from_data(TensorData::new(result, plain.shape().dims::<RANK>()))
}

/// The scores `input weight` of a router, `input` `[rows, width]` and `weight` `[width,
/// experts]` as tensors of the engine; see [`easylabs_api::Ops::router_scores`].
pub(super) fn router_scores(input: FloatTensor, weight: FloatTensor) -> FloatTensor {
    let (input, weight) = joined(input, weight);
    if let (Ok(x), Ok(w)) = (
        input.clone().try_into_primitive::<Autodiff<Flex>>(),
        weight.clone().try_into_primitive::<Autodiff<Flex>>(),
    ) {
        return Tensor::from_primitive::<Autodiff<Flex>>(record_scores::<Flex>(x, w));
    }
    if let (Ok(x), Ok(w)) = (
        input.clone().try_into_primitive::<Autodiff<Cube>>(),
        weight.clone().try_into_primitive::<Autodiff<Cube>>(),
    ) {
        return Tensor::from_primitive::<Autodiff<Cube>>(record_scores::<Cube>(x, w));
    }
    matmul(input, weight)
}

/// Computes the scores and records [`ScoreStep`] for them.
fn record_scores<B: Routing>(
    input: Primitive<Autodiff<B>>,
    weight: Primitive<Autodiff<B>>,
) -> Primitive<Autodiff<B>> {
    let (x, x_node) = input.into_parts();
    let (w, w_node) = weight.into_parts();
    let scores = B::product(x.clone(), w.clone());
    match ScoreStep
        .prepare::<NoCheckpointing>([x_node, w_node])
        .compute_bound()
        .stateful()
    {
        OpsKind::Tracked(prep) => prep.finish((x, w, scores.clone()), scores),
        OpsKind::UnTracked(prep) => prep.finish(scores),
    }
}

/// The step that passes the gradient of router scores back, with the input, the weight
/// and the scores.
#[derive(Debug)]
struct ScoreStep;

impl<B: Routing> Backward<B, 2> for ScoreStep {
    type State = (Primitive<B>, Primitive<B>, Primitive<B>);

    fn backward(
        self,
        ops: Ops<Self::State, 2>,
        grads: &mut Gradients,
        _checkpointer: &mut Checkpointer,
    ) {
        let (x, w, scores) = ops.state;
        let x_again = x.clone();
        let w_again = w;
        binary::<B, _, _>(
            ops.parents,
            ops.node,
            grads,
            |grad| B::input_gradient(w_again, scores, grad),
            |grad| B::weight_gradient(x_again, grad),
        );
    }
}

/// A backend on which router scores are computed.
trait Routing: burn::backend::Backend {
    /// The product of the input and the weight.
    fn product(x: Primitive<Self>, w: Primitive<Self>) -> Primitive<Self>;
    /// The gradient of the weight: the input turned, times `grad`.
    fn weight_gradient(x: Primitive<Self>, grad: Primitive<Self>) -> Primitive<Self>;
    /// The gradient of the input, relative to the column of the largest score of a row.
    fn input_gradient(
        w: Primitive<Self>,
        scores: Primitive<Self>,
        grad: Primitive<Self>,
    ) -> Primitive<Self>;
}

impl Routing for Flex {
    fn product(x: FlexTensor, w: FlexTensor) -> FlexTensor {
        lower(split_product(lift(x), lift(w)))
    }

    fn weight_gradient(x: FlexTensor, grad: FlexTensor) -> FlexTensor {
        derivative_product(grad, x, Gradient::Right)
    }

    fn input_gradient(w: FlexTensor, scores: FlexTensor, grad: FlexTensor) -> FlexTensor {
        let dims = scores.shape();
        let (rows, experts) = (dims[ROWS], dims[COLUMNS]);
        let width = w.shape()[ROWS];
        let (w, scores, grad) = (contiguous(&w), contiguous(&scores), contiguous(&grad));
        let (w, scores, grad) = (floats(&w), floats(&scores), floats(&grad));
        let mut result = Vec::with_capacity(rows * width);
        for (line, gradient) in scores.chunks(experts).zip(grad.chunks(experts)) {
            if gradient.iter().all(|&g| g == 0.0) {
                result.extend(std::iter::repeat_n(0.0, width));
                continue;
            }
            let top = largest(line);
            for column in w.chunks(experts) {
                // The column of the largest score as the origin, where it is finite.
                let origin = match column[top] {
                    origin if origin.is_finite() => f64::from(origin),
                    _ => 0.0,
                };
                let (mut sum, mut lost) = (0.0_f64, 0.0_f64);
                for (&weight, &g) in column.iter().zip(gradient) {
                    if g == 0.0 {
                        continue;
                    }
                    let term = (f64::from(weight) - origin) * f64::from(g);
                    let next = sum + term;
                    lost += if sum.abs() >= term.abs() {
                        (sum - next) + term
                    } else {
                        (term - next) + sum
                    };
                    sum = next;
                }
                result.push((sum + lost) as f32);
            }
        }
        let mut shape = [1; RANK];
        shape[ROWS] = rows;
        shape[COLUMNS] = width;
        FlexTensor::from_data(TensorData::new(result, shape))
    }
}

/// The number of the first largest score of a line; NaN counts as smaller than anything.
fn largest(line: &[f32]) -> usize {
    let mut best = 0;
    for (index, &score) in line.iter().enumerate() {
        if score > line[best] || line[best].is_nan() {
            best = index;
        }
    }
    best
}

impl Routing for Cube {
    fn product(x: Primitive<Cube>, w: Primitive<Cube>) -> Primitive<Cube> {
        cube_lower(cube_lift(x).matmul(cube_lift(w)))
    }

    fn weight_gradient(x: Primitive<Cube>, grad: Primitive<Cube>) -> Primitive<Cube> {
        cube_lower(
            cube_lift(x)
                .swap_dims(ROWS, COLUMNS)
                .matmul(cube_lift(grad)),
        )
    }

    fn input_gradient(
        w: Primitive<Cube>,
        scores: Primitive<Cube>,
        grad: Primitive<Cube>,
    ) -> Primitive<Cube> {
        let (w, scores, grad) = (cube_lift(w), cube_lift(scores), cube_lift(grad));
        let [.., rows, experts] = scores.dims();
        let width = w.dims()[ROWS];
        let w: Tensor<2> = w.reshape([width, experts]);
        let scores: Tensor<2> = scores.reshape([rows, experts]);
        let grad: Tensor<2> = grad.reshape([rows, experts]);
        // [rows]: the column of the largest score of each row.
        let top: Tensor<1, Int> = scores.argmax(1).reshape([rows]);
        // [rows, width]: the weights of that column, 0 where they are not finite.
        let origin = w.clone().transpose().select(0, top);
        let finite = origin.clone().abs().lower_equal_elem(f32::MAX);
        let origin = origin.zeros_like().mask_where(finite, origin);
        // [rows, width, experts]: every column relative to the origin of its row.
        let shifted = w
            .unsqueeze_dim::<3>(0)
            .expand([rows, width, experts])
            .sub(origin.unsqueeze_dim::<3>(2).expand([rows, width, experts]));
        let grad = grad.unsqueeze_dim::<3>(1).expand([rows, width, experts]);
        let silent = grad.clone().equal_elem(0.0);
        let terms = shifted.mul(grad).mask_fill(silent, 0.0);
        let sum: Tensor<2> = terms.sum_dim(2).reshape([rows, width]);
        let mut shape = [1; RANK];
        shape[ROWS] = rows;
        shape[COLUMNS] = width;
        cube_lower(sum.reshape(shape))
    }
}

/// The tensor of the high-level interface for a primitive of a graphics card.
fn cube_lift(primitive: Primitive<Cube>) -> FloatTensor {
    Tensor::from_primitive::<Cube>(primitive)
}

/// The primitive of a graphics card of a tensor made by [`cube_lift`].
fn cube_lower(tensor: FloatTensor) -> Primitive<Cube> {
    match tensor.try_into_primitive::<Cube>() {
        Ok(primitive) => primitive,
        Err(error) => unreachable!("a tensor left the graphics card: {error:?}"),
    }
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
