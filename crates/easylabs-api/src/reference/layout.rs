//! Operations that move elements without computing with them.

use super::storage::{Lines, Stored, allocate, count, position, ravel, require, unravel};
use crate::OpsError;
use easylabs_ir::DType;

/// The same elements under another shape.
pub(super) fn reshape(input: &Stored, shape: &[usize]) -> Result<Stored, OpsError> {
    let wanted = count("reshape", shape)?;
    if wanted != input.values.len() {
        return Err(OpsError::Shape {
            operation: "reshape",
            reason: format!(
                "a tensor of shape {:?} holds {} values, the shape {shape:?} holds {wanted}",
                input.shape,
                input.values.len()
            ),
        });
    }
    Ok(Stored {
        dtype: input.dtype,
        shape: shape.to_vec(),
        values: input.values.clone(),
    })
}

/// Swaps two axes.
pub(super) fn transpose(input: &Stored, first: usize, second: usize) -> Result<Stored, OpsError> {
    let rank = input.shape.len();
    if let Some(axis) = [first, second].into_iter().find(|axis| *axis >= rank) {
        return Err(OpsError::Axis {
            operation: "transpose",
            axis,
            rank,
        });
    }
    let mut shape = input.shape.clone();
    shape.swap(first, second);
    let values = (0..input.values.len())
        .map(|flat| {
            let mut positions = unravel(flat, &shape);
            positions.swap(first, second);
            input.values[ravel(&positions, &input.shape)]
        })
        .collect();
    Ok(Stored {
        dtype: input.dtype,
        shape,
        values,
    })
}

/// Builds a tensor like `input` whose `axis` has `length` positions; `pick` names, for
/// each new element, the position along `axis` of `input` it is taken from.
fn rebuild(
    operation: &'static str,
    input: &Stored,
    axis: usize,
    length: usize,
    pick: impl Fn(usize, usize, usize) -> Result<usize, OpsError>,
) -> Result<Stored, OpsError> {
    let source = Lines::along(operation, &input.shape, axis)?;
    let target = source.with_length(length);
    let mut values = allocate(operation, target.count(operation)?)?;
    // Without an element to copy, the loops would only count through empty lines, up to
    // the length of the longest axis.
    if target.count(operation)? == 0 {
        let mut shape = input.shape.clone();
        shape[axis] = length;
        return Ok(Stored {
            dtype: input.dtype,
            shape,
            values,
        });
    }
    for outer in 0..target.outer {
        for place in 0..target.length {
            for inner in 0..target.inner {
                let from = pick(outer, place, inner)?;
                values.push(input.values[source.at(outer, from, inner)]);
            }
        }
    }
    let mut shape = input.shape.clone();
    shape[axis] = length;
    Ok(Stored {
        dtype: input.dtype,
        shape,
        values,
    })
}

/// The part of the tensor from `start` on along `axis`, `length` positions long.
pub(super) fn slice(
    input: &Stored,
    axis: usize,
    start: usize,
    length: usize,
) -> Result<Stored, OpsError> {
    let available = Lines::along("slice", &input.shape, axis)?.length;
    if start.checked_add(length).is_none_or(|end| end > available) {
        return Err(OpsError::Shape {
            operation: "slice",
            reason: format!(
                "{length} positions from position {start} on do not fit an axis of length \
                 {available}"
            ),
        });
    }
    rebuild(
        "slice",
        input,
        axis,
        length,
        |_, place, _| Ok(start + place),
    )
}

/// Picks whole positions along `axis`, one per entry of `indices`.
pub(super) fn select(input: &Stored, axis: usize, indices: &Stored) -> Result<Stored, OpsError> {
    require("select", indices, DType::I64)?;
    if indices.shape.len() != 1 {
        return Err(OpsError::Shape {
            operation: "select",
            reason: format!(
                "the indices have shape {:?}, a tensor with one axis is needed",
                indices.shape
            ),
        });
    }
    let available = Lines::along("select", &input.shape, axis)?.length;
    // Every index is checked here, also where the other axes leave nothing to copy and
    // the copying below would never look at it.
    let positions = indices
        .values
        .iter()
        .map(|index| position("select", *index, available))
        .collect::<Result<Vec<_>, _>>()?;
    rebuild("select", input, axis, positions.len(), |_, place, _| {
        Ok(positions[place])
    })
}

/// Picks single elements along `axis`; the result has the shape of `indices`.
pub(super) fn gather(input: &Stored, axis: usize, indices: &Stored) -> Result<Stored, OpsError> {
    require("gather", indices, DType::I64)?;
    let source = Lines::along("gather", &input.shape, axis)?;
    let same_elsewhere = indices.shape.len() == input.shape.len()
        && (0..input.shape.len())
            .all(|other| other == axis || indices.shape[other] == input.shape[other]);
    if !same_elsewhere {
        return Err(OpsError::Shape {
            operation: "gather",
            reason: format!(
                "the indices have shape {:?}; they need the shape of the tensor, {:?}, on \
                 every axis but axis {axis}",
                indices.shape, input.shape
            ),
        });
    }
    let places = source.with_length(indices.shape[axis]);
    rebuild(
        "gather",
        input,
        axis,
        places.length,
        |outer, place, inner| {
            position(
                "gather",
                indices.values[places.at(outer, place, inner)],
                source.length,
            )
        },
    )
}
