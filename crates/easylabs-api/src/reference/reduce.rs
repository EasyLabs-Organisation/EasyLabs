//! Operations that look at all elements along an axis together.

use super::exact::ExactSum;
use super::storage::{LARGEST_WHOLE_NUMBER, Lines, Stored, allocate, require};
use crate::{OpsError, Reduction};
use easylabs_ir::DType;
use std::ops::Not;

/// Folds a list of numbers that is not empty.
///
/// Sum and mean add up exactly and round once at the end: no addend is lost to the
/// rounding of a large partial sum, in whatever order the addends come, and the mean of
/// large numbers does not overflow on the way.
fn fold(reduction: Reduction, values: impl Iterator<Item = f32>, count: usize) -> f32 {
    match reduction {
        Reduction::Sum => ExactSum::of(values.map(f64::from)).to_f32(),
        Reduction::Mean => ExactSum::of(values.map(f64::from)).quotient_to_f32(count),
        Reduction::Max => values.fold(f32::NEG_INFINITY, |largest, value| {
            if value > largest || value.is_nan() {
                value
            } else {
                largest
            }
        }),
    }
}

/// Mean and maximum of nothing have no value; the sum of nothing is 0.
fn check_not_empty(reduction: Reduction, count: usize) -> Result<(), OpsError> {
    if count == 0 && reduction != Reduction::Sum {
        return Err(OpsError::Shape {
            operation: reduction.name(),
            reason: "there is no element to reduce".to_owned(),
        });
    }
    Ok(())
}

/// Folds the whole tensor, or the lines along one axis.
pub(super) fn reduce(
    reduction: Reduction,
    input: &Stored,
    axis: Option<usize>,
) -> Result<Stored, OpsError> {
    require(reduction.name(), input, DType::F32)?;
    let Some(axis) = axis else {
        check_not_empty(reduction, input.values.len())?;
        let value = fold(reduction, input.values.iter().copied(), input.values.len());
        return Ok(Stored::float(Vec::new(), vec![value]));
    };
    let lines = Lines::along(reduction.name(), &input.shape, axis)?;
    check_not_empty(reduction, lines.length)?;
    let mut shape = input.shape.clone();
    shape[axis] = 1;
    if lines.outer == 0 || lines.inner == 0 {
        // No line to fold: the loops below would only count through the other axes.
        return Ok(Stored::float(shape, Vec::new()));
    }
    let mut values = allocate(reduction.name(), lines.lines(reduction.name())?)?;
    for outer in 0..lines.outer {
        for inner in 0..lines.inner {
            let line = (0..lines.length).map(|place| input.values[lines.at(outer, place, inner)]);
            values.push(fold(reduction, line, lines.length));
        }
    }
    Ok(Stored::float(shape, values))
}

/// The position of the largest element of every line along `axis`.
pub(super) fn argmax(input: &Stored, axis: usize) -> Result<Stored, OpsError> {
    require("argmax", input, DType::F32)?;
    let lines = Lines::along("argmax", &input.shape, axis)?;
    if lines.length == 0 {
        return Err(OpsError::Shape {
            operation: "argmax",
            reason: "there is no element to choose from".to_owned(),
        });
    }
    // A position is a whole number, and the reference keeps whole numbers up to 2^24 - 1
    // only; a larger one would be rounded.
    if i64::try_from(lines.length - 1)
        .is_ok_and(|last| last <= LARGEST_WHOLE_NUMBER)
        .not()
    {
        return Err(OpsError::Unsupported {
            operation: "argmax",
            reason: format!(
                "the axis has {} positions; the reference implementation keeps whole numbers \
                 up to {LARGEST_WHOLE_NUMBER} only",
                lines.length
            ),
        });
    }
    let mut shape = input.shape.clone();
    shape[axis] = 1;
    if lines.outer == 0 || lines.inner == 0 {
        // No line to choose in: the loops below would only count through the other axes.
        return Ok(Stored {
            dtype: DType::I64,
            shape,
            values: Vec::new(),
        });
    }
    let mut values = allocate("argmax", lines.lines("argmax")?)?;
    for outer in 0..lines.outer {
        for inner in 0..lines.inner {
            let mut best = 0;
            for place in 1..lines.length {
                if input.values[lines.at(outer, place, inner)]
                    > input.values[lines.at(outer, best, inner)]
                {
                    best = place;
                }
            }
            values.push(best as f32);
        }
    }
    Ok(Stored {
        dtype: DType::I64,
        shape,
        values,
    })
}

/// The softmax of every line along `axis`, or its logarithm.
///
/// The largest score of a line is subtracted first, so that no exponential leaves the
/// range of `f32`. The exponentials are added up in `f64`, so that many small shares next
/// to a large one still count. A line whose scores are all minus infinity has no shares;
/// it gives NaN.
pub(super) fn softmax(input: &Stored, axis: usize, logarithm: bool) -> Result<Stored, OpsError> {
    let operation = if logarithm { "log_softmax" } else { "softmax" };
    require(operation, input, DType::F32)?;
    let lines = Lines::along(operation, &input.shape, axis)?;
    if input.values.is_empty() {
        // Nothing to compute; the loops below would only count through empty lines.
        return Ok(input.clone());
    }
    let mut values = input.values.clone();
    for outer in 0..lines.outer {
        for inner in 0..lines.inner {
            let places = (0..lines.length).map(|place| lines.at(outer, place, inner));
            let largest = fold(
                Reduction::Max,
                places.clone().map(|place| input.values[place]),
                lines.length,
            );
            let largest = f64::from(largest);
            let total: f64 = places
                .clone()
                .map(|place| (f64::from(input.values[place]) - largest).exp())
                .sum();
            for place in places {
                let shifted = f64::from(input.values[place]) - largest;
                values[place] = if logarithm {
                    (shifted - total.ln()) as f32
                } else {
                    (shifted.exp() / total) as f32
                };
            }
        }
    }
    Ok(Stored::float(input.shape.clone(), values))
}
