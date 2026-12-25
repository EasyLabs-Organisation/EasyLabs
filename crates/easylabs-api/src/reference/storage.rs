//! How the reference implementation keeps a tensor, and the index arithmetic its
//! operations share.

use crate::{OpsError, element_count};
use easylabs_ir::DType;

/// A tensor in main memory. Whole numbers and truth values are kept as `f32` too: every
/// whole number up to [`LARGEST_WHOLE_NUMBER`] has an exact `f32`, true is 1 and false is 0.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Stored {
    pub dtype: DType,
    pub shape: Vec<usize>,
    pub values: Vec<f32>,
}

/// The largest whole number the reference implementation keeps exactly: 2^24 - 1. Every
/// whole number up to it in size has an `f32` of its own; 2^24 shares its `f32` with
/// 2^24 + 1, so a read could not tell them apart. The same bound holds in every operation
/// and for [`Ops::read_i64`](crate::Ops::read_i64).
pub(super) const LARGEST_WHOLE_NUMBER: i64 = (1 << 24) - 1;

impl Stored {
    /// A tensor of floating point numbers.
    pub fn float(shape: Vec<usize>, values: Vec<f32>) -> Self {
        Self {
            dtype: DType::F32,
            shape,
            values,
        }
    }
}

/// The number of elements of a tensor with this shape.
pub(super) fn count(operation: &'static str, shape: &[usize]) -> Result<usize, OpsError> {
    element_count(shape).ok_or_else(|| OpsError::Shape {
        operation,
        reason: format!("the shape {shape:?} holds more values than this machine can count"),
    })
}

/// An empty list with room for `count` values, or an error if this machine cannot hold
/// them. Every result whose size comes from the shapes of the operands is made with it, so
/// that a size too large for memory is an error and does not end the process.
pub(super) fn allocate(operation: &'static str, count: usize) -> Result<Vec<f32>, OpsError> {
    let mut values = Vec::new();
    values
        .try_reserve_exact(count)
        .map_err(|error| OpsError::Shape {
            operation,
            reason: format!("a result of {count} values does not fit in memory: {error}"),
        })?;
    Ok(values)
}

/// The product of two sizes, or an error if this machine cannot count it.
pub(super) fn times(operation: &'static str, one: usize, other: usize) -> Result<usize, OpsError> {
    one.checked_mul(other).ok_or_else(|| OpsError::Shape {
        operation,
        reason: format!("{one} times {other} values are more than this machine can count"),
    })
}

/// Requires the elements of `tensor` to be of type `expected`.
pub(super) fn require(
    operation: &'static str,
    tensor: &Stored,
    expected: DType,
) -> Result<(), OpsError> {
    if tensor.dtype == expected {
        Ok(())
    } else {
        Err(OpsError::DType {
            operation,
            expected,
            found: tensor.dtype,
        })
    }
}

/// A tensor seen as lines along one axis: `outer` blocks, each with `length` positions,
/// each position `inner` elements wide.
///
/// [`Lines::along`] checks that `outer` and `inner` can be counted, also when `length` is
/// 0; [`Lines::count`] and [`Lines::lines`] check their products.
#[derive(Debug, Clone, Copy)]
pub(super) struct Lines {
    pub outer: usize,
    pub length: usize,
    pub inner: usize,
}

impl Lines {
    /// The lines of a tensor with this shape along `axis`.
    pub fn along(operation: &'static str, shape: &[usize], axis: usize) -> Result<Self, OpsError> {
        if axis >= shape.len() {
            return Err(OpsError::Axis {
                operation,
                axis,
                rank: shape.len(),
            });
        }
        let (before, rest) = shape.split_at(axis);
        let (length, after) = match rest.split_first() {
            Some((length, after)) => (*length, after),
            None => (0, &[][..]),
        };
        Ok(Self {
            outer: count(operation, before)?,
            length,
            inner: count(operation, after)?,
        })
    }

    /// The same lines with another number of positions.
    pub fn with_length(self, length: usize) -> Self {
        Self { length, ..self }
    }

    /// The number of elements, or an error if this machine cannot count them.
    pub fn count(self, operation: &'static str) -> Result<usize, OpsError> {
        times(
            operation,
            times(operation, self.outer, self.length)?,
            self.inner,
        )
    }

    /// The number of lines, `outer` times `inner`: the number of elements once every line
    /// is folded to one.
    pub fn lines(self, operation: &'static str) -> Result<usize, OpsError> {
        times(operation, self.outer, self.inner)
    }

    /// The place of an element in the list of values.
    pub fn at(self, outer: usize, position: usize, inner: usize) -> usize {
        (outer * self.length + position) * self.inner + inner
    }
}

/// The place in a tensor of shape `source` of the element that broadcasting puts at place
/// `flat` of a tensor of shape `shape`. `source` has to broadcast to `shape`.
pub(super) fn source_index(flat: usize, shape: &[usize], source: &[usize]) -> usize {
    let offset = shape.len() - source.len();
    let mut remaining = flat;
    let mut index = 0;
    let mut stride = 1;
    for axis in (0..shape.len()).rev() {
        let position = remaining % shape[axis];
        remaining /= shape[axis];
        if axis >= offset {
            let length = source[axis - offset];
            if length != 1 {
                index += position * stride;
            }
            stride *= length;
        }
    }
    index
}

/// The position along every axis of the element at place `flat`.
pub(super) fn unravel(flat: usize, shape: &[usize]) -> Vec<usize> {
    let mut remaining = flat;
    let mut positions = vec![0; shape.len()];
    for axis in (0..shape.len()).rev() {
        positions[axis] = remaining % shape[axis];
        remaining /= shape[axis];
    }
    positions
}

/// The place of the element at these positions.
pub(super) fn ravel(positions: &[usize], shape: &[usize]) -> usize {
    positions
        .iter()
        .zip(shape)
        .fold(0, |flat, (position, length)| flat * length + position)
}

/// An element of an index tensor as a position on an axis of `length` positions.
pub(super) fn position(
    operation: &'static str,
    value: f32,
    length: usize,
) -> Result<usize, OpsError> {
    let index = value as i64;
    match usize::try_from(index) {
        Ok(position) if position < length => Ok(position),
        _ => Err(OpsError::Index {
            operation,
            index,
            length,
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn broadcasting_repeats_axes_of_length_one() {
        // A column [2, 1] seen as [2, 3]: each row repeats its single value.
        let places: Vec<usize> = (0..6)
            .map(|flat| source_index(flat, &[2, 3], &[2, 1]))
            .collect();
        assert_eq!(places, [0, 0, 0, 1, 1, 1]);
        // A row [3] seen as [2, 3]: the row repeats.
        let places: Vec<usize> = (0..6)
            .map(|flat| source_index(flat, &[2, 3], &[3]))
            .collect();
        assert_eq!(places, [0, 1, 2, 0, 1, 2]);
        // A single value seen as [2, 3].
        assert!((0..6).all(|flat| source_index(flat, &[2, 3], &[]) == 0));
    }

    #[test]
    fn ravel_is_the_inverse_of_unravel() {
        let shape = [2, 3, 4];
        for flat in 0..24 {
            assert_eq!(ravel(&unravel(flat, &shape), &shape), flat);
        }
        assert_eq!(unravel(17, &shape), [1, 1, 1]);
    }

    #[test]
    fn lines_address_every_element_once() {
        let lines = Lines::along("test", &[2, 3, 4], 1).unwrap();
        assert_eq!((lines.outer, lines.length, lines.inner), (2, 3, 4));
        assert_eq!(lines.at(1, 2, 3), 23);
        assert_eq!(lines.count("test").unwrap(), 24);
        assert_eq!(lines.lines("test").unwrap(), 8);
        assert!(Lines::along("test", &[2, 3], 2).is_err());
        assert!(Lines::along("test", &[0, usize::MAX, 2], 0).is_err());
        let wide = Lines::along("test", &[usize::MAX, 0, 2], 1).unwrap();
        assert!(wide.lines("test").is_err());
        assert!(wide.with_length(1).count("test").is_err());
    }
}
