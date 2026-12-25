//! The reference of a formula: the same expression computed again on the host, in `f64`,
//! element by element, with a bound for how far the computation in `f32` may lie from it.
//!
//! Every element is a [`Bounded`], with the bounds described there. A value beyond the
//! largest `f32` is refused at the part of the source that gives it: in `f32` it is
//! infinite, and a later step such as `tanh` or `sigmoid` may hide that in a finite result.
//! A result whose range bound is more than a small share of its value is refused at the
//! part where the range was first left: in `f32` it says little about the exact value.

use crate::{
    host,
    language::{Elementwise, Input},
    lexer::Literal,
    program::{Operation, Part, Program},
};
use easylabs_api::{
    Basis, Binary, BlockError, Expected, HostTensor, HostValues, Reduction, Unary,
    bounded::{Bounded, LOST, MARGIN, UNDETERMINED, at_most, spread},
    shape,
};

/// What a reference is given at one call.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Given<'a> {
    pub x: Option<&'a HostTensor>,
    pub prediction: Option<&'a HostTensor>,
    pub target: Option<&'a HostTensor>,
    pub step: Option<f64>,
    pub total_steps: Option<f64>,
}

/// A plain number, computed on the host in `f64` as the block computes it, with a bound
/// for how far it may lie from the exact value: the rounding error every step actually
/// made, where `f64` can give it exactly (sums, products, quotients, squares and roots),
/// two spacings of `f64` where a function is computed, and what earlier errors become
/// through the step.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Number {
    value: f64,
    error: f64,
}

impl Number {
    fn exact(value: f64) -> Self {
        Self { value, error: 0.0 }
    }

    /// A number of the source: exact if an `f64` holds it, as it holds 0.5, otherwise within
    /// half a spacing of `f64`.
    fn literal(Literal { value, exact }: Literal) -> Self {
        Self {
            value,
            error: if exact { 0.0 } else { spacing(value) / 2.0 },
        }
    }

    /// `function` applied on the host, with its error.
    fn apply(self, function: Elementwise) -> Result<Self, host::HostFault> {
        let value = host::elementwise(function, self.value)?;
        let carried = moved(function, self.value, self.error);
        let own = match function {
            Elementwise::Negate | Elementwise::Relu | Elementwise::Abs => 0.0,
            Elementwise::Square => self.value.mul_add(self.value, -value).abs(),
            Elementwise::Sqrt if value > 0.0 => {
                value.mul_add(value, -self.value).abs() / (2.0 * value)
            }
            Elementwise::Sqrt => 0.0,
            Elementwise::Exp | Elementwise::Log | Elementwise::Tanh | Elementwise::Sigmoid => {
                2.0 * spacing(value)
            }
        };
        Ok(Self {
            value,
            error: carried + own,
        })
    }

    /// `operator` applied on the host, with its error.
    fn combine(
        self,
        operator: Binary,
        other: Self,
        minimum_divisor: f64,
    ) -> Result<Self, host::HostFault> {
        let (a, b) = (self.value, other.value);
        let value = host::binary(operator, a, b, minimum_divisor)?;
        let carried = match operator {
            Binary::Add | Binary::Subtract => self.error + other.error,
            Binary::Multiply => {
                b.abs() * self.error + a.abs() * other.error + self.error * other.error
            }
            Binary::Divide => {
                let room = b.abs() - other.error;
                if room > 0.0 {
                    (self.error + value.abs() * other.error) / room
                } else {
                    f64::INFINITY
                }
            }
            // One that lies further away than both errors together is never the chosen one.
            Binary::Minimum | Binary::Maximum if (a - b).abs() > self.error + other.error => {
                if value == a {
                    self.error
                } else {
                    other.error
                }
            }
            Binary::Minimum | Binary::Maximum => self.error.max(other.error),
        };
        let own = match operator {
            Binary::Add => sum_error(a, b, value),
            Binary::Subtract => sum_error(a, -b, value),
            Binary::Multiply => a.mul_add(b, -value).abs(),
            Binary::Divide => (-value).mul_add(b, a).abs() / b.abs(),
            Binary::Minimum | Binary::Maximum => 0.0,
        };
        Ok(Self {
            value,
            error: carried + own,
        })
    }
}

/// The distance from `value` to the next `f64` away from 0.
fn spacing(value: f64) -> f64 {
    let size = value.abs();
    if !size.is_finite() {
        return f64::INFINITY;
    }
    f64::from_bits(size.to_bits() + 1) - size
}

/// The exact rounding error of the sum `a + b`, which `f64` gave as `sum`.
fn sum_error(a: f64, b: f64, sum: f64) -> f64 {
    let moved = sum - a;
    ((a - (sum - moved)) + (b - moved)).abs()
}

/// The value of one part.
#[derive(Debug, Clone, PartialEq)]
enum Value {
    /// A plain number.
    Number(Number),
    /// A tensor, element by element, outermost axis first.
    Tensor {
        shape: Vec<usize>,
        elements: Vec<Bounded>,
    },
    /// The target of a formula that picks by it: whole numbers, which are exact and which
    /// nothing computes with.
    Whole {
        shape: Vec<usize>,
        numbers: Vec<i64>,
    },
}

/// The fault of a part that computes with whole numbers. A formula that would is refused
/// when it is read.
fn computes_with_whole(part: &Part) -> BlockError {
    fault_at(
        part,
        "this part of the formula computes with whole numbers; only pick reads them".to_owned(),
    )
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

/// The fault of a part that is a plain number, as the block reports it.
fn refused_at(part: &Part, fault: host::HostFault) -> BlockError {
    fault.at(part.position).into_block_error()
}

/// The reference of `program` with the parameter `values`, from the source of the formula
/// itself ([`Basis::Recomputed`]): per element of the result its
/// value and how far the computation in `f32` may lie from it, and the shape of the
/// result; `None` for a result that is a plain number.
pub(crate) fn reference(
    program: &Program,
    values: &[Option<f64>],
    given: &Given<'_>,
    minimum_divisor: f64,
) -> Result<(Expected, Option<Vec<usize>>), BlockError> {
    let parts = program.parts();
    let picks = program.picks();
    let mut results: Vec<Value> = Vec::with_capacity(parts.len());
    for (index, part) in parts.iter().enumerate() {
        let refused = |fault: host::HostFault| refused_at(part, fault);
        let value = match part.operation {
            Operation::Number(number) => Value::Number(Number::literal(number)),
            Operation::Input(Input::Target) if picks => target_numbers(given)?,
            Operation::Input(input) => input_value(given, input)?,
            Operation::Parameter(parameter) => {
                Value::Number(Number::exact(
                    values.get(parameter).copied().flatten().ok_or_else(|| {
                        BlockError::Invalid {
                            reason: "a parameter of the formula has no value".to_owned(),
                        }
                    })?,
                ))
            }
            Operation::Elementwise(function, operand) => match &results[operand.index()] {
                Value::Number(number) => Value::Number(number.apply(function).map_err(refused)?),
                Value::Tensor { shape, elements } => {
                    let elements = elements
                        .iter()
                        .enumerate()
                        .map(|(place, element)| {
                            settle(part, index, place, apply(function, *element, index))
                        })
                        .collect::<Result<_, _>>()?;
                    Value::Tensor {
                        shape: shape.clone(),
                        elements,
                    }
                }
                Value::Whole { .. } => return Err(computes_with_whole(part)),
            },
            Operation::Binary(operator, left, right) => {
                match (&results[left.index()], &results[right.index()]) {
                    (Value::Number(left), Value::Number(right)) => Value::Number(
                        left.combine(operator, *right, minimum_divisor)
                            .map_err(refused)?,
                    ),
                    (left, right) => {
                        let (left_shape, left) = as_tensor(part, left)?;
                        let (right_shape, right) = as_tensor(part, right)?;
                        combine(
                            part,
                            index,
                            operator,
                            (&left_shape, &left),
                            (&right_shape, &right),
                        )?
                    }
                }
            }
            Operation::Fold(reduction, operand) => match &results[operand.index()] {
                Value::Number(number) => Value::Number(*number),
                Value::Tensor { elements, .. } => {
                    let folded = fold(part, reduction, elements)?;
                    Value::Tensor {
                        shape: Vec::new(),
                        elements: vec![settle(part, index, 0, folded)?],
                    }
                }
                Value::Whole { .. } => return Err(computes_with_whole(part)),
            },
            Operation::LogSoftmax(operand) => log_softmax(part, index, &results[operand.index()])?,
            Operation::Pick(values, target) => {
                pick(part, &results[values.index()], &results[target.index()])?
            }
        };
        results.push(value);
    }
    let (Some(result), Some(last)) = (results.pop(), parts.last()) else {
        return Err(BlockError::Invalid {
            reason: "the formula has no expression".to_owned(),
        });
    };
    match result {
        Value::Number(number) => {
            let single = host::single(number.value).map_err(|fault| refused_at(last, fault))?;
            // Not `<=` alone: an infinite or undefined error is no bound.
            if !at_most(number.error, LOST * number.value.abs()) {
                return Err(undetermined(last, None, number.value, number.error));
            }
            let rounding = (number.value - f64::from(single)).abs();
            let expected = Expected::single(number.value, rounding);
            Ok((expected.on(Basis::Recomputed), None))
        }
        Value::Tensor { shape, elements } => {
            let scale = given_scale(given);
            let mut values = Vec::with_capacity(elements.len());
            let mut allowance = Vec::with_capacity(elements.len());
            for (place, element) in elements.iter().enumerate() {
                if element.range > LOST * element.value.abs() {
                    let at = element
                        .origin
                        .and_then(|origin| parts.get(origin))
                        .unwrap_or(last);
                    return Err(fault_at(
                        at,
                        format!(
                            "a value here falls below the smallest normal f32 number, where an \
                             engine keeps few of its digits or none; element {place} of the \
                             result, {:e}, may be off by up to {:e} through it",
                            element.value, element.range
                        ),
                    ));
                }
                let error = element.error();
                if !at_most(error, UNDETERMINED * element.value.abs().max(scale)) {
                    return Err(undetermined(last, Some(place), element.value, error));
                }
                values.push(element.value);
                allowance.push(MARGIN * error + f64::from(f32::MIN_POSITIVE));
            }
            let expected = Expected::new(values, allowance);
            Ok((expected.on(Basis::Recomputed), Some(shape)))
        }
        Value::Whole { .. } => Err(computes_with_whole(last)),
    }
}

/// The fault of a result that its own computation does not determine: the rounding on the
/// way may move it by more than a small share of itself, or of the values it is computed
/// from.
fn undetermined(part: &Part, place: Option<usize>, value: f64, error: f64) -> BlockError {
    let what = match place {
        Some(place) => format!("element {place} of the result"),
        None => "the result".to_owned(),
    };
    fault_at(
        part,
        format!(
            "{what} is {value:e}, but rounding on the way may move it by up to {error:e}: the \
             formula loses digits the result needs, as where a small number is added to a \
             large one and the large one is taken away again"
        ),
    )
}

/// The size of the largest value of the tensors a formula is given: a result is
/// determined by its computation if the rounding on the way stays a small share of it or
/// of this.
fn given_scale(given: &Given<'_>) -> f64 {
    [given.x, given.prediction, given.target]
        .into_iter()
        .flatten()
        .filter_map(|tensor| match tensor.values() {
            HostValues::F32(values) => Some(values),
            HostValues::I64(_) => None,
        })
        .flatten()
        .fold(0.0, |largest: f64, value| {
            largest.max(f64::from(value.abs()))
        })
}

/// The value of an input.
fn input_value(given: &Given<'_>, input: Input) -> Result<Value, BlockError> {
    let tensor = match input {
        Input::X => given.x,
        Input::Prediction => given.prediction,
        Input::Target => given.target,
        Input::Step | Input::TotalSteps => {
            let number = if input == Input::Step {
                given.step
            } else {
                given.total_steps
            };
            return number
                .map(|number| Value::Number(Number::exact(number)))
                .ok_or_else(|| missing(input));
        }
    };
    let tensor = tensor.ok_or_else(|| missing(input))?;
    let elements = match tensor.values() {
        HostValues::F32(values) => values
            .iter()
            .map(|value| Bounded::exact(f64::from(*value)))
            .collect(),
        HostValues::I64(_) => {
            return Err(BlockError::Input {
                input: input.name().to_owned(),
                reason: "holds whole numbers, a formula computes with f32 values".to_owned(),
            });
        }
    };
    Ok(Value::Tensor {
        shape: tensor.shape().to_vec(),
        elements,
    })
}

/// The target of a formula that picks by it.
fn target_numbers(given: &Given<'_>) -> Result<Value, BlockError> {
    let target = given.target.ok_or_else(|| missing(Input::Target))?;
    match target.values() {
        HostValues::I64(numbers) => Ok(Value::Whole {
            shape: target.shape().to_vec(),
            numbers: numbers.clone(),
        }),
        HostValues::F32(_) => Err(BlockError::Input {
            input: Input::Target.name().to_owned(),
            reason: "holds f32 values, pick reads it as whole numbers".to_owned(),
        }),
    }
}

fn missing(input: Input) -> BlockError {
    BlockError::MissingTensor {
        name: input.name().to_owned(),
    }
}

/// A value as a tensor: a plain number becomes a tensor without axes, rounded to `f32`
/// as the block rounds it.
fn as_tensor(part: &Part, value: &Value) -> Result<(Vec<usize>, Vec<Bounded>), BlockError> {
    match value {
        Value::Tensor { shape, elements } => Ok((shape.clone(), elements.clone())),
        Value::Number(number) => {
            let single = host::single(number.value).map_err(|fault| refused_at(part, fault))?;
            let element = Bounded::of_number(number.value, single, number.error);
            Ok((Vec::new(), vec![element]))
        }
        Value::Whole { .. } => Err(computes_with_whole(part)),
    }
}

/// Holds a computed element to the range of `f32`: a value beyond the largest `f32` or
/// not a number is refused here; a value below the smallest normal one adds to the range
/// bound.
fn settle(
    part: &Part,
    index: usize,
    place: usize,
    element: Bounded,
) -> Result<Bounded, BlockError> {
    let value = element.value;
    if !element.stays_finite() {
        return Err(fault_at(
            part,
            format!(
                "this part of the formula gives {value:e} for element {place}, which is beyond \
                 the largest f32 number or within its rounding of it; computed in f32 it may \
                 not be a finite number, whatever the steps after it make of it"
            ),
        ));
    }
    Ok(element.settled(index))
}

/// How far `function` moves when its operand moves by up to `error` from `value`; each
/// function of the language is monotone or convex. The root is taken of no less than 0, as
/// an operand below 0 gives no number in `f32` either; for `log` an end at or below 0 is
/// unbounded.
fn moved(function: Elementwise, value: f64, error: f64) -> f64 {
    let lower = if function == Elementwise::Sqrt {
        (value - error).max(0.0)
    } else {
        value - error
    };
    spread(
        |x| evaluate(function, x),
        value,
        error,
        (lower, value + error),
    )
}

/// `function` at `value` in `f64`, as the host computes it.
fn evaluate(function: Elementwise, value: f64) -> f64 {
    match function {
        Elementwise::Negate => -value,
        Elementwise::Relu => value.max(0.0),
        Elementwise::Tanh => value.tanh(),
        Elementwise::Sigmoid => 1.0 / (1.0 + (-value).exp()),
        Elementwise::Abs => value.abs(),
        Elementwise::Square => value * value,
        Elementwise::Exp => value.exp(),
        Elementwise::Log => value.ln(),
        Elementwise::Sqrt => value.sqrt(),
    }
}

/// Applies a function of one operand to an element, as part `index` of the formula.
fn apply(function: Elementwise, element: Bounded, index: usize) -> Bounded {
    let function = match function {
        Elementwise::Square => return element.square(),
        Elementwise::Negate => Unary::Neg,
        Elementwise::Relu => Unary::Relu,
        Elementwise::Tanh => Unary::Tanh,
        Elementwise::Sigmoid => Unary::Sigmoid,
        Elementwise::Abs => Unary::Abs,
        Elementwise::Exp => Unary::Exp,
        Elementwise::Log => Unary::Log,
        Elementwise::Sqrt => Unary::Sqrt,
    };
    element.unary(function, index)
}

/// Combines two tensors element by element, with broadcasting.
fn combine(
    part: &Part,
    index: usize,
    operator: Binary,
    (left_shape, left): (&[usize], &[Bounded]),
    (right_shape, right): (&[usize], &[Bounded]),
) -> Result<Value, BlockError> {
    let shape = shape::broadcast_fixed(left_shape, right_shape).ok_or_else(|| {
        fault_at(
            part,
            format!("the shapes {left_shape:?} and {right_shape:?} cannot be combined"),
        )
    })?;
    let count: usize = shape.iter().product();
    let mut elements = Vec::with_capacity(count);
    for place in 0..count {
        let one = left[shape::broadcast_place(place, &shape, left_shape)];
        let other = right[shape::broadcast_place(place, &shape, right_shape)];
        elements.push(settle(part, index, place, one.binary(operator, other))?);
    }
    Ok(Value::Tensor { shape, elements })
}

/// The logarithm of the softmax along the last axis, with the bound of
/// [`Bounded::log_softmax`].
fn log_softmax(part: &Part, index: usize, scores: &Value) -> Result<Value, BlockError> {
    let Value::Tensor { shape, elements } = scores else {
        return Err(computes_with_whole(part));
    };
    let Some(last) = shape.last() else {
        return Err(fault_at(
            part,
            "log_softmax works along the last axis, but is given a single number".to_owned(),
        ));
    };
    // An axis of length 0 holds no element, and there is no line to go through.
    let elements = elements
        .chunks((*last).max(1))
        .flat_map(Bounded::log_softmax)
        .enumerate()
        .map(|(place, element)| settle(part, index, place, element))
        .collect::<Result<_, _>>()?;
    Ok(Value::Tensor {
        shape: shape.clone(),
        elements,
    })
}

/// Of `values`, along the last axis, the one element whose number `target` holds at every
/// position. Nothing is computed: the element keeps its value and its bound. A number
/// outside the axis is refused, as the engine refuses it.
fn pick(part: &Part, values: &Value, target: &Value) -> Result<Value, BlockError> {
    let (
        Value::Tensor { shape, elements },
        Value::Whole {
            shape: positions,
            numbers,
        },
    ) = (values, target)
    else {
        return Err(fault_at(
            part,
            "pick needs a tensor of values and a target of whole numbers".to_owned(),
        ));
    };
    let last = match shape.split_last() {
        Some((last, before)) if before == positions => *last,
        _ => {
            return Err(fault_at(
                part,
                format!(
                    "the target has the shape {positions:?} and the values {shape:?}; pick \
                     needs one number for every position of the values, the shape without its \
                     last axis"
                ),
            ));
        }
    };
    let picked = numbers
        .iter()
        .enumerate()
        .map(|(place, number)| {
            usize::try_from(*number)
                .ok()
                .filter(|number| *number < last)
                .map(|number| elements[place * last + number])
                .ok_or_else(|| {
                    fault_at(
                        part,
                        format!(
                            "the target holds {number} at place {place}, but the last axis of \
                             the values has the numbers from 0 to {}",
                            last.saturating_sub(1)
                        ),
                    )
                })
        })
        .collect::<Result<_, _>>()?;
    let mut shape = positions.clone();
    shape.push(1);
    Ok(Value::Tensor {
        shape,
        elements: picked,
    })
}

/// Folds all elements into one.
fn fold(part: &Part, reduction: Reduction, elements: &[Bounded]) -> Result<Bounded, BlockError> {
    Bounded::fold(reduction, elements).ok_or_else(|| {
        fault_at(
            part,
            "this part of the formula folds a tensor without elements".to_owned(),
        )
    })
}
