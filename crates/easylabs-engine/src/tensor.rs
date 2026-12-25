//! How the engine keeps a tensor.
//!
//! Burn fixes the number of axes of a tensor in its type (`Tensor<3>`), while a block decides
//! it at run time. The engine therefore keeps every tensor with [`RANK`] axes: the shape a
//! block sees is filled up with leading axes of length 1. A tensor without axes is kept
//! with the shape `[1, 1, 1, 1, 1, 1]`.

use burn::tensor::{Bool, BoolStore, Device, Int, Tensor};
use easylabs_api::OpsError;
use easylabs_ir::DType;
use std::sync::Arc;

/// The number of axes every tensor is kept with, and so the largest number of axes a
/// block can ask for.
pub(crate) const RANK: usize = 6;

/// The largest whole number a tensor of whole numbers holds, in either direction: graphics
/// cards compute with 32 bits, and a run has to mean the same on every device.
pub(crate) const LARGEST_WHOLE_NUMBER: i64 = i32::MAX as i64;

/// A tensor of floating point numbers as Burn holds it.
pub(crate) type FloatTensor = Tensor<RANK>;
/// A tensor of whole numbers as Burn holds it.
pub(crate) type IntTensor = Tensor<RANK, Int>;
/// A tensor of truth values as Burn holds it.
pub(crate) type BoolTensor = Tensor<RANK, Bool>;

/// The elements of a tensor, on the device.
#[derive(Debug, Clone)]
pub(crate) enum Value {
    /// Floating point numbers.
    Float(FloatTensor),
    /// Whole numbers.
    Int(IntTensor),
    /// Truth values.
    Bool(BoolTensor),
}

/// A tensor as the engine keeps it.
#[derive(Debug, Clone)]
pub(crate) struct Stored {
    /// The shape a block sees: the length of every axis, outermost first.
    pub shape: Vec<usize>,
    /// The elements, on the device, with [`RANK`] axes.
    pub value: Value,
    /// The elements of a tensor of whole numbers, where they are known without asking the
    /// device. Indices are checked against them.
    pub known: Option<Arc<Vec<i64>>>,
    /// Whether the tensor is a starting point for derivatives.
    pub watched: bool,
}

impl Stored {
    /// A tensor of floating point numbers that is no starting point for derivatives.
    pub fn float(shape: Vec<usize>, tensor: FloatTensor) -> Self {
        Self {
            shape,
            value: Value::Float(tensor),
            known: None,
            watched: false,
        }
    }

    /// A tensor of whole numbers whose elements only the device knows.
    pub fn int(shape: Vec<usize>, tensor: IntTensor) -> Self {
        Self {
            shape,
            value: Value::Int(tensor),
            known: None,
            watched: false,
        }
    }

    /// A tensor of truth values.
    pub fn bool(shape: Vec<usize>, tensor: BoolTensor) -> Self {
        Self {
            shape,
            value: Value::Bool(tensor),
            known: None,
            watched: false,
        }
    }

    /// The type of the elements.
    pub fn dtype(&self) -> DType {
        match self.value {
            Value::Float(_) => DType::F32,
            Value::Int(_) => DType::I64,
            Value::Bool(_) => DType::Bool,
        }
    }

    /// The number of axes a block sees.
    pub fn rank(&self) -> usize {
        self.shape.len()
    }

    /// The elements as floating point numbers, or the error of `operation` for a tensor of
    /// another type.
    pub fn as_float(&self, operation: &'static str) -> Result<&FloatTensor, OpsError> {
        match &self.value {
            Value::Float(tensor) => Ok(tensor),
            _ => Err(self.wrong_dtype(operation, DType::F32)),
        }
    }

    /// The elements as whole numbers, or the error of `operation` for a tensor of another
    /// type.
    pub fn as_int(&self, operation: &'static str) -> Result<&IntTensor, OpsError> {
        match &self.value {
            Value::Int(tensor) => Ok(tensor),
            _ => Err(self.wrong_dtype(operation, DType::I64)),
        }
    }

    /// The elements as truth values, or the error of `operation` for a tensor of another
    /// type.
    pub fn as_bool(&self, operation: &'static str) -> Result<&BoolTensor, OpsError> {
        match &self.value {
            Value::Bool(tensor) => Ok(tensor),
            _ => Err(self.wrong_dtype(operation, DType::Bool)),
        }
    }

    fn wrong_dtype(&self, operation: &'static str, expected: DType) -> OpsError {
        OpsError::DType {
            operation,
            expected,
            found: self.dtype(),
        }
    }
}

/// The shape Burn is given for a tensor a block sees with `shape`: filled up with leading
/// axes of length 1.
///
/// Refused are more than [`RANK`] axes and an axis of length 0, which the engine does not
/// keep.
pub(crate) fn padded(operation: &'static str, shape: &[usize]) -> Result<[usize; RANK], OpsError> {
    let Some(offset) = RANK.checked_sub(shape.len()) else {
        return Err(OpsError::Unsupported {
            operation,
            reason: format!(
                "the shape {shape:?} has {} axes, this engine keeps tensors of up to {RANK} axes",
                shape.len()
            ),
        });
    };
    if shape.contains(&0) {
        return Err(OpsError::Unsupported {
            operation,
            reason: format!(
                "the shape {shape:?} holds no element, this engine keeps no empty tensors"
            ),
        });
    }
    if easylabs_api::element_count(shape).is_none() {
        return Err(OpsError::Shape {
            operation,
            reason: format!("the shape {shape:?} holds more values than this machine can count"),
        });
    }
    if bytes(shape, WIDEST_ELEMENT_BYTES).is_none_or(|bytes| bytes > ADDRESSABLE_BYTES) {
        return Err(OpsError::Shape {
            operation,
            reason: format!(
                "the shape {shape:?} holds more values than fit the memory this machine can \
                 address"
            ),
        });
    }
    let mut lengths = [1; RANK];
    lengths[offset..].copy_from_slice(shape);
    Ok(lengths)
}

/// The bytes of the widest element the engine keeps: a whole number in main memory.
const WIDEST_ELEMENT_BYTES: u64 = 8;

/// The most bytes one block of memory can have on this machine.
const ADDRESSABLE_BYTES: u64 = isize::MAX.unsigned_abs() as u64;

/// The bytes of `shape` elements of `element_bytes` bytes each, if that is a number.
fn bytes(shape: &[usize], element_bytes: u64) -> Option<u64> {
    easylabs_api::element_count(shape)
        .and_then(|count| u64::try_from(count).ok())
        .and_then(|count| count.checked_mul(element_bytes))
}

/// The most memory a single tensor may take: the memory of the worker under the safety
/// profile, or a limit the caller sets. An operation whose result would take more is
/// refused before anything is reserved for it.
///
/// A number takes 4 bytes, a whole number 8, as in main memory. A truth value takes the
/// bytes its device keeps it in: 1 on the processor, and 4 on a graphics card whose shader
/// language has no single byte to keep it in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Budget {
    max_bytes: u64,
    truth_bytes: u64,
}

impl Budget {
    /// A budget of `max_bytes` bytes per tensor, for a device that keeps a truth value in a
    /// byte.
    pub fn new(max_bytes: u64) -> Self {
        Self {
            max_bytes,
            truth_bytes: 1,
        }
    }

    /// No budget beyond what this machine can address.
    pub fn unbounded() -> Self {
        Self::new(ADDRESSABLE_BYTES)
    }

    /// The same budget, for tensors kept on `device`.
    pub fn on(self, device: &Device) -> Self {
        let truth_bytes = match device.settings().bool_dtype {
            BoolStore::U32 => 4,
            BoolStore::Native | BoolStore::U8 => 1,
        };
        Self {
            truth_bytes,
            ..self
        }
    }

    /// The bytes one element of `dtype` takes.
    fn element_bytes(self, dtype: DType) -> u64 {
        match dtype {
            DType::F32 => 4,
            DType::I64 => 8,
            DType::Bool => self.truth_bytes,
        }
    }

    /// Requires a result of `shape` with elements of `dtype` to be one the engine keeps and
    /// to fit the budget; returns the shape Burn is given.
    pub fn check(
        self,
        operation: &'static str,
        shape: &[usize],
        dtype: DType,
    ) -> Result<[usize; RANK], OpsError> {
        let kept = padded(operation, shape)?;
        match bytes(shape, self.element_bytes(dtype)) {
            Some(bytes) if bytes <= self.max_bytes => Ok(kept),
            _ => Err(OpsError::Unsupported {
                operation,
                reason: format!(
                    "a result of shape {shape:?} with {dtype} values would take more than the \
                     {} bytes a tensor may take",
                    self.max_bytes
                ),
            }),
        }
    }
}

/// The axis of the kept tensor that the axis `axis` of a tensor with `rank` axes is, or
/// the error of `operation` for an axis the tensor does not have.
pub(crate) fn kept_axis(
    operation: &'static str,
    axis: usize,
    rank: usize,
) -> Result<usize, OpsError> {
    if axis < rank && rank <= RANK {
        Ok(axis + RANK - rank)
    } else {
        Err(OpsError::Axis {
            operation,
            axis,
            rank,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_shape_is_filled_up_with_leading_axes() {
        assert_eq!(padded("test", &[]).unwrap(), [1; RANK]);
        assert_eq!(padded("test", &[2, 3]).unwrap(), [1, 1, 1, 1, 2, 3]);
        assert_eq!(
            padded("test", &[1, 2, 3, 4, 5, 6]).unwrap(),
            [1, 2, 3, 4, 5, 6]
        );
    }

    #[test]
    fn too_many_axes_and_empty_tensors_are_refused() {
        let too_many = padded("test", &[1; RANK + 1]).unwrap_err();
        assert_eq!(too_many.code(), "EL-API-007");
        assert!(too_many.to_string().contains("up to 6 axes"));
        assert_eq!(padded("test", &[2, 0]).unwrap_err().code(), "EL-API-007");
        assert_eq!(
            padded("test", &[usize::MAX, 2]).unwrap_err().code(),
            "EL-API-002"
        );
    }

    #[test]
    fn an_axis_is_counted_from_the_first_axis_a_block_sees() {
        assert_eq!(kept_axis("test", 0, 2).unwrap(), 4);
        assert_eq!(kept_axis("test", 1, 2).unwrap(), 5);
        assert_eq!(kept_axis("test", 2, 2).unwrap_err().code(), "EL-API-004");
        assert_eq!(kept_axis("test", 0, 0).unwrap_err().code(), "EL-API-004");
    }
}
