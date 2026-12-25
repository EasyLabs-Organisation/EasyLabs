//! Operations that work element by element, with broadcasting.

use super::storage::{LARGEST_WHOLE_NUMBER, Stored, allocate, count, require, source_index};
use crate::{Binary, Comparison, OpsError, Unary, shape::broadcast_fixed};
use easylabs_ir::DType;

/// Applies `operation` to every element.
pub(super) fn unary(operation: Unary, input: &Stored) -> Result<Stored, OpsError> {
    require(operation.name(), input, DType::F32)?;
    let apply: fn(f32) -> f32 = match operation {
        Unary::Neg => |value| -value,
        Unary::Abs => f32::abs,
        Unary::Exp => f32::exp,
        Unary::Log => f32::ln,
        Unary::Sqrt => f32::sqrt,
        Unary::Tanh => f32::tanh,
        Unary::Sigmoid => sigmoid,
        Unary::Relu => |value| if value < 0.0 { 0.0 } else { value },
        Unary::Gelu => gelu,
    };
    let values = input.values.iter().map(|value| apply(*value)).collect();
    Ok(Stored::float(input.shape.clone(), values))
}

/// `1 / (1 + exp(-x))`, computed in `f64`: far out on the negative side the result is a
/// tiny number of `f32`, not 0, where `exp(-x)` alone would leave the range of `f32`.
fn sigmoid(value: f32) -> f32 {
    (1.0 / (1.0 + (-f64::from(value)).exp())) as f32
}

/// The Gaussian error linear unit: `x * erfc(-x / sqrt(2)) / 2`, which is
/// `x * (1 + erf(x / sqrt(2))) / 2`. The complementary error function keeps its relative
/// precision where it is tiny, so the result does too far out on the negative side.
fn gelu(value: f32) -> f32 {
    gelu_exact(f64::from(value)) as f32
}

/// The Gaussian error linear unit in `f64`, to about 1e-13 of its value.
pub(crate) fn gelu_exact(value: f64) -> f64 {
    value * 0.5 * erfc(-value / std::f64::consts::SQRT_2)
}

/// The complementary error function `1 - erf(x)`, to about 1e-13 of its value, also
/// where that value is tiny.
fn erfc(value: f64) -> f64 {
    if value.is_nan() {
        value
    } else if value < 0.0 {
        2.0 - erfc(-value)
    } else if value < 2.0 {
        1.0 - erf_series(value)
    } else {
        erfc_continued_fraction(value)
    }
}

/// The error function from its power series `2/sqrt(pi) * sum (-1)^n x^(2n+1) / (n! (2n+1))`,
/// for `0 <= x < 2`, where the series converges quickly and cancels little.
fn erf_series(value: f64) -> f64 {
    let square = value * value;
    let mut term = value;
    let mut sum = value;
    for n in 1..100_u32 {
        term *= -square / f64::from(n);
        let addend = term / f64::from(2 * n + 1);
        sum += addend;
        if addend.abs() <= 1e-17 * sum.abs() {
            break;
        }
    }
    sum * std::f64::consts::FRAC_2_SQRT_PI
}

/// The complementary error function from its continued fraction
/// `erfc(x) = exp(-x^2) / sqrt(pi) / (x + (1/2) / (x + 1 / (x + (3/2) / (x + ...))))`,
/// evaluated from the back, for `x >= 2`, where 160 levels are far more than enough.
fn erfc_continued_fraction(value: f64) -> f64 {
    const LEVELS: u32 = 160;
    let mut fraction = value;
    for level in (1..=LEVELS).rev() {
        fraction = value + f64::from(level) / 2.0 / fraction;
    }
    (-value * value).exp() / std::f64::consts::PI.sqrt() / fraction
}

/// The values of `tensor` repeated to `shape`, to which its shape has to broadcast;
/// `count` is the number of elements of `shape`.
fn expand(
    operation: &'static str,
    tensor: &Stored,
    shape: &[usize],
    count: usize,
) -> Result<Vec<f32>, OpsError> {
    if tensor.shape == shape {
        return Ok(tensor.values.clone());
    }
    let mut values = allocate(operation, count)?;
    values.extend((0..count).map(|flat| tensor.values[source_index(flat, shape, &tensor.shape)]));
    Ok(values)
}

/// The shape two tensors broadcast to, and its number of elements.
fn common_shape(
    operation: &'static str,
    left: &[usize],
    right: &[usize],
) -> Result<(Vec<usize>, usize), OpsError> {
    let shape = broadcast_fixed(left, right).ok_or_else(|| OpsError::Shape {
        operation,
        reason: format!("the shapes {left:?} and {right:?} cannot be combined"),
    })?;
    let count = count(operation, &shape)?;
    Ok((shape, count))
}

/// Applies `apply` to matching elements of two tensors.
fn zip(
    operation: &'static str,
    left: &Stored,
    right: &Stored,
    apply: impl Fn(f32, f32) -> f32,
) -> Result<(Vec<usize>, Vec<f32>), OpsError> {
    let (shape, count) = common_shape(operation, &left.shape, &right.shape)?;
    let left = expand(operation, left, &shape, count)?;
    let right = expand(operation, right, &shape, count)?;
    let mut values = allocate(operation, count)?;
    values.extend(
        left.iter()
            .zip(&right)
            .map(|(one, other)| apply(*one, *other)),
    );
    Ok((shape, values))
}

/// Applies `operation` to matching elements of two tensors of floating point numbers.
pub(super) fn binary(operation: Binary, left: &Stored, right: &Stored) -> Result<Stored, OpsError> {
    require(operation.name(), left, DType::F32)?;
    require(operation.name(), right, DType::F32)?;
    let apply: fn(f32, f32) -> f32 = match operation {
        Binary::Add => |one, other| one + other,
        Binary::Subtract => |one, other| one - other,
        Binary::Multiply => |one, other| one * other,
        Binary::Divide => |one, other| one / other,
        Binary::Minimum => |one, other| {
            if other < one || other.is_nan() {
                other
            } else {
                one
            }
        },
        Binary::Maximum => |one, other| {
            if other > one || other.is_nan() {
                other
            } else {
                one
            }
        },
    };
    let (shape, values) = zip(operation.name(), left, right, apply)?;
    Ok(Stored::float(shape, values))
}

/// Tests matching elements of two tensors of the same element type.
pub(super) fn compare(
    comparison: Comparison,
    left: &Stored,
    right: &Stored,
) -> Result<Stored, OpsError> {
    require(comparison.name(), right, left.dtype)?;
    let holds: fn(f32, f32) -> bool = match comparison {
        Comparison::Greater => |one, other| one > other,
        Comparison::Equal => |one, other| one == other,
    };
    let truth = |one, other| if holds(one, other) { 1.0 } else { 0.0 };
    let (shape, values) = zip(comparison.name(), left, right, truth)?;
    Ok(Stored {
        dtype: DType::Bool,
        shape,
        values,
    })
}

/// Takes each element from `when_true` where `condition` holds, else from `when_false`.
pub(super) fn choose(
    condition: &Stored,
    when_true: &Stored,
    when_false: &Stored,
) -> Result<Stored, OpsError> {
    const OPERATION: &str = "where";
    require(OPERATION, condition, DType::Bool)?;
    require(OPERATION, when_false, when_true.dtype)?;
    let (sources, _) = common_shape(OPERATION, &when_true.shape, &when_false.shape)?;
    let (shape, count) = common_shape(OPERATION, &condition.shape, &sources)?;
    let condition = expand(OPERATION, condition, &shape, count)?;
    let when_true_values = expand(OPERATION, when_true, &shape, count)?;
    let when_false_values = expand(OPERATION, when_false, &shape, count)?;
    let mut values = allocate(OPERATION, count)?;
    values.extend((0..count).map(|place| {
        if condition[place] != 0.0 {
            when_true_values[place]
        } else {
            when_false_values[place]
        }
    }));
    Ok(Stored {
        dtype: when_true.dtype,
        shape,
        values,
    })
}

/// Converts the elements to `dtype`.
pub(super) fn cast(input: &Stored, dtype: DType) -> Result<Stored, OpsError> {
    let values = match dtype {
        DType::F32 => input.values.clone(),
        DType::Bool => input
            .values
            .iter()
            .map(|value| if *value != 0.0 { 1.0 } else { 0.0 })
            .collect(),
        DType::I64 => {
            // 2^63: the first whole number beyond every i64.
            const BEYOND_I64: f32 = 9_223_372_036_854_775_808.0;
            let kept = LARGEST_WHOLE_NUMBER as f32;
            let mut values = allocate("cast", input.values.len())?;
            for value in &input.values {
                let whole = value.trunc();
                if !(whole.abs() < BEYOND_I64 || whole == -BEYOND_I64) {
                    return Err(OpsError::Argument {
                        operation: "cast",
                        reason: format!("{value} has no whole number of 64 bits"),
                    });
                }
                if whole.abs() > kept {
                    return Err(OpsError::Unsupported {
                        operation: "cast",
                        reason: format!(
                            "the reference implementation keeps whole numbers up to \
                             {LARGEST_WHOLE_NUMBER} only, {whole} is beyond that"
                        ),
                    });
                }
                values.push(whole);
            }
            values
        }
    };
    Ok(Stored {
        dtype,
        shape: input.shape.clone(),
        values,
    })
}

#[cfg(test)]
mod tests {
    use super::erfc;

    #[test]
    fn the_error_function_matches_known_values() {
        // Values of erf from a table, to seven places.
        for (value, expected) in [
            (0.0, 0.0),
            (0.5, 0.520_499_9),
            (1.0, 0.842_700_8),
            (2.0, 0.995_322_3),
            (-1.0, -0.842_700_8),
        ] {
            assert!((1.0 - erfc(value) - expected).abs() < 2e-7, "erf({value})");
        }
    }

    #[test]
    fn the_complementary_error_function_keeps_its_relative_precision() {
        // Values of erfc from a table, to sixteen places; the series and the continued
        // fraction meet at 2.
        for (value, expected) in [
            (-1.0, 1.842_700_792_949_714_8),
            (0.5, 0.479_500_122_186_953_5),
            (2.0, 4.677_734_981_047_266e-3),
            (3.0, 2.209_049_699_858_544e-5),
            (5.0, 1.537_459_794_428_035e-12),
            (10.0, 2.088_487_583_762_545e-45),
        ] {
            let error = ((erfc(value) - expected) / expected).abs();
            assert!(
                error < 1e-10,
                "erfc({value}) = {}, error {error}",
                erfc(value)
            );
        }
        assert_eq!(erfc(f64::INFINITY), 0.0);
        assert_eq!(erfc(f64::NEG_INFINITY), 2.0);
        assert!(erfc(f64::NAN).is_nan());
    }
}
