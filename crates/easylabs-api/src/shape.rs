//! Shapes without tensors: the checks a block runs before any number is touched.

use easylabs_ir::{DType, Dim, TensorType};
use std::collections::BTreeMap;

/// Why two shapes, or a shape and a tensor, do not fit. Each kind has a stable code.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ShapeFault {
    /// Two shapes cannot be combined element by element.
    #[error("the shapes {left} and {right} cannot be combined")]
    Incompatible {
        /// The shape of the left side, as text.
        left: String,
        /// The shape of the right side, as text.
        right: String,
    },
    /// A shape names a length that nothing gives a value to.
    #[error("nothing states the length \"{symbol}\"")]
    UnknownSymbol {
        /// The name of the length.
        symbol: String,
    },
    /// The elements have the wrong type.
    #[error("the tensor holds {found} values, {expected} is needed")]
    DType {
        /// The element type that is needed.
        expected: DType,
        /// The element type that was found.
        found: DType,
    },
    /// The tensor has the wrong number of axes.
    #[error("the tensor has {found} axes, {expected} are needed")]
    Rank {
        /// The number of axes that is needed.
        expected: usize,
        /// The number of axes that was found.
        found: usize,
    },
    /// An axis has the wrong length.
    #[error("axis {axis} has length {found}, {expected} is needed")]
    Length {
        /// The axis, counted from 0.
        axis: usize,
        /// The length that is needed.
        expected: usize,
        /// The length that was found.
        found: usize,
    },
    /// A named length has two different values.
    #[error("the length \"{symbol}\" is {bound} in one place and {found} in another")]
    Conflict {
        /// The name of the length.
        symbol: String,
        /// The value it got first.
        bound: usize,
        /// The different value it was given later.
        found: usize,
    },
}

impl ShapeFault {
    /// The stable code of this kind of fault.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Incompatible { .. } => "EL-API-121",
            Self::UnknownSymbol { .. } => "EL-API-122",
            Self::DType { .. } => "EL-API-123",
            Self::Rank { .. } => "EL-API-124",
            Self::Length { .. } => "EL-API-125",
            Self::Conflict { .. } => "EL-API-126",
        }
    }
}

/// A shape as text: `[batch, seq, 32]`.
pub fn describe(shape: &[Dim]) -> String {
    let lengths: Vec<String> = shape.iter().map(Dim::to_string).collect();
    format!("[{}]", lengths.join(", "))
}

/// The shape of an element-by-element operation on two tensors, under the broadcasting
/// rule of [`Ops`](crate::Ops): shapes are aligned at the last axis, and an axis of length
/// 1, or a missing leading axis, takes the length of the other side.
///
/// Two named lengths fit only if they have the same name; a named length and a fixed
/// length other than 1 do not fit, because nothing proves them equal.
pub fn broadcast(left: &[Dim], right: &[Dim]) -> Result<Vec<Dim>, ShapeFault> {
    let rank = left.len().max(right.len());
    let mut combined = Vec::with_capacity(rank);
    for position in 0..rank {
        let from_left = aligned(left, rank, position);
        let from_right = aligned(right, rank, position);
        let length = match (from_left, from_right) {
            (Some(one), Some(other)) if one == other => one,
            (Some(Dim::Fixed(1)), Some(other)) | (None, Some(other)) => other,
            (Some(one), Some(Dim::Fixed(1))) | (Some(one), None) => one,
            _ => {
                return Err(ShapeFault::Incompatible {
                    left: describe(left),
                    right: describe(right),
                });
            }
        };
        combined.push(length.clone());
    }
    Ok(combined)
}

/// The same rule as [`broadcast`] for shapes whose lengths are all known, or `None` if the
/// shapes do not fit.
pub fn broadcast_fixed(left: &[usize], right: &[usize]) -> Option<Vec<usize>> {
    let rank = left.len().max(right.len());
    (0..rank)
        .map(|position| {
            let from_left = aligned(left, rank, position).copied().unwrap_or(1);
            let from_right = aligned(right, rank, position).copied().unwrap_or(1);
            match (from_left, from_right) {
                (one, other) if one == other => Some(one),
                (1, other) => Some(other),
                (one, 1) => Some(one),
                _ => None,
            }
        })
        .collect()
}

/// The place in a tensor of shape `from` that broadcasting takes element `place` of a tensor
/// of shape `to` from. `from` has to broadcast to `to`, and `to` to hold the element.
pub fn broadcast_place(place: usize, to: &[usize], from: &[usize]) -> usize {
    let mut rest = place;
    let mut index = 0;
    let mut stride = 1;
    let offset = to.len().saturating_sub(from.len());
    for axis in (0..to.len()).rev() {
        let length = to[axis].max(1);
        let position = rest % length;
        rest /= length;
        if axis >= offset {
            let length = from[axis - offset];
            if length != 1 {
                index += position * stride;
            }
            stride *= length;
        }
    }
    index
}

/// The entry of `shape` at `position` of a shape of `rank` axes, aligned at the last axis.
fn aligned<T>(shape: &[T], rank: usize, position: usize) -> Option<&T> {
    position
        .checked_sub(rank - shape.len())
        .and_then(|index| shape.get(index))
}

/// The shape with every named length replaced by its value in `sizes`.
pub fn resolve(shape: &[Dim], sizes: &BTreeMap<String, usize>) -> Result<Vec<usize>, ShapeFault> {
    shape
        .iter()
        .map(|dim| match dim {
            Dim::Fixed(length) => Ok(*length),
            Dim::Symbol(symbol) => {
                sizes
                    .get(symbol)
                    .copied()
                    .ok_or_else(|| ShapeFault::UnknownSymbol {
                        symbol: symbol.clone(),
                    })
            }
        })
        .collect()
}

/// Checks a tensor with known `dtype` and `shape` against the type a port `expected`.
///
/// A named length that `sizes` does not hold yet gets the length found here; one that it
/// holds has to agree. So the first tensor of a step decides what `batch` is, and every
/// later tensor is held to it. `sizes` is left unchanged if the check fails.
pub fn bind(
    expected: &TensorType,
    dtype: DType,
    shape: &[usize],
    sizes: &mut BTreeMap<String, usize>,
) -> Result<(), ShapeFault> {
    if expected.dtype != dtype {
        return Err(ShapeFault::DType {
            expected: expected.dtype,
            found: dtype,
        });
    }
    if expected.rank() != shape.len() {
        return Err(ShapeFault::Rank {
            expected: expected.rank(),
            found: shape.len(),
        });
    }
    let mut bound = sizes.clone();
    for (axis, (dim, found)) in expected.shape.iter().zip(shape).enumerate() {
        match dim {
            Dim::Fixed(length) if length == found => {}
            Dim::Fixed(length) => {
                return Err(ShapeFault::Length {
                    axis,
                    expected: *length,
                    found: *found,
                });
            }
            Dim::Symbol(symbol) => match bound.get(symbol) {
                Some(length) if length == found => {}
                Some(length) => {
                    return Err(ShapeFault::Conflict {
                        symbol: symbol.clone(),
                        bound: *length,
                        found: *found,
                    });
                }
                None => {
                    bound.insert(symbol.clone(), *found);
                }
            },
        }
    }
    *sizes = bound;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::broadcast_place;

    #[test]
    fn broadcasting_takes_the_element_of_the_same_place_or_the_single_one() {
        assert_eq!(broadcast_place(5, &[2, 3], &[2, 3]), 5);
        assert_eq!(broadcast_place(5, &[2, 3], &[3]), 2);
        assert_eq!(broadcast_place(5, &[2, 3], &[2, 1]), 1);
        assert_eq!(broadcast_place(5, &[2, 3], &[]), 0);
    }
}
