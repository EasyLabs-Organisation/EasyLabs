//! The causal mix of attention, shared by `std.attention` and `std.grouped_attention`.
//!
//! Every position takes shares of the values of itself and the positions before it.
//! Nothing at a later position takes part in its output or its gradient, whatever the
//! later position holds: a matrix product multiplies a later value by a share of zero, and
//! zero times infinity is NaN, forwards and backwards. So every number that enters a
//! product here is made finite first, later shares are held at exactly zero also on the
//! way back, and a position that saw a number that is not finite (in its own input, in the
//! keys or values of itself or an earlier position, or in a score or a mix that left the
//! range of `f32`) is marked. The layer gives such a position NaN in every feature at the
//! very end, where its gradient stops; later positions never reach an earlier one.
//!
//! For inputs in range every step changes no bit: the results are those of the plain
//! formula.
//!
//! [`Guard`] serves the layers that work on every position on its own: their trainable
//! tensors are shared by all positions, and a position whose gradient is zero has to add
//! an exact zero to theirs. Where the products of the engine keep zeros in their
//! derivative ([`Ops::products_keep_zeros`], on the processor), it does that already and
//! the guard does nothing: such a layer computes the plain formula, also at a position
//! that holds a number that is not finite. Elsewhere the guard makes every number that
//! enters a product finite and marks the position as above.

use easylabs_api::{BlockError, Comparison, Ops, TensorHandle};

use super::shapes::{INPUT, refused};

/// Which scores of `[length, length]` belong to a later position: true above the diagonal,
/// where the column (the position looked at) comes after the row (the position looking).
fn later_positions(ops: &mut dyn Ops, length: usize) -> Result<TensorHandle, BlockError> {
    let places = (0..length)
        .map(i64::try_from)
        .collect::<Result<Vec<i64>, _>>()
        .map_err(|_| refused(INPUT, format!("has {length} positions, too many to number")))?;
    let rows = ops.tensor_i64(&[length, 1], &places)?;
    let columns = ops.tensor_i64(&[1, length], &places)?;
    Ok(ops.compare(Comparison::Greater, columns, rows)?)
}

/// The last axis of `tensor`.
fn last_axis(ops: &mut dyn Ops, tensor: TensorHandle) -> Result<usize, BlockError> {
    let rank = ops.shape(tensor)?.len();
    rank.checked_sub(1)
        .ok_or_else(|| refused(INPUT, "has no axis".to_owned()))
}

/// `tensor` with every number that is not finite replaced by zero, and per line of its
/// last axis 1 where the line held such a number and 0 elsewhere (that axis of length 1).
/// No gradient flows to a replaced number.
pub(super) fn finite_part(
    ops: &mut dyn Ops,
    tensor: TensorHandle,
) -> Result<(TensorHandle, TensorHandle), BlockError> {
    let axis = last_axis(ops, tensor)?;
    let plain = ops.detach(tensor)?;
    let size = ops.abs(plain)?;
    let infinity = ops.scalar(f32::INFINITY)?;
    // NaN is not smaller than infinity either.
    let finite = ops.compare(Comparison::Greater, infinity, size)?;
    let zero = ops.scalar(0.0)?;
    let one = ops.scalar(1.0)?;
    let kept = ops.where_(finite, tensor, zero)?;
    let flags = ops.where_(finite, zero, one)?;
    Ok((kept, ops.max_axis(flags, axis)?))
}

/// What [`mix`] gives: the mixed values, finite at every position, and per position 0 if
/// its result is sound and more than 0 if it saw a number that is not finite.
pub(super) struct Mixed {
    pub(super) values: TensorHandle,
    pub(super) broken: TensorHandle,
}

/// The causal mix of `values` by the scores of `queries` against `keys`.
///
/// `queries` are `[.., length, width]`, `keys` and `values` `[.., length, width]` with
/// leading axes that broadcast against those of `queries`. `sources_broken` marks, with a
/// number above 0 in a tensor `[.., length, 1]` that broadcasts like `keys`, the positions
/// whose input was not finite: every position from there on is marked as well.
///
/// The result has the shape of `queries`; its marks are `[.., length, 1]`.
pub(super) fn mix(
    ops: &mut dyn Ops,
    queries: TensorHandle,
    keys: TensorHandle,
    values: TensorHandle,
    sources_broken: TensorHandle,
) -> Result<Mixed, BlockError> {
    let shape = ops.shape(queries)?;
    let &[.., length, width] = shape.as_slice() else {
        return Err(refused(
            INPUT,
            format!("has shape {shape:?}, two axes are needed"),
        ));
    };
    let rank = shape.len();
    let (queries, query_broken) = finite_part(ops, queries)?;
    let (keys, key_broken) = finite_part(ops, keys)?;
    let (values, value_broken) = finite_part(ops, values)?;
    let sources = ops.maximum(key_broken, value_broken)?;
    let sources = ops.maximum(sources, sources_broken)?;

    let keys = ops.transpose(keys, rank - 2, rank - 1)?;
    let products = ops.matmul(queries, keys)?;
    let scores = ops.mul_scalar(products, 1.0 / (width as f32).sqrt())?;
    let later = later_positions(ops, length)?;
    let (zero, one) = (ops.scalar(0.0)?, ops.scalar(1.0)?);
    let below = ops.scalar(f32::NEG_INFINITY)?;
    let above = ops.scalar(f32::INFINITY)?;
    let visible = ops.where_(later, below, scores)?;
    // A score that overflowed upwards or is NaN has no share to give; one that overflowed
    // downwards has a share of zero and stays. A hidden score is minus infinity and stays.
    let plain = ops.detach(visible)?;
    let kept = ops.compare(Comparison::Greater, above, plain)?;
    let visible = ops.where_(kept, visible, zero)?;
    let flags = ops.where_(kept, zero, one)?;
    let score_broken = ops.max_axis(flags, rank - 1)?;
    // A line whose every visible score is minus infinity has no largest score.
    let plain = ops.detach(visible)?;
    let top = ops.max_axis(plain, rank - 1)?;
    let alive = ops.compare(Comparison::Greater, top, below)?;
    let visible = ops.where_(alive, visible, zero)?;
    let dead = ops.where_(alive, zero, one)?;

    let shares = ops.softmax(visible, rank - 1)?;
    // The share of a later position is zero already; holding it here keeps the gradient
    // that the product below sends towards it from reaching the softmax.
    let shares = ops.where_(later, zero, shares)?;
    let mixed = ops.matmul(shares, values)?;
    let (mixed, mixed_broken) = finite_part(ops, mixed)?;

    // A position sees every source at itself and before it: the lower triangle.
    let seen = ops.where_(later, zero, one)?;
    let seen = ops.matmul(seen, sources)?;
    let mut broken = ops.maximum(query_broken, score_broken)?;
    for more in [dead, mixed_broken, seen] {
        broken = ops.maximum(broken, more)?;
    }
    Ok(Mixed {
        values: mixed,
        broken,
    })
}

/// `result` `[.., width]` with NaN in every feature of a position whose mark in `broken`
/// `[.., 1]` is above 0. No gradient flows through such a position.
pub(super) fn mark_broken(
    ops: &mut dyn Ops,
    result: TensorHandle,
    broken: TensorHandle,
) -> Result<TensorHandle, BlockError> {
    let zero = ops.scalar(0.0)?;
    let broken = ops.compare(Comparison::Greater, broken, zero)?;
    let nothing = ops.scalar(f32::NAN)?;
    Ok(ops.where_(broken, nothing, result)?)
}

/// What a layer that works on every position on its own needs so that a position whose
/// gradient is zero adds an exact zero to its trainable tensors; see the top.
///
/// [`Guard::enter`] passes every tensor that enters a product of the layer, [`Guard::leave`]
/// the result. Where the products keep zeros both give their tensor back as it is;
/// elsewhere `enter` gives its [`finite_part`] and `leave` marks every position that held
/// a number that is not finite with NaN, as [`mark_broken`] does.
pub(super) struct Guard {
    active: bool,
    broken: Option<TensorHandle>,
}

impl Guard {
    /// A guard for the operations `ops`.
    pub(super) fn new(ops: &dyn Ops) -> Self {
        Self {
            active: !ops.products_keep_zeros(),
            broken: None,
        }
    }

    /// `tensor` as it enters a product.
    pub(super) fn enter(
        &mut self,
        ops: &mut dyn Ops,
        tensor: TensorHandle,
    ) -> Result<TensorHandle, BlockError> {
        if !self.active {
            return Ok(tensor);
        }
        let (kept, broken) = finite_part(ops, tensor)?;
        self.broken = Some(match self.broken.take() {
            Some(before) => ops.maximum(before, broken)?,
            None => broken,
        });
        Ok(kept)
    }

    /// `result` as it leaves the layer.
    pub(super) fn leave(
        self,
        ops: &mut dyn Ops,
        result: TensorHandle,
    ) -> Result<TensorHandle, BlockError> {
        match self.broken {
            Some(broken) => mark_broken(ops, result, broken),
            None => Ok(result),
        }
    }
}
