//! Operations that move elements without computing with them, and the matrix product.

use super::{elementwise::expanded, product};
use crate::tensor::{Budget, IntTensor, RANK, Stored, Value, kept_axis, padded};
use burn::tensor::{Int, Tensor};
use easylabs_api::{OpsError, element_count, shape::broadcast_fixed};
use easylabs_ir::DType;
use std::sync::Arc;

/// Applies the same expression to the tensor of whichever element type the value has.
macro_rules! map_value {
    ($value:expr, $tensor:ident => $body:expr) => {
        match $value {
            Value::Float($tensor) => Value::Float($body),
            Value::Int($tensor) => Value::Int($body),
            Value::Bool($tensor) => Value::Bool($body),
        }
    };
}

/// The same elements under another shape.
pub(super) fn reshape(input: &Stored, shape: &[usize]) -> Result<Stored, OpsError> {
    const OPERATION: &str = "reshape";
    let kept = padded(OPERATION, shape)?;
    let (found, wanted) = (element_count(&input.shape), element_count(shape));
    if found != wanted {
        return Err(OpsError::Shape {
            operation: OPERATION,
            reason: format!(
                "a tensor of shape {:?} holds {} values, the shape {shape:?} holds {}",
                input.shape,
                found.unwrap_or_default(),
                wanted.unwrap_or_default()
            ),
        });
    }
    Ok(Stored {
        shape: shape.to_vec(),
        value: map_value!(input.value.clone(), tensor => tensor.reshape(kept)),
        known: input.known.clone(),
        watched: false,
    })
}

/// Swaps two axes.
pub(super) fn transpose(input: &Stored, first: usize, second: usize) -> Result<Stored, OpsError> {
    const OPERATION: &str = "transpose";
    let rank = input.rank();
    let (one, other) = (
        kept_axis(OPERATION, first, rank)?,
        kept_axis(OPERATION, second, rank)?,
    );
    let mut shape = input.shape.clone();
    shape.swap(first, second);
    Ok(Stored {
        shape,
        value: map_value!(input.value.clone(), tensor => tensor.swap_dims(one, other)),
        known: None,
        watched: false,
    })
}

/// The part of the tensor from `start` on along `axis`, `length` positions long.
pub(super) fn slice(
    input: &Stored,
    axis: usize,
    start: usize,
    length: usize,
) -> Result<Stored, OpsError> {
    const OPERATION: &str = "slice";
    let kept = kept_axis(OPERATION, axis, input.rank())?;
    let available = input.shape[axis];
    if start.checked_add(length).is_none_or(|end| end > available) {
        return Err(OpsError::Shape {
            operation: OPERATION,
            reason: format!(
                "{length} positions from position {start} on do not fit an axis of length \
                 {available}"
            ),
        });
    }
    let mut shape = input.shape.clone();
    shape[axis] = length;
    padded(OPERATION, &shape)?;
    Ok(Stored {
        shape,
        value: map_value!(input.value.clone(), tensor => tensor.narrow(kept, start, length)),
        known: None,
        watched: false,
    })
}

/// The elements of an index tensor, checked against an axis of `length` positions.
///
/// Burn does not check indices on every device, so the engine does: against the values it
/// knows, or else against values it asks the device for.
fn checked_indices(
    operation: &'static str,
    indices: &Stored,
    length: usize,
) -> Result<IntTensor, OpsError> {
    let tensor = indices.as_int(operation)?;
    let values = match &indices.known {
        Some(values) => Arc::clone(values),
        None => Arc::new(
            tensor
                .try_to_vec_as::<i64>()
                .map_err(|error| OpsError::Backend {
                    operation,
                    reason: format!("{error:?}"),
                })?,
        ),
    };
    let outside = |index: &&i64| !usize::try_from(**index).is_ok_and(|place| place < length);
    match values.iter().find(outside) {
        Some(index) => Err(OpsError::Index {
            operation,
            index: *index,
            length,
        }),
        None => Ok(tensor.clone()),
    }
}

/// Picks whole positions along `axis`, one per entry of `indices`.
pub(super) fn select(
    input: &Stored,
    axis: usize,
    indices: &Stored,
    budget: Budget,
) -> Result<Stored, OpsError> {
    const OPERATION: &str = "select";
    let kept = kept_axis(OPERATION, axis, input.rank())?;
    indices.as_int(OPERATION)?;
    let &[count] = indices.shape.as_slice() else {
        return Err(OpsError::Shape {
            operation: OPERATION,
            reason: format!(
                "the indices have shape {:?}, a tensor with one axis is needed",
                indices.shape
            ),
        });
    };
    let mut shape = input.shape.clone();
    shape[axis] = count;
    budget.check(OPERATION, &shape, input.dtype())?;
    let places: Tensor<1, Int> =
        checked_indices(OPERATION, indices, input.shape[axis])?.reshape([count]);
    let value = match input.value.clone() {
        Value::Float(tensor) => Value::Float(tensor.select(kept, places)),
        Value::Int(tensor) => Value::Int(tensor.select(kept, places)),
        Value::Bool(tensor) => Value::Bool(tensor.select(kept, places)),
    };
    Ok(Stored {
        shape,
        value,
        known: None,
        watched: false,
    })
}

/// Picks single elements along `axis`; the result has the shape of `indices`.
pub(super) fn gather(input: &Stored, axis: usize, indices: &Stored) -> Result<Stored, OpsError> {
    const OPERATION: &str = "gather";
    let kept = kept_axis(OPERATION, axis, input.rank())?;
    indices.as_int(OPERATION)?;
    let same_elsewhere = indices.rank() == input.rank()
        && (0..input.rank())
            .all(|other| other == axis || indices.shape[other] == input.shape[other]);
    if !same_elsewhere {
        return Err(OpsError::Shape {
            operation: OPERATION,
            reason: format!(
                "the indices have shape {:?}; they need the shape of the tensor, {:?}, on \
                 every axis but axis {axis}",
                indices.shape, input.shape
            ),
        });
    }
    let places = checked_indices(OPERATION, indices, input.shape[axis])?;
    let value = match input.value.clone() {
        Value::Float(tensor) => Value::Float(tensor.gather(kept, places)),
        Value::Int(tensor) => Value::Int(tensor.gather(kept, places)),
        Value::Bool(tensor) => Value::Bool(tensor.gather(kept, places)),
    };
    Ok(Stored {
        shape: indices.shape.clone(),
        value,
        known: None,
        watched: false,
    })
}

/// The matrix product over the last two axes, with broadcasting of the leading axes.
pub(super) fn matmul(left: &Stored, right: &Stored, budget: Budget) -> Result<Stored, OpsError> {
    const OPERATION: &str = "matmul";
    let (one, other) = (left.as_float(OPERATION)?, right.as_float(OPERATION)?);
    let refused = |reason: String| OpsError::Shape {
        operation: OPERATION,
        reason,
    };
    let (&[rows, shared], left_batch) = split_matrix(&left.shape).ok_or_else(|| {
        refused(format!(
            "the left side has shape {:?}, at least two axes are needed",
            left.shape
        ))
    })?;
    let (&[shared_right, columns], right_batch) = split_matrix(&right.shape).ok_or_else(|| {
        refused(format!(
            "the right side has shape {:?}, at least two axes are needed",
            right.shape
        ))
    })?;
    let batch = broadcast_fixed(left_batch, right_batch).filter(|_| shared == shared_right);
    let Some(batch) = batch else {
        return Err(refused(format!(
            "the shapes {:?} and {:?} cannot be multiplied",
            left.shape, right.shape
        )));
    };
    let with_matrix = |matrix: [usize; 2]| -> Result<[usize; RANK], OpsError> {
        let shape: Vec<usize> = batch.iter().copied().chain(matrix).collect();
        budget.check(OPERATION, &shape, DType::F32)
    };
    // The result is checked first: it is the one that grows with both sides.
    with_matrix([rows, columns])?;
    let one = expanded(one.clone(), with_matrix([rows, shared])?);
    let other = expanded(other.clone(), with_matrix([shared, columns])?);
    let mut shape = batch.clone();
    shape.extend([rows, columns]);
    Ok(Stored::float(shape, product::matmul(one, other)))
}

/// The scores of a router: `input` `[rows, width]` times `weight` `[width, experts]`; see
/// [`easylabs_api::Ops::router_scores`].
pub(super) fn router_scores(
    input: &Stored,
    weight: &Stored,
    budget: Budget,
) -> Result<Stored, OpsError> {
    const OPERATION: &str = "router_scores";
    let (x, w) = (input.as_float(OPERATION)?, weight.as_float(OPERATION)?);
    let (&[rows, width], &[shared, experts]) = (input.shape.as_slice(), weight.shape.as_slice())
    else {
        return Err(OpsError::Shape {
            operation: OPERATION,
            reason: format!(
                "the input has shape {:?} and the weight {:?}, two matrices are needed",
                input.shape, weight.shape
            ),
        });
    };
    if width != shared {
        return Err(OpsError::Shape {
            operation: OPERATION,
            reason: format!("the input has rows of {width} numbers, the weight has {shared} rows"),
        });
    }
    let shape = vec![rows, experts];
    budget.check(OPERATION, &shape, DType::F32)?;
    Ok(Stored::float(
        shape,
        product::router_scores(x.clone(), w.clone()),
    ))
}

/// The last two axes of a shape and the axes before them.
fn split_matrix(shape: &[usize]) -> Option<(&[usize; 2], &[usize])> {
    let (batch, matrix) = shape.split_at_checked(shape.len().checked_sub(2)?)?;
    Some((matrix.try_into().ok()?, batch))
}
