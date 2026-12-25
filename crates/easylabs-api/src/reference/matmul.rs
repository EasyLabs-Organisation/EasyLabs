//! The matrix product.

use super::exact::ExactSum;
use super::storage::{Stored, allocate, count, require, source_index, times};
use crate::{OpsError, shape::broadcast_fixed};
use easylabs_ir::DType;

/// The matrix product over the last two axes, with broadcasting of the leading axes.
///
/// Every product of two `f32` is exact in `f64`; their sum is formed exactly and rounded
/// once, so that no product is lost to the rounding of a large partial sum, in whatever
/// order the products come.
pub(super) fn matmul(left: &Stored, right: &Stored) -> Result<Stored, OpsError> {
    const OPERATION: &str = "matmul";
    require(OPERATION, left, DType::F32)?;
    require(OPERATION, right, DType::F32)?;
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

    let batches = count(OPERATION, &batch)?;
    let size = times(OPERATION, times(OPERATION, batches, rows)?, columns)?;
    let mut shape = batch;
    shape.extend([rows, columns]);
    if size == 0 {
        // Nothing to compute; the positions of the inputs, which may lie beyond the
        // numbers of this machine when an input is empty too, are never needed.
        return Ok(Stored::float(shape, Vec::new()));
    }
    let batch = &shape[..shape.len() - 2];
    let mut values = allocate(OPERATION, size)?;
    for index in 0..batches {
        let left_start = source_index(index, batch, left_batch) * rows * shared;
        let right_start = source_index(index, batch, right_batch) * shared * columns;
        for row in 0..rows {
            for column in 0..columns {
                let products = (0..shared).map(|inner| {
                    f64::from(left.values[left_start + row * shared + inner])
                        * f64::from(right.values[right_start + inner * columns + column])
                });
                values.push(ExactSum::of(products).to_f32());
            }
        }
    }
    Ok(Stored::float(shape, values))
}

/// The last two axes of a shape and the axes before them.
fn split_matrix(shape: &[usize]) -> Option<(&[usize; 2], &[usize])> {
    let (batch, matrix) = shape.split_at_checked(shape.len().checked_sub(2)?)?;
    Some((matrix.try_into().ok()?, batch))
}
