//! What a step and an evaluation require of their numbers: a loss that is one finite number,
//! and a step that leaves only finite numbers behind.
//!
//! A step waits for the device once for both: its loss and the answer whether everything it
//! leaves behind is finite are read together, after the optimizer. Reading the loss on its
//! own, before the gradients, would make the device finish the forward pass before the
//! backward pass can be queued.

use super::{OPTIMIZER, Parameter};
use crate::{
    ops::{Kept, guarded, transfer},
    tensor::{BoolTensor, FloatTensor, Stored, Value},
};
use burn::tensor::{Bool, Tensor};
use easylabs_api::{BlockError, Ops, OpsError, TensorHandle};
use easylabs_ir::DType;

/// The name of the check in errors of the device.
const OPERATION: &str = "finite";

/// Requires a loss to be a tensor of floating point numbers without axes. Its value is not
/// read.
pub(super) fn loss_form(ops: &mut dyn Ops, loss: TensorHandle) -> Result<(), BlockError> {
    let (dtype, shape) = (ops.dtype(loss)?, ops.shape(loss)?);
    if dtype != DType::F32 || !shape.is_empty() {
        return Err(BlockError::Invalid {
            reason: format!(
                "the loss has to be one {} number without axes, but it holds {dtype} values of \
                 shape {shape:?}",
                DType::F32
            ),
        });
    }
    Ok(())
}

/// The value of a loss, which has to be a tensor of floating point numbers without axes.
pub(super) fn single_number(ops: &mut dyn Ops, loss: TensorHandle) -> Result<f32, BlockError> {
    loss_form(ops, loss)?;
    Ok(ops.item(loss)?)
}

/// The loss of a step, and whether the renewed trainable tensors and every tensor the
/// optimizer keeps hold finite numbers only. Both are computed on the device and read
/// together: the step waits for the device once.
pub(super) fn loss_and_finite(
    loss: &Stored,
    kept: &Kept,
    parameters: &[&Parameter],
    renewed: &[Stored],
) -> Result<(f32, bool), OpsError> {
    let loss = loss.as_float(OPERATION)?.clone();
    let named = left_behind(kept, parameters, renewed);
    let tensors: Vec<&FloatTensor> = named.iter().map(|(_, tensor)| *tensor).collect();
    guarded(OPERATION, || {
        let loss: Tensor<1> = loss.inner().reshape([1]);
        let both = match finite_on_device(&tensors) {
            Some(finite) => Tensor::cat(vec![loss, finite.float()], 0),
            None => loss,
        };
        let values = both
            .try_to_vec_as::<f32>()
            .map_err(|error| transfer::backend(OPERATION, error))?;
        match values.as_slice() {
            [loss] => Ok((*loss, true)),
            [loss, finite] => Ok((*loss, *finite == 1.0)),
            _ => Err(OpsError::Backend {
                operation: OPERATION,
                reason: format!("the device answered with {} numbers", values.len()),
            }),
        }
    })
}

/// The refusal of a step that left a number that is not finite behind, naming the first
/// tensor that holds one. Each tensor is asked on its own: this waits for the device once
/// per tensor up to that one.
pub(super) fn not_finite(
    kept: &Kept,
    parameters: &[&Parameter],
    renewed: &[Stored],
) -> Result<BlockError, OpsError> {
    for (name, tensor) in left_behind(kept, parameters, renewed) {
        let finite = guarded(OPERATION, || match finite_on_device(&[tensor]) {
            Some(finite) => finite
                .try_into_scalar::<bool>()
                .map_err(|error| transfer::backend(OPERATION, error)),
            None => Ok(true),
        })?;
        if !finite {
            return Ok(refusal(&name));
        }
    }
    // The answer for all tensors together said no, so one of them holds such a number; a
    // device that answers differently for each is named as such.
    Ok(refusal("a tensor that the device could not name"))
}

/// The refusal of a step that left `name` with numbers that are not finite.
fn refusal(name: &str) -> BlockError {
    BlockError::Invalid {
        reason: format!(
            "the step left {name} with values that are not finite, so it was not applied. A \
             smaller learning rate usually helps"
        ),
    }
}

/// What a step leaves behind that has to be finite: the renewed trainable tensors and every
/// tensor of floating point numbers the optimizer keeps, each with its name for an error.
/// A trainable tensor that does not hold finite numbers would hand on a model that cannot
/// train.
fn left_behind<'a>(
    kept: &'a Kept,
    parameters: &[&Parameter],
    renewed: &'a [Stored],
) -> Vec<(String, &'a FloatTensor)> {
    let mut named: Vec<(String, &FloatTensor)> = Vec::new();
    for (parameter, value) in parameters.iter().zip(renewed) {
        if let Value::Float(tensor) = &value.value {
            named.push((
                format!("the trainable tensor \"{}\"", parameter.name),
                tensor,
            ));
        }
    }
    for ((block, key), tensor) in &kept.states {
        if let (true, Value::Float(values)) = (block == OPTIMIZER, &tensor.value) {
            named.push((format!("its state \"{key}\""), values));
        }
    }
    named
}

/// Whether every element of every tensor is a finite number, as one truth value on the
/// device; `None` for no tensors. A value that is not a number compares false, an infinity
/// lies above the largest finite number.
fn finite_on_device(tensors: &[&FloatTensor]) -> Option<Tensor<1, Bool>> {
    tensors
        .iter()
        .map(|tensor| {
            let all: BoolTensor = (*tensor).clone().inner().abs().lower_equal_scalar(f32::MAX);
            all.all()
        })
        .reduce(|left, right| left.bool_and(right))
}
