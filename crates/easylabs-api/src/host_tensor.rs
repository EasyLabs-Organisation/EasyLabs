//! Tensor data in main memory, as it crosses the border of an engine.

use crate::OpsError;
use easylabs_ir::DType;

/// The number of elements of a tensor with this shape, or `None` if it does not fit a
/// `usize`. A shape without axes has one element.
pub fn element_count(shape: &[usize]) -> Option<usize> {
    shape
        .iter()
        .try_fold(1usize, |count, length| count.checked_mul(*length))
}

/// The elements of a [`HostTensor`], outermost axis first.
#[derive(Debug, Clone, PartialEq)]
pub enum HostValues {
    /// 32-bit floating point numbers.
    F32(Vec<f32>),
    /// 64-bit whole numbers, for example token ids.
    I64(Vec<i64>),
}

/// A tensor in main memory: a batch on its way into a session, or a result on its way out.
///
/// The number of values always matches the shape; the constructors refuse anything else.
#[derive(Debug, Clone, PartialEq)]
pub struct HostTensor {
    shape: Vec<usize>,
    values: HostValues,
}

impl HostTensor {
    /// A tensor of floating point numbers.
    pub fn f32(shape: Vec<usize>, values: Vec<f32>) -> Result<Self, OpsError> {
        check_count(&shape, values.len())?;
        Ok(Self {
            shape,
            values: HostValues::F32(values),
        })
    }

    /// A tensor of whole numbers.
    pub fn i64(shape: Vec<usize>, values: Vec<i64>) -> Result<Self, OpsError> {
        check_count(&shape, values.len())?;
        Ok(Self {
            shape,
            values: HostValues::I64(values),
        })
    }

    /// The type of the elements.
    pub fn dtype(&self) -> DType {
        match self.values {
            HostValues::F32(_) => DType::F32,
            HostValues::I64(_) => DType::I64,
        }
    }

    /// The length of every axis, outermost first.
    pub fn shape(&self) -> &[usize] {
        &self.shape
    }

    /// The elements, outermost axis first.
    pub fn values(&self) -> &HostValues {
        &self.values
    }
}

fn check_count(shape: &[usize], found: usize) -> Result<(), OpsError> {
    match element_count(shape) {
        Some(expected) if expected == found => Ok(()),
        Some(expected) => Err(OpsError::Shape {
            operation: "tensor",
            reason: format!("the shape {shape:?} holds {expected} values, {found} were given"),
        }),
        None => Err(OpsError::Shape {
            operation: "tensor",
            reason: format!("the shape {shape:?} holds more values than this machine can count"),
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_shape_without_axes_holds_one_value() {
        assert_eq!(element_count(&[]), Some(1));
        assert_eq!(element_count(&[2, 3]), Some(6));
        assert_eq!(element_count(&[4, 0]), Some(0));
        assert_eq!(element_count(&[usize::MAX, 2]), None);
    }

    #[test]
    fn the_number_of_values_has_to_match_the_shape() {
        let tensor = HostTensor::i64(vec![2, 2], vec![1, 2, 3, 4]).unwrap();
        assert_eq!(tensor.dtype(), DType::I64);
        assert_eq!(tensor.shape(), &[2, 2]);
        let error = HostTensor::f32(vec![2, 2], vec![0.0; 3]).unwrap_err();
        assert_eq!(error.code(), "EL-API-002");
        assert!(error.to_string().contains("holds 4 values, 3 were given"));
        assert!(HostTensor::f32(vec![usize::MAX, 2], Vec::new()).is_err());
    }
}
