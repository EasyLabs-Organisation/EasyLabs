//! Operations that work element by element, with broadcasting.

use super::exact::{self, Curve, Pair};
use crate::tensor::{BoolTensor, Budget, FloatTensor, IntTensor, RANK, Stored, Value};
use burn::tensor::{Tensor, kind::Basic};
use easylabs_api::{Binary, Comparison, OpsError, Unary, shape::broadcast_fixed};
use easylabs_ir::DType;

/// Applies `operation` to every element.
///
/// The value is Burn's, from one operation. When `recorded`, the derivative through
/// `input` follows the rule of [`exact`].
pub(super) fn unary(operation: Unary, input: &Stored, recorded: bool) -> Result<Stored, OpsError> {
    let tensor = input.as_float(operation.name())?.clone();
    let curve = match operation {
        Unary::Neg => return Ok(Stored::float(input.shape.clone(), tensor.neg())),
        Unary::Relu => Curve::Relu,
        Unary::Abs => Curve::Abs,
        Unary::Exp => Curve::Exp,
        Unary::Log => Curve::Log,
        Unary::Sqrt => Curve::Sqrt,
        Unary::Tanh => Curve::Tanh,
        Unary::Sigmoid => Curve::Sigmoid,
        Unary::Gelu => Curve::Gelu,
    };
    let result = match recorded {
        true => exact::curve(curve, tensor),
        false => exact::value(curve, tensor),
    };
    Ok(Stored::float(input.shape.clone(), result))
}

/// The shape two shapes broadcast to, as a block sees it and as Burn is given it. A
/// result of that shape with elements of `dtype` has to fit `budget`.
fn common_shape(
    operation: &'static str,
    left: &[usize],
    right: &[usize],
    budget: Budget,
    dtype: DType,
) -> Result<(Vec<usize>, [usize; RANK]), OpsError> {
    let shape = broadcast_fixed(left, right).ok_or_else(|| OpsError::Shape {
        operation,
        reason: format!("the shapes {left:?} and {right:?} cannot be combined"),
    })?;
    let kept = budget.check(operation, &shape, dtype)?;
    Ok((shape, kept))
}

/// The tensor repeated to `target`, to which its shape has to broadcast.
pub(super) fn expanded<K: Basic>(
    tensor: Tensor<RANK, K>,
    target: [usize; RANK],
) -> Tensor<RANK, K> {
    if tensor.dims() == target {
        tensor
    } else {
        tensor.expand(target)
    }
}

/// Applies `operation` to matching elements of two tensors of floating point numbers.
///
/// The value is Burn's, from one operation. When derivatives are recorded through one of
/// the operands (`recorded`), those of a product and a quotient follow the rule of
/// [`exact`].
pub(super) fn binary(
    operation: Binary,
    left: &Stored,
    right: &Stored,
    recorded: (bool, bool),
    budget: Budget,
) -> Result<Stored, OpsError> {
    let name = operation.name();
    let (one, other) = (left.as_float(name)?, right.as_float(name)?);
    let (shape, kept) = common_shape(name, &left.shape, &right.shape, budget, DType::F32)?;
    let one = expanded(one.clone(), kept);
    let other = expanded(other.clone(), kept);
    let traced = recorded.0 || recorded.1;
    let result = match operation {
        Binary::Add => one.add(other),
        Binary::Subtract => one.sub(other),
        Binary::Multiply if traced => exact::pair(Pair::Product, one, other),
        Binary::Multiply => one.mul(other),
        Binary::Divide if traced => exact::pair(Pair::Quotient, one, other),
        Binary::Divide => one.div(other),
        Binary::Minimum => one.min_pair(other),
        Binary::Maximum => one.max_pair(other),
    };
    Ok(Stored::float(shape, result))
}

/// Tests matching elements of two tensors of the same element type.
pub(super) fn compare(
    comparison: Comparison,
    left: &Stored,
    right: &Stored,
    budget: Budget,
) -> Result<Stored, OpsError> {
    let name = comparison.name();
    if left.dtype() != right.dtype() {
        return Err(OpsError::DType {
            operation: name,
            expected: left.dtype(),
            found: right.dtype(),
        });
    }
    let (shape, kept) = common_shape(name, &left.shape, &right.shape, budget, DType::Bool)?;
    let result = match (&left.value, &right.value) {
        (Value::Float(one), Value::Float(other)) => {
            let (one, other) = (expanded(one.clone(), kept), expanded(other.clone(), kept));
            match comparison {
                Comparison::Greater => one.greater(other),
                Comparison::Equal => one.equal(other),
            }
        }
        (Value::Int(one), Value::Int(other)) => {
            compare_whole(comparison, one.clone(), other.clone(), kept)
        }
        (Value::Bool(one), Value::Bool(other)) => {
            compare_truths(comparison, one.clone(), other.clone(), kept)
        }
        _ => {
            return Err(OpsError::DType {
                operation: name,
                expected: left.dtype(),
                found: right.dtype(),
            });
        }
    };
    Ok(Stored::bool(shape, result))
}

fn compare_whole(
    comparison: Comparison,
    one: IntTensor,
    other: IntTensor,
    kept: [usize; RANK],
) -> BoolTensor {
    let (one, other) = (expanded(one, kept), expanded(other, kept));
    match comparison {
        Comparison::Greater => one.greater(other),
        Comparison::Equal => one.equal(other),
    }
}

/// Compares truth values as the numbers 1 and 0 they stand for. No tensor wider than a truth
/// value is made on the way, so nothing is larger than the result the budget allows.
fn compare_truths(
    comparison: Comparison,
    one: BoolTensor,
    other: BoolTensor,
    kept: [usize; RANK],
) -> BoolTensor {
    match comparison {
        // 1 > 0 is the only pair in which the first is greater: `one` holds, `other` does not.
        Comparison::Greater => expanded(one, kept).bool_and(expanded(other.bool_not(), kept)),
        Comparison::Equal => expanded(one, kept).equal(expanded(other, kept)),
    }
}

/// Takes each element from `when_true` where `condition` holds, else from `when_false`.
pub(super) fn choose(
    condition: &Stored,
    when_true: &Stored,
    when_false: &Stored,
    budget: Budget,
) -> Result<Stored, OpsError> {
    const OPERATION: &str = "where";
    let mask = condition.as_bool(OPERATION)?;
    if when_true.dtype() != when_false.dtype() {
        return Err(OpsError::DType {
            operation: OPERATION,
            expected: when_true.dtype(),
            found: when_false.dtype(),
        });
    }
    let dtype = when_true.dtype();
    let (sources, _) = common_shape(
        OPERATION,
        &when_true.shape,
        &when_false.shape,
        budget,
        dtype,
    )?;
    let (shape, kept) = common_shape(OPERATION, &condition.shape, &sources, budget, dtype)?;
    let mask = expanded(mask.clone(), kept);
    // Burn's `mask_where` takes the second tensor where the mask holds.
    let value = match (&when_true.value, &when_false.value) {
        (Value::Float(chosen), Value::Float(otherwise)) => Value::Float(
            expanded(otherwise.clone(), kept).mask_where(mask, expanded(chosen.clone(), kept)),
        ),
        (Value::Int(chosen), Value::Int(otherwise)) => Value::Int(
            expanded(otherwise.clone(), kept).mask_where(mask, expanded(chosen.clone(), kept)),
        ),
        (Value::Bool(chosen), Value::Bool(otherwise)) => Value::Bool(
            expanded(otherwise.clone(), kept).mask_where(mask, expanded(chosen.clone(), kept)),
        ),
        _ => {
            return Err(OpsError::DType {
                operation: OPERATION,
                expected: when_true.dtype(),
                found: when_false.dtype(),
            });
        }
    };
    Ok(Stored {
        shape,
        value,
        known: None,
        watched: false,
    })
}

/// Converts the elements to `dtype`.
///
/// A fraction is cut off towards zero. A number that is not finite, or beyond the whole
/// numbers this engine keeps, has no whole number and is refused; finding that out asks
/// the device for one truth value.
pub(super) fn cast(input: &Stored, dtype: DType) -> Result<Stored, OpsError> {
    let shape = input.shape.clone();
    let value = match (&input.value, dtype) {
        (Value::Float(tensor), DType::F32) => Value::Float(tensor.clone()),
        (Value::Int(tensor), DType::I64) => Value::Int(tensor.clone()),
        (Value::Bool(tensor), DType::Bool) => Value::Bool(tensor.clone()),
        (Value::Float(tensor), DType::I64) => {
            check_whole(tensor)?;
            Value::Int(tensor.clone().int())
        }
        (Value::Float(tensor), DType::Bool) => Value::Bool(tensor.clone().not_equal_scalar(0.0)),
        (Value::Int(tensor), DType::F32) => Value::Float(tensor.clone().float()),
        (Value::Int(tensor), DType::Bool) => Value::Bool(tensor.clone().not_equal_scalar(0)),
        (Value::Bool(tensor), DType::F32) => Value::Float(tensor.clone().float()),
        (Value::Bool(tensor), DType::I64) => Value::Int(tensor.clone().int()),
    };
    let known = match dtype {
        DType::I64 => input.known.clone(),
        DType::F32 | DType::Bool => None,
    };
    Ok(Stored {
        shape,
        value,
        known,
        watched: false,
    })
}

/// Refuses floating point numbers that have no whole number in the range of this engine.
fn check_whole(tensor: &FloatTensor) -> Result<(), OpsError> {
    // Every `f32` strictly inside this bound is finite and fits 32 bits after truncation.
    const BOUND: f32 = 2_147_483_648.0;
    let fits = tensor
        .clone()
        .inner()
        .abs()
        .lower_scalar(BOUND)
        .all()
        .try_into_scalar::<bool>()
        .map_err(|error| OpsError::Backend {
            operation: "cast",
            reason: format!("{error:?}"),
        })?;
    if fits {
        Ok(())
    } else {
        Err(OpsError::Argument {
            operation: "cast",
            reason: "the tensor holds a number that is not finite or lies beyond 32 bits; it has \
                     no whole number in this engine"
                .to_owned(),
        })
    }
}
