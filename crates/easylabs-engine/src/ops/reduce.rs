//! Operations that look at all elements along an axis together.
//!
//! The library has two of them twice: without the recording of derivatives it computes the
//! softmax and the largest number of a whole tensor each in one pass of its own, with the
//! recording it composes them of other operations. The softmax differs in its last digits
//! between the two, the largest number in the sign of a zero at most. Where an operation
//! goes without the recording only because nothing is watched yet (`as_recorded`), it is
//! composed here of the same operations, so that a block gives the same bits either way.

use crate::tensor::{FloatTensor, RANK, Stored, kept_axis};
use burn::tensor::activation;
use easylabs_api::{OpsError, Reduction};

/// Folds the whole tensor, or the lines along one axis.
pub(super) fn reduce(
    reduction: Reduction,
    input: &Stored,
    axis: Option<usize>,
    as_recorded: bool,
) -> Result<Stored, OpsError> {
    let name = reduction.name();
    let tensor = input.as_float(name)?.clone();
    let Some(axis) = axis else {
        let folded = match reduction {
            Reduction::Sum => tensor.sum().reshape([1; RANK]),
            Reduction::Mean => mean(tensor, None),
            Reduction::Max if as_recorded => {
                let count: usize = tensor.dims().iter().product();
                tensor.reshape([count]).max_dim(0_usize).reshape([1; RANK])
            }
            Reduction::Max => tensor.max().reshape([1; RANK]),
        };
        return Ok(Stored::float(Vec::new(), folded));
    };
    let kept = kept_axis(name, axis, input.rank())?;
    let folded = match reduction {
        Reduction::Sum => tensor.sum_dim(kept),
        Reduction::Mean => mean(tensor, Some(kept)),
        Reduction::Max => tensor.max_dim(kept),
    };
    let mut shape = input.shape.clone();
    shape[axis] = 1;
    Ok(Stored::float(shape, folded))
}

/// Values are multiplied by this before a mean of them is taken a second time: 2^-64.
const SCALED_DOWN: f32 = 1.0 / 18_446_744_073_709_551_616.0;

/// The mean of the whole tensor, or of the lines along the kept axis `kept`.
///
/// The sum of values whose mean is finite can pass the largest `f32`. Where it does, the
/// mean is taken again of the values times 2^-64 and multiplied back. Multiplying by a
/// power of two changes no digit, so every other mean is exactly the one of Burn.
///
/// The mean is as exact as a sum in `f32`: of `n` values it is off by up to about `n`
/// units in the last place of the largest value, not of the mean. Values that cancel can
/// lose every digit of their mean: that of `[2^24, 1, -2^24]` is 1/3, this gives 0.
fn mean(tensor: FloatTensor, kept: Option<usize>) -> FloatTensor {
    let fold = |tensor: FloatTensor| match kept {
        Some(axis) => tensor.mean_dim(axis),
        None => tensor.mean().reshape([1; RANK]),
    };
    let plain = fold(tensor.clone());
    let rescued = fold(tensor.mul_scalar(SCALED_DOWN)).div_scalar(SCALED_DOWN);
    let finite = plain.clone().is_finite();
    rescued.mask_where(finite, plain)
}

/// The position of the largest element of every line along `axis`.
pub(super) fn argmax(input: &Stored, axis: usize) -> Result<Stored, OpsError> {
    const OPERATION: &str = "argmax";
    let tensor = input.as_float(OPERATION)?.clone();
    let kept = kept_axis(OPERATION, axis, input.rank())?;
    let mut shape = input.shape.clone();
    shape[axis] = 1;
    Ok(Stored::int(shape, tensor.argmax(kept)))
}

/// The softmax of every line along `axis`.
pub(super) fn softmax(input: &Stored, axis: usize, as_recorded: bool) -> Result<Stored, OpsError> {
    const OPERATION: &str = "softmax";
    let tensor = input.as_float(OPERATION)?.clone();
    let kept = kept_axis(OPERATION, axis, input.rank())?;
    let result = if as_recorded {
        let largest = tensor.clone().max_dim(kept);
        let powers = tensor.sub(largest).exp();
        let sum = powers.clone().sum_dim(kept);
        powers.div(sum)
    } else {
        activation::softmax(tensor, kept)
    };
    Ok(Stored::float(input.shape.clone(), result))
}

/// The logarithm of the softmax of every line along `axis`.
pub(super) fn log_softmax(input: &Stored, axis: usize) -> Result<Stored, OpsError> {
    const OPERATION: &str = "log_softmax";
    let tensor = input.as_float(OPERATION)?.clone();
    let kept = kept_axis(OPERATION, axis, input.rank())?;
    let result = activation::log_softmax(tensor, kept);
    Ok(Stored::float(input.shape.clone(), result))
}
