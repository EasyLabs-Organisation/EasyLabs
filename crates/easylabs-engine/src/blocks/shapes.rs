//! Shape checks and small computations the standard blocks share.

use easylabs_api::{BlockError, Ops, PortTypes, TensorHandle, port_type};
use easylabs_ir::{DType, Dim, TensorType};

/// The name of the single input of most layers.
pub(crate) const INPUT: &str = "x";
/// The name of the single output of every standard layer.
pub(crate) const OUTPUT: &str = "out";

/// The error for an input a block cannot work with.
pub(crate) fn refused(input: &str, reason: impl Into<String>) -> BlockError {
    BlockError::Input {
        input: input.to_owned(),
        reason: reason.into(),
    }
}

/// The type of the input `name`, which has to hold floating point numbers and have at
/// least `least_rank` axes.
pub(crate) fn float_input<'a>(
    types: &'a PortTypes,
    name: &str,
    least_rank: usize,
) -> Result<&'a TensorType, BlockError> {
    let found = port_type(types, name)?;
    if found.dtype != DType::F32 {
        let reason = format!("holds {} values, {} is needed", found.dtype, DType::F32);
        return Err(refused(name, reason));
    }
    if found.rank() < least_rank {
        let reason = format!(
            "has the type {found}, at least {least_rank} {} needed",
            if least_rank == 1 {
                "axis is"
            } else {
                "axes are"
            }
        );
        return Err(refused(name, reason));
    }
    Ok(found)
}

/// The length of the last axis of the input `name`, which a layer needs as a number to
/// size its trainable tensors.
pub(crate) fn width(name: &str, found: &TensorType) -> Result<usize, BlockError> {
    match found.shape.last() {
        Some(Dim::Fixed(width)) if *width > 0 => Ok(*width),
        _ => Err(refused(
            name,
            format!("has the type {found}, its last axis needs a fixed length of at least 1"),
        )),
    }
}

/// The same type with another length of the last axis.
pub(crate) fn with_width(found: &TensorType, width: usize) -> TensorType {
    let mut shape = found.shape.clone();
    if let Some(last) = shape.last_mut() {
        *last = Dim::Fixed(width);
    }
    TensorType {
        dtype: found.dtype,
        shape,
    }
}

/// The one output of a standard layer.
pub(crate) fn single_output(output: TensorType) -> PortTypes {
    PortTypes::from([(OUTPUT.to_owned(), output)])
}

/// `x` times a matrix, plus a bias: `[.., n]` and `[n, m]` give `[.., m]`.
///
/// All leading axes of `x` are folded into one for the product, so the matrix is used as
/// it is and never repeated.
pub(crate) fn affine(
    ops: &mut dyn Ops,
    input: TensorHandle,
    weight: TensorHandle,
    bias: Option<TensorHandle>,
) -> Result<TensorHandle, BlockError> {
    let shape = ops.shape(input)?;
    let weight_shape = ops.shape(weight)?;
    let (Some((&from, leading)), &[_, to]) = (shape.split_last(), weight_shape.as_slice()) else {
        return Err(BlockError::Invalid {
            reason: format!(
                "a tensor of shape {shape:?} cannot be multiplied by a matrix of shape \
                 {weight_shape:?}"
            ),
        });
    };
    let rows: usize = leading.iter().product();
    let folded = ops.reshape(input, &[rows, from])?;
    let mut product = ops.matmul(folded, weight)?;
    if let Some(bias) = bias {
        product = ops.add(product, bias)?;
    }
    let mut result_shape = leading.to_vec();
    result_shape.push(to);
    Ok(ops.reshape(product, &result_shape)?)
}

/// The size of the starting values of a tensor that combines `inputs` numbers into one:
/// `1 / sqrt(inputs)`, so that the combination starts with about the size of one input.
pub(crate) fn starting_scale(inputs: usize) -> f32 {
    1.0 / (inputs as f32).sqrt()
}
