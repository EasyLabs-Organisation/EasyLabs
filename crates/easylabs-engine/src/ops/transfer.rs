//! Moving tensors between main memory and the device.

use crate::tensor::{Budget, LARGEST_WHOLE_NUMBER, Stored, Value, padded};
use burn::tensor::{Device, Tensor, TensorData};
use easylabs_api::{HostTensor, OpsError, element_count};
use easylabs_ir::DType;
use std::sync::Arc;

/// The error for a device that failed to hand out or take data.
pub(crate) fn backend(operation: &'static str, error: impl std::fmt::Debug) -> OpsError {
    OpsError::Backend {
        operation,
        reason: format!("{error:?}"),
    }
}

/// Requires `found` values for a tensor of `shape`.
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

/// A new tensor of floating point numbers on `device`.
pub(crate) fn float_tensor(
    device: &Device,
    shape: &[usize],
    values: &[f32],
) -> Result<Stored, OpsError> {
    let kept = padded("tensor", shape)?;
    check_count(shape, values.len())?;
    let data = TensorData::new(values.to_vec(), kept);
    Ok(Stored::float(
        shape.to_vec(),
        Tensor::from_data(data, device),
    ))
}

/// A new tensor of whole numbers on `device`. The engine remembers the values, so that it
/// can check them when they are used as indices.
pub(crate) fn int_tensor(
    device: &Device,
    shape: &[usize],
    values: &[i64],
) -> Result<Stored, OpsError> {
    let kept = padded("tensor", shape)?;
    check_count(shape, values.len())?;
    if let Some(value) = values
        .iter()
        .find(|value| value.unsigned_abs() > LARGEST_WHOLE_NUMBER.unsigned_abs())
    {
        return Err(OpsError::Unsupported {
            operation: "tensor",
            reason: format!(
                "this engine keeps whole numbers up to {LARGEST_WHOLE_NUMBER} only, {value} is \
                 beyond that"
            ),
        });
    }
    let data = TensorData::new(values.to_vec(), kept);
    Ok(Stored {
        known: Some(Arc::new(values.to_vec())),
        ..Stored::int(shape.to_vec(), Tensor::from_data(data, device))
    })
}

/// The elements of a tensor as floating point numbers, outermost axis first. Whole numbers
/// are converted, truth values become 1 and 0. This waits for the device.
///
/// The copy in main memory is a tensor of numbers and keeps to `budget` as one: for truth
/// values it is wider than the tensor it is read from.
pub(crate) fn read_f32(
    operation: &'static str,
    tensor: &Stored,
    budget: Budget,
) -> Result<Vec<f32>, OpsError> {
    budget.check(operation, &tensor.shape, DType::F32)?;
    if let Some(known) = &tensor.known {
        return Ok(known.iter().map(|value| *value as f32).collect());
    }
    match &tensor.value {
        Value::Float(values) => values.try_to_vec_as::<f32>(),
        Value::Int(values) => values.try_to_vec_as::<f32>(),
        Value::Bool(_) => {
            let truths = read_bool(operation, tensor)?;
            return Ok(truths.into_iter().map(f32::from).collect());
        }
    }
    .map_err(|error| backend(operation, error))
}

/// The elements of a tensor of whole numbers or truth values as whole numbers, outermost
/// axis first. This waits for the device.
///
/// The copy in main memory is a tensor of whole numbers and keeps to `budget` as one: for
/// truth values it is wider than the tensor it is read from.
pub(crate) fn read_i64(
    operation: &'static str,
    tensor: &Stored,
    budget: Budget,
) -> Result<Vec<i64>, OpsError> {
    let values = match &tensor.value {
        Value::Float(_) => {
            return Err(OpsError::DType {
                operation,
                expected: DType::I64,
                found: DType::F32,
            });
        }
        Value::Int(values) => values,
        Value::Bool(_) => {
            budget.check(operation, &tensor.shape, DType::I64)?;
            let truths = read_bool(operation, tensor)?;
            return Ok(truths.into_iter().map(i64::from).collect());
        }
    };
    budget.check(operation, &tensor.shape, DType::I64)?;
    if let Some(known) = &tensor.known {
        return Ok(known.as_ref().clone());
    }
    values
        .try_to_vec_as::<i64>()
        .map_err(|error| backend(operation, error))
}

/// The truth values of a tensor of truth values, outermost axis first, one byte each: no
/// wider than the tensor. This waits for the device.
pub(crate) fn read_bool(operation: &'static str, tensor: &Stored) -> Result<Vec<bool>, OpsError> {
    tensor
        .as_bool(operation)?
        .try_to_vec_as::<bool>()
        .map_err(|error| backend(operation, error))
}

/// A copy of the tensor in main memory, which keeps to `budget`. Truth values become the
/// whole numbers 1 and 0.
pub(crate) fn download(
    operation: &'static str,
    tensor: &Stored,
    budget: Budget,
) -> Result<HostTensor, OpsError> {
    match &tensor.value {
        Value::Float(_) => {
            HostTensor::f32(tensor.shape.clone(), read_f32(operation, tensor, budget)?)
        }
        Value::Int(_) | Value::Bool(_) => {
            HostTensor::i64(tensor.shape.clone(), read_i64(operation, tensor, budget)?)
        }
    }
}
