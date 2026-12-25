//! The helper functions a converted script defines, written so that they compute exactly
//! what `easylabs-formula` computes for plain numbers.
//!
//! Rhai compares floating-point numbers with a relative tolerance (`1.0 + 1e-16 > 1.0` is
//! false there), so the helpers never compare two numbers with `<`, `>` or `==`. They ask
//! for the sign of a difference instead: for two finite `f64` numbers, the rounded
//! difference has the sign of the exact one and is zero only if both are equal. `sign` and
//! `is_nan` are exact, and so are `abs`, the arithmetic and the functions of Rhai's math
//! package, which call the same functions of the Rust standard library as the formula.

use easylabs_ir::FormulaLimits;

/// The smallest `f64` whose conversion to `f32` is infinite: halfway between the largest
/// `f32` and 2^128, which rounds up to 2^128. Everything below it in size becomes a finite
/// `f32`, the test of `easylabs-formula` (`(value as f32).is_finite()`).
pub(super) fn f32_overflow() -> f64 {
    2f64.powi(128) - 2f64.powi(103)
}

/// The smallest size from which on a `f64` rounds to a normal `f32`: halfway between the
/// largest number below the normal range of `f32` and the smallest normal one, a tie that
/// rounds to the even, normal one. Below it, the conversion of `easylabs-formula` keeps
/// only numbers an `f32` holds exactly, the multiples of `2^-149`.
pub(super) fn f32_normal_edge() -> f64 {
    2f64.powi(-126) - 2f64.powi(-150)
}

/// The words of `easylabs-formula` for a number an `f32` would change by more than a
/// rounding.
const TOO_CLOSE_TO_ZERO: &str = "this part of the formula gives a number too close to zero for \
     an f32, which would lose digits or become 0";

/// The largest step count `easylabs-formula` computes with: 2^53, up to which `f64` holds
/// every whole number.
const LARGEST_STEP_COUNT: u64 = 1 << 53;

/// The words of `easylabs-formula` for a part that is not 0 in exact arithmetic but falls
/// below the smallest normal `f64`.
const UNDERFLOW: &str = "this part of the formula is not 0, but below the smallest normal f64 \
     number, too small to compute with; it would give 0, or a number with few of its digits, \
     and carry that on";

/// The words of `easylabs-formula` for a step count it reads beyond [`LARGEST_STEP_COUNT`].
const STEP_NOT_EXACT: &str = "the largest step count a formula holds exactly; it refuses a \
     larger one rather than compute with a count that is not exact";

/// A number as a float literal of Rhai that reads back as the same `f64`.
pub(super) fn literal(value: f64) -> String {
    let text = format!("{value:?}");
    match text.split_once('e') {
        Some((mantissa, exponent)) if !mantissa.contains('.') => format!("{mantissa}.0e{exponent}"),
        _ if text.contains(['.', 'e']) => text,
        _ => format!("{text}.0"),
    }
}

/// A helper and the helpers it calls.
pub(super) struct Helper {
    pub name: &'static str,
    pub needs: &'static [&'static str],
    text: String,
}

impl Helper {
    /// The definition of the helper.
    pub fn text(&self) -> &str {
        &self.text
    }
}

/// Every helper, in the order they are written, for the limits of a project; `None` if
/// the limits allow no divisor at all, so that no script can follow them.
pub(super) fn helpers(limits: &FormulaLimits) -> Option<Vec<Helper>> {
    let largest = f64::from(limits.max_constant);
    let minimum = 1.0 / largest;
    if !minimum.is_finite() {
        return None;
    }
    let overflow = literal(f32_overflow());
    let divisor = literal(minimum);
    let largest_literal = literal(largest);
    let helper = |name, needs, text: String| Helper { name, needs, text };
    Some(vec![
        helper(
            "formula_number",
            &[],
            format!(
                "// A part of the formula has to be a finite number of f32.\n\
                 fn formula_number(value, at) {{\n    \
                 if is_nan(value) || sign(abs(value) - {overflow}) >= 0 {{\n        \
                 throw `the formula at ${{at}}: this part of the formula gives a value that \
                 is not a finite number`;\n    }}\n    value\n}}\n"
            ),
        ),
        helper(
            "formula_kept",
            &[],
            format!(
                "// A part whose exact result is not 0 has to stay at or above the smallest \
                 normal f64,\n\
                 // as the formula requires of exp, sigmoid, a square, a product and a quotient.\n\
                 fn formula_kept(value, exact_is_zero, at) {{\n    \
                 let lost = if sign(value) == 0 {{ !exact_is_zero }} else {{ \
                 sign(abs(value) - {smallest}) < 0 }};\n    \
                 if lost {{\n        \
                 throw `the formula at ${{at}}: {underflow}`;\n    }}\n    value\n}}\n",
                smallest = literal(f64::MIN_POSITIVE),
                underflow = UNDERFLOW,
            ),
        ),
        helper(
            "formula_divisor",
            &[],
            format!(
                "// A divisor has to be at least {minimum} away from zero.\n\
                 fn formula_divisor(value, at) {{\n    \
                 if is_nan(value) || sign(abs(value) - {divisor}) < 0 {{\n        \
                 throw `the formula at ${{at}}: the divisor is ${{value}}; this project needs \
                 a divisor that is at least {minimum} away from zero`;\n    }}\n    value\n}}\n"
            ),
        ),
        helper(
            "formula_divide",
            &["formula_number", "formula_divisor"],
            "// A division of two numbers, as the formula divides.\n\
             fn formula_divide(left, right, at) {\n    \
             formula_number(left / formula_divisor(right, at), at)\n}\n"
                .to_owned(),
        ),
        helper(
            "formula_parameter",
            &[],
            format!(
                "// A parameter is at most {largest} away from zero.\n\
                 fn formula_parameter(value, name) {{\n    \
                 if !is_nan(value) && sign(abs(value) - {largest_literal}) > 0 {{\n        \
                 throw `the parameter \"${{name}}\" is ${{value}}, outside the range from \
                 -{largest} to {largest} that this project allows`;\n    }}\n    value\n}}\n"
            ),
        ),
        helper(
            "formula_single",
            &["formula_number"],
            format!(
                "// A number that meets a tensor or leaves as the learning rate becomes an f32, \
                 which has to\n\
                 // hold it exactly or round it to a normal number.\n\
                 fn formula_single(value, at) {{\n    \
                 let value = formula_number(value, at);\n    \
                 if sign(abs(value) - {normal}) < 0 {{\n        \
                 let units = abs(value) * {units};\n        \
                 if sign(units - floor(units)) != 0 {{\n            \
                 throw `the formula at ${{at}}: {too_close}`;\n        }}\n    }}\n    \
                 value\n}}\n",
                normal = literal(f32_normal_edge()),
                units = literal(2f64.powi(149)),
                too_close = TOO_CLOSE_TO_ZERO,
            ),
        ),
        helper(
            "formula_step",
            &[],
            format!(
                "// A step count as the formula computes with it. The script host passes every \
                 count up to\n\
                 // 9223372036854775807 exactly and refuses larger ones, as the formula does; \
                 the formula\n\
                 // also refuses a count it reads beyond {largest}, where f64 no longer holds \
                 every whole number.\n\
                 fn formula_step(count, name) {{\n    \
                 if count > {largest} {{\n        \
                 throw \"`\" + name + \"` is \" + count + \", more than {largest} (2^53), {not_exact}\";\n    \
                 }}\n    count.to_float()\n}}\n",
                largest = LARGEST_STEP_COUNT,
                not_exact = STEP_NOT_EXACT,
            ),
        ),
        helper(
            "formula_min",
            &[],
            "// The smaller of two numbers; of a number and NaN, the number.\n\
             fn formula_min(a, b) {\n    \
             if is_nan(a) { b } else if is_nan(b) { a } else if sign(a - b) < 0 { a } else { b }\n}\n"
                .to_owned(),
        ),
        helper(
            "formula_max",
            &[],
            "// The larger of two numbers; of a number and NaN, the number.\n\
             fn formula_max(a, b) {\n    \
             if is_nan(a) { b } else if is_nan(b) { a } else if sign(a - b) > 0 { a } else { b }\n}\n"
                .to_owned(),
        ),
        helper(
            "formula_relu",
            &[],
            "// The number if it is above zero, else zero.\n\
             fn formula_relu(value) {\n    \
             if is_nan(value) { 0.0 } else if sign(value) > 0 { value } else { 0.0 }\n}\n"
                .to_owned(),
        ),
        helper(
            "formula_sigmoid",
            &[],
            "// 1 / (1 + e^-value).\n\
             fn formula_sigmoid(value) {\n    1.0 / (1.0 + exp(-value))\n}\n"
                .to_owned(),
        ),
        helper(
            "formula_pick",
            &[],
            "// At every position the one value along the last axis whose number the target holds.\n\
             fn formula_pick(values, target) {\n    \
             let places = shape(target);\n    places.push(1);\n    \
             gather(values, -1, reshape(target, places))\n}\n"
                .to_owned(),
        ),
    ])
}

#[cfg(test)]
mod tests {
    use super::{f32_overflow, literal};

    #[test]
    fn literals_read_back_as_the_same_number() {
        for (value, text) in [
            (2.0, "2.0"),
            (0.5, "0.5"),
            (1.5e-8, "1.5e-8"),
            (1e-7, "1.0e-7"),
            (1e20, "1.0e20"),
            (123.25, "123.25"),
        ] {
            assert_eq!(literal(value), text);
            assert_eq!(literal(value).parse::<f64>(), Ok(value));
        }
    }

    #[test]
    fn the_overflow_bound_is_the_first_number_that_is_infinite_as_f32() {
        let bound = f32_overflow();
        assert!((bound as f32).is_infinite());
        let below = f64::from_bits(bound.to_bits() - 1);
        assert_eq!(below as f32, f32::MAX);
        assert_eq!(literal(bound).parse::<f64>(), Ok(bound));
    }
}
