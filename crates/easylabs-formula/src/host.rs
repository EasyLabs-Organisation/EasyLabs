//! Arithmetic on plain numbers: the parts of a formula that depend on no tensor.
//!
//! Such parts are computed here in `f64`, when the formula is read as far as the numbers
//! are known and at every call for the rest. A result has to fit an `f32`, because that is
//! what it becomes the moment it meets a tensor or leaves as a learning rate.

use crate::language::Elementwise;
use easylabs_api::Binary;
use easylabs_ir::FormulaLimits;
use std::fmt;

/// Why a computation on plain numbers was refused.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum HostFault {
    /// A division by a number too close to zero.
    DivisorTooSmall {
        /// The divisor.
        value: f64,
        /// The smallest distance from zero the project allows.
        minimum: f64,
    },
    /// The result is infinite, not a number, or too large for an `f32`.
    NotFinite,
    /// The value is not 0, but as an `f32` it is.
    Vanishes {
        /// The value.
        value: f64,
    },
    /// The exact result is not 0, but too small for an `f64`, and the computation gave 0.
    Underflow,
}

impl fmt::Display for HostFault {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::DivisorTooSmall { value, minimum } => write!(
                formatter,
                "the divisor is {value}; this project needs a divisor that is at least {minimum} \
                 away from zero"
            ),
            Self::NotFinite => formatter
                .write_str("this part of the formula gives a value that is not a finite number"),
            Self::Vanishes { value } => write!(
                formatter,
                "this part of the formula gives {value:e}, which is not 0 but becomes 0 as an \
                 f32, as it does where it meets a tensor or leaves as a learning rate"
            ),
            Self::Underflow => formatter.write_str(
                "this part of the formula is not 0, but below the smallest normal f64 number, \
                 too small to compute with; it would give 0, or a number with few of its \
                 digits, and carry that on",
            ),
        }
    }
}

/// The smallest distance from zero a divisor may have: the reciprocal of the largest
/// constant, so that dividing cannot do what multiplying may not.
pub(crate) fn minimum_divisor(limits: &FormulaLimits) -> f64 {
    1.0 / f64::from(limits.max_constant)
}

/// Holds a value to the range of finite `f32` numbers.
pub(crate) fn finite(value: f64) -> Result<f64, HostFault> {
    if (value as f32).is_finite() {
        Ok(value)
    } else {
        Err(HostFault::NotFinite)
    }
}

/// Why a number cannot become the `f32` of a tensor or of a learning rate although it is
/// finite and does not become 0 ([`keeps_digits`]).
pub(crate) const TOO_CLOSE_TO_ZERO: &str = "this part of the formula gives a number too close \
     to zero for an f32, which would lose digits or become 0";

/// A value as the `f32` it becomes where it meets a tensor or leaves as a learning rate:
/// it has to be finite there, and a value that is not 0 must not become 0.
pub(crate) fn single(value: f64) -> Result<f32, HostFault> {
    let single = finite(value)? as f32;
    if single == 0.0 && value != 0.0 {
        return Err(HostFault::Vanishes { value });
    }
    Ok(single)
}

/// Whether `single`, the `f32` [`single`] made of `value`, holds `value` exactly or is a
/// normal number. Below the normal range an `f32` keeps fewer than its 24 significant
/// bits, so a value there would change by more than a rounding. A computed value is
/// refused then ([`TOO_CLOSE_TO_ZERO`]); the script language passes numbers into tensors
/// by the same rule.
pub(crate) fn keeps_digits(value: f64, single: f32) -> bool {
    f64::from(single) == value || single.is_normal()
}

/// Holds a divisor to its smallest distance from zero.
pub(crate) fn divisor(value: f64, minimum: f64) -> Result<(), HostFault> {
    if value.abs() >= minimum {
        Ok(())
    } else {
        Err(HostFault::DivisorTooSmall { value, minimum })
    }
}

/// Refuses a result of 0 where the exact result is not 0, and a result below the smallest
/// normal `f64`, which keeps only a few of its digits: four roots of the smallest `f64`
/// are already off by 3.6 %.
fn not_lost(result: f64, exact_is_zero: bool) -> Result<f64, HostFault> {
    let subnormal = result != 0.0 && result.abs() < f64::MIN_POSITIVE;
    if (result == 0.0 && !exact_is_zero) || subnormal {
        Err(HostFault::Underflow)
    } else {
        Ok(result)
    }
}

/// Applies a function of one operand.
pub(crate) fn elementwise(function: Elementwise, value: f64) -> Result<f64, HostFault> {
    let result = finite(match function {
        Elementwise::Negate => -value,
        Elementwise::Relu => value.max(0.0),
        Elementwise::Tanh => value.tanh(),
        Elementwise::Sigmoid => 1.0 / (1.0 + (-value).exp()),
        Elementwise::Abs => value.abs(),
        Elementwise::Square => value * value,
        Elementwise::Exp => value.exp(),
        Elementwise::Log => value.ln(),
        Elementwise::Sqrt => value.sqrt(),
    })?;
    // Only these can round a result that is not 0 to 0: exp and sigmoid are never 0, the
    // square of a number that is not 0 is not 0.
    let exact_is_zero = match function {
        Elementwise::Exp | Elementwise::Sigmoid => false,
        Elementwise::Square => value == 0.0,
        _ => true,
    };
    not_lost(result, exact_is_zero)
}

/// Applies a function of two operands.
pub(crate) fn binary(
    operator: Binary,
    left: f64,
    right: f64,
    minimum_divisor: f64,
) -> Result<f64, HostFault> {
    let result = finite(match operator {
        Binary::Add => left + right,
        Binary::Subtract => left - right,
        Binary::Multiply => left * right,
        Binary::Divide => {
            divisor(right, minimum_divisor)?;
            left / right
        }
        Binary::Minimum => left.min(right),
        Binary::Maximum => left.max(right),
    })?;
    // A sum or difference of two `f64` that is 0 is exactly 0; a product or quotient may
    // fall below the smallest `f64`.
    let exact_is_zero = match operator {
        Binary::Multiply => left == 0.0 || right == 0.0,
        Binary::Divide => left == 0.0,
        _ => true,
    };
    not_lost(result, exact_is_zero)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn results_have_to_fit_an_f32() {
        assert_eq!(finite(3.0e38), Ok(3.0e38));
        assert_eq!(finite(-3.5e38), Err(HostFault::NotFinite));
        assert_eq!(finite(f64::NAN), Err(HostFault::NotFinite));
        assert_eq!(
            elementwise(Elementwise::Exp, 100.0),
            Err(HostFault::NotFinite)
        );
        assert_eq!(
            elementwise(Elementwise::Log, 0.0),
            Err(HostFault::NotFinite)
        );
        assert_eq!(
            elementwise(Elementwise::Sqrt, -1.0),
            Err(HostFault::NotFinite)
        );
        assert_eq!(
            binary(Binary::Multiply, 1.0e30, 1.0e30, 0.01),
            Err(HostFault::NotFinite)
        );
    }

    #[test]
    fn a_number_becomes_an_f32_only_inside_the_normal_range_or_exactly() {
        // The f32 of `value` if both rules let it pass, else `None`.
        let kept = |value: f64| {
            single(value)
                .ok()
                .filter(|single| keeps_digits(value, *single))
        };
        let smallest_normal = f64::from(f32::MIN_POSITIVE);
        assert_eq!(kept(0.1), Some(0.1_f32));
        assert_eq!(kept(0.0).map(f32::to_bits), Some(0.0_f32.to_bits()));
        assert_eq!(kept(-0.0).map(f32::to_bits), Some((-0.0_f32).to_bits()));
        assert_eq!(kept(smallest_normal), Some(f32::MIN_POSITIVE));
        assert_eq!(kept(-smallest_normal), Some(-f32::MIN_POSITIVE));
        // Just below the normal range, but rounding up into it.
        let edge = smallest_normal - 2f64.powi(-150);
        assert_eq!(kept(edge), Some(f32::MIN_POSITIVE));
        assert_eq!(kept(edge - 2f64.powi(-170)), None);
        // A number an f32 holds exactly below the normal range passes unchanged.
        assert_eq!(kept(2f64.powi(-149)), Some(2f32.powi(-149)));
        assert_eq!(kept(3.0 * 2f64.powi(-149)), Some(3.0 * 2f32.powi(-149)));
        // Below the normal range and not exact: the f32 is not 0, but lost digits.
        assert_eq!(single(1e-40).map(|single| single != 0.0), Ok(true));
        assert_eq!(kept(1e-40), None);
        // A number that becomes 0 is refused by `single` itself.
        assert_eq!(single(1e-300), Err(HostFault::Vanishes { value: 1e-300 }));
        assert_eq!(single(-1e-300), Err(HostFault::Vanishes { value: -1e-300 }));
        assert_eq!(kept(f64::MIN_POSITIVE), None);
    }

    #[test]
    fn a_result_that_falls_below_the_smallest_f64_is_refused() {
        assert_eq!(
            elementwise(Elementwise::Exp, -800.0),
            Err(HostFault::Underflow)
        );
        assert_eq!(
            elementwise(Elementwise::Sigmoid, -800.0),
            Err(HostFault::Underflow)
        );
        assert_eq!(
            elementwise(Elementwise::Square, 1.0e-200),
            Err(HostFault::Underflow)
        );
        assert_eq!(
            binary(Binary::Multiply, 1.0e-200, 1.0e-200, 0.01),
            Err(HostFault::Underflow)
        );
        // Not 0 but below the smallest normal f64: a single bit of exp(-745) is left.
        assert_eq!(
            elementwise(Elementwise::Exp, -745.0),
            Err(HostFault::Underflow)
        );
        assert_eq!(
            binary(Binary::Multiply, 1.0e-160, 1.0e-160, 0.01),
            Err(HostFault::Underflow)
        );
        assert_eq!(binary(Binary::Multiply, 0.0, 1.0e-200, 0.01), Ok(0.0));
        assert_eq!(binary(Binary::Subtract, 1.0, 1.0, 0.01), Ok(0.0));
        assert_eq!(elementwise(Elementwise::Relu, -1.0), Ok(0.0));
    }

    #[test]
    fn functions_compute_what_their_names_say() {
        assert_eq!(elementwise(Elementwise::Negate, 2.0), Ok(-2.0));
        assert_eq!(elementwise(Elementwise::Relu, -2.0), Ok(0.0));
        assert_eq!(elementwise(Elementwise::Sigmoid, 0.0), Ok(0.5));
        assert_eq!(elementwise(Elementwise::Abs, -2.0), Ok(2.0));
        assert_eq!(elementwise(Elementwise::Square, -3.0), Ok(9.0));
        assert_eq!(elementwise(Elementwise::Tanh, 0.0), Ok(0.0));
        assert_eq!(binary(Binary::Subtract, 1.0, 3.0, 0.01), Ok(-2.0));
        assert_eq!(binary(Binary::Minimum, 1.0, 3.0, 0.01), Ok(1.0));
        assert_eq!(binary(Binary::Maximum, 1.0, 3.0, 0.01), Ok(3.0));
    }

    #[test]
    fn a_divisor_keeps_its_distance_from_zero() {
        let limits = FormulaLimits {
            max_source_bytes: 0,
            max_nodes: 0,
            max_constant: 100,
        };
        let minimum = minimum_divisor(&limits);
        assert_eq!(minimum, 0.01);
        assert_eq!(binary(Binary::Divide, 1.0, -0.01, minimum), Ok(-100.0));
        let fault = binary(Binary::Divide, 1.0, 0.009, minimum).unwrap_err();
        assert_eq!(
            fault.to_string(),
            "the divisor is 0.009; this project needs a divisor that is at least 0.01 away \
             from zero"
        );
        assert!(divisor(f64::NAN, minimum).is_err());
        let none = FormulaLimits {
            max_constant: 0,
            ..limits
        };
        assert!(divisor(1.0e300, minimum_divisor(&none)).is_err());
    }
}
