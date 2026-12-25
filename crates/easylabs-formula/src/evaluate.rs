//! Computing a formula: plain numbers here, tensors through [`Ops`].

use crate::{
    host::{self, HostFault},
    language::{Elementwise, Input},
    program::{Operation, Part, Program},
};
use easylabs_api::{BlockError, Ops, OpsError, TensorHandle};

/// What a formula is given at one call. A kind of block fills the fields of its inputs.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Given {
    /// The input tensor of a layer.
    pub x: Option<TensorHandle>,
    /// What the model produced.
    pub prediction: Option<TensorHandle>,
    /// What the model should have produced.
    pub target: Option<TensorHandle>,
    /// The number of the step.
    pub step: Option<f64>,
    /// The number of steps of the whole run.
    pub total_steps: Option<f64>,
}

impl Given {
    /// The value of an input.
    fn value(&self, input: Input) -> Result<Value, BlockError> {
        let value = match input {
            Input::X => self.x.map(Value::Tensor),
            Input::Prediction => self.prediction.map(Value::Tensor),
            Input::Target => self.target.map(Value::Tensor),
            Input::Step => self.step.map(Value::Number),
            Input::TotalSteps => self.total_steps.map(Value::Number),
        };
        value.ok_or_else(|| BlockError::MissingTensor {
            name: input.name().to_owned(),
        })
    }
}

/// The value of one part of a formula.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Value {
    /// A plain number: the part depends on no tensor.
    Number(f64),
    /// A tensor.
    Tensor(TensorHandle),
}

/// The fault of a part as the fault of a block, with the place in the source.
fn fault_at(part: &Part, message: String) -> BlockError {
    BlockError::Source {
        line: Some(part.position.line),
        column: Some(part.position.column),
        message,
        fault: None,
    }
}

/// The fault of a part that is a plain number, for which a formula is refused when it is read
/// as far as its numbers are known then.
fn refused_at(part: &Part, fault: HostFault) -> BlockError {
    fault.at(part.position).into_block_error()
}

/// Computes the result of `program`.
///
/// `values` holds the value of every parameter, `minimum_divisor` the smallest distance
/// from zero a divisor may have. A part that depends on no tensor stays a plain number; it
/// becomes a tensor without axes where it meets one.
fn evaluate(
    program: &Program,
    values: &[Option<f64>],
    given: &Given,
    minimum_divisor: f64,
    ops: &mut dyn Ops,
) -> Result<Value, BlockError> {
    let mut results: Vec<Value> = Vec::with_capacity(program.parts().len());
    for part in program.parts() {
        let refused = |fault: HostFault| refused_at(part, fault);
        let failed = |error: OpsError| fault_at(part, error.to_string());
        let value = match part.operation {
            Operation::Number(number) => Value::Number(number.value),
            Operation::Input(input) => given.value(input)?,
            Operation::Parameter(parameter) => {
                Value::Number(parameter_value(program, values, parameter)?)
            }
            Operation::Elementwise(function, operand) => match results[operand.index()] {
                Value::Number(value) => {
                    Value::Number(host::elementwise(function, value).map_err(refused)?)
                }
                Value::Tensor(tensor) => {
                    Value::Tensor(apply(ops, function, tensor).map_err(failed)?)
                }
            },
            Operation::Binary(operator, left, right) => {
                match (results[left.index()], results[right.index()]) {
                    (Value::Number(left), Value::Number(right)) => Value::Number(
                        host::binary(operator, left, right, minimum_divisor).map_err(refused)?,
                    ),
                    // A number that divides a tensor is made of numbers and parameters
                    // alone; it was checked when the block was built.
                    (left, right) => {
                        let left = as_tensor(ops, part, left)?;
                        let right = as_tensor(ops, part, right)?;
                        Value::Tensor(ops.binary(operator, left, right).map_err(failed)?)
                    }
                }
            }
            Operation::Fold(reduction, operand) => match results[operand.index()] {
                Value::Number(value) => Value::Number(value),
                Value::Tensor(tensor) => {
                    Value::Tensor(ops.reduce(reduction, tensor, None).map_err(failed)?)
                }
            },
            Operation::LogSoftmax(operand) => {
                let scores = as_tensor(ops, part, results[operand.index()])?;
                Value::Tensor(log_softmax(ops, scores).map_err(failed)?)
            }
            Operation::Pick(values, target) => {
                let values = as_tensor(ops, part, results[values.index()])?;
                let target = as_tensor(ops, part, results[target.index()])?;
                Value::Tensor(pick(ops, values, target).map_err(failed)?)
            }
        };
        results.push(value);
    }
    results.last().copied().ok_or_else(|| BlockError::Invalid {
        reason: "the formula has no expression".to_owned(),
    })
}

/// The logarithm of the softmax along the last axis. A tensor without axes is refused by
/// the operation, which finds no axis 0.
fn log_softmax(ops: &mut dyn Ops, scores: TensorHandle) -> Result<TensorHandle, OpsError> {
    let last = ops.shape(scores)?.len().saturating_sub(1);
    ops.log_softmax(scores, last)
}

/// Of `values`, along the last axis, the one element whose number `target` holds at every
/// position. The last axis stays, with length 1.
///
/// These are the operations of the built-in cross entropy in its order: a formula that
/// writes it down gives the same bits. The operation refuses a number outside the axis, and
/// a target that does not have one number for every position.
fn pick(
    ops: &mut dyn Ops,
    values: TensorHandle,
    target: TensorHandle,
) -> Result<TensorHandle, OpsError> {
    let mut places = ops.shape(target)?;
    let last = places.len();
    places.push(1);
    let right = ops.reshape(target, &places)?;
    ops.gather(values, last, right)
}

/// The value of a parameter, or the fault of a formula that was not given one.
fn parameter_value(
    program: &Program,
    values: &[Option<f64>],
    parameter: usize,
) -> Result<f64, BlockError> {
    values
        .get(parameter)
        .copied()
        .flatten()
        .ok_or_else(|| BlockError::Param {
            param: program
                .parameters
                .get(parameter)
                .map(|parameter| parameter.name.clone())
                .unwrap_or_default(),
            reason: "has no value; build the block with its parameters first".to_owned(),
        })
}

/// A plain number as the `f32` it becomes where it meets a tensor or leaves as a learning
/// rate: it has to be finite, must not become 0 unless it is 0 ([`host::single`]), and an
/// `f32` has to hold it exactly or round it to a normal number ([`host::keeps_digits`]).
fn single(part: &Part, number: f64) -> Result<f32, BlockError> {
    let single = host::single(number).map_err(|fault| refused_at(part, fault))?;
    if host::keeps_digits(number, single) {
        Ok(single)
    } else {
        Err(fault_at(part, host::TOO_CLOSE_TO_ZERO.to_owned()))
    }
}

/// A value as a tensor: a plain number becomes a tensor without axes.
fn as_tensor(ops: &mut dyn Ops, part: &Part, value: Value) -> Result<TensorHandle, BlockError> {
    match value {
        Value::Tensor(tensor) => Ok(tensor),
        Value::Number(number) => {
            let number = single(part, number)?;
            ops.scalar(number)
                .map_err(|error| fault_at(part, error.to_string()))
        }
    }
}

/// Applies a function of one operand to every element of a tensor.
fn apply(
    ops: &mut dyn Ops,
    function: Elementwise,
    tensor: TensorHandle,
) -> Result<TensorHandle, OpsError> {
    match function {
        Elementwise::Negate => ops.neg(tensor),
        Elementwise::Relu => ops.relu(tensor),
        Elementwise::Tanh => ops.tanh(tensor),
        Elementwise::Sigmoid => ops.sigmoid(tensor),
        Elementwise::Abs => ops.abs(tensor),
        Elementwise::Square => ops.square(tensor),
        Elementwise::Exp => ops.exp(tensor),
        Elementwise::Log => ops.log(tensor),
        Elementwise::Sqrt => ops.sqrt(tensor),
    }
}

/// Computes a formula whose result is used as a tensor.
pub(crate) fn tensor(
    program: &Program,
    values: &[Option<f64>],
    given: &Given,
    minimum_divisor: f64,
    ops: &mut dyn Ops,
) -> Result<TensorHandle, BlockError> {
    let result = evaluate(program, values, given, minimum_divisor, ops)?;
    match (result, program.parts().last()) {
        (Value::Tensor(tensor), _) => Ok(tensor),
        (number, Some(part)) => as_tensor(ops, part, number),
        (Value::Number(number), None) => Ok(ops.scalar(number as f32)?),
    }
}

/// Computes a formula whose result is used as one number. A plain number has to become an
/// `f32` as it would where it meets a tensor; the fault is that of the last part.
pub(crate) fn number(
    program: &Program,
    values: &[Option<f64>],
    given: &Given,
    minimum_divisor: f64,
    ops: &mut dyn Ops,
) -> Result<f32, BlockError> {
    match (
        evaluate(program, values, given, minimum_divisor, ops)?,
        program.parts().last(),
    ) {
        (Value::Number(number), Some(part)) => single(part, number),
        (Value::Number(number), None) => Ok(number as f32),
        (Value::Tensor(tensor), _) => Ok(ops.item(tensor)?),
    }
}
