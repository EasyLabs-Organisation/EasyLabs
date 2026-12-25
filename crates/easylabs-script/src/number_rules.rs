//! How the operators and functions of scripts treat plain numbers and tensors, as data:
//! for the help of an editor, next to [`SCRIPT_FUNCTIONS`](crate::SCRIPT_FUNCTIONS).
//!
//! Plain numbers are whole numbers (`i64`) and numbers with a point (`f64`); the values of
//! tensors are `f32`. Where an operator would mean something else for numbers than for
//! tensors, or depends on a convention, the side where it differs is refused.

/// How one group of operators or functions treats plain numbers and tensors.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NumberRule {
    /// The operators or functions the rule is about, as a script writes them.
    pub names: &'static [&'static str],
    /// What they do with plain numbers.
    pub numbers: &'static str,
    /// What they do with tensors.
    pub tensors: &'static str,
}

const fn rule(
    names: &'static [&'static str],
    numbers: &'static str,
    tensors: &'static str,
) -> NumberRule {
    NumberRule {
        names,
        numbers,
        tensors,
    }
}

/// The rules for numbers and tensors, one per group of operators or functions.
pub const NUMBER_RULES: &[NumberRule] = &[
    rule(
        &["==", "!=", "<", ">", "<=", ">="],
        "exact, also between a whole number and a number with a point: \
         `1.0 == 1.0000000000000002` and `9007199254740993 == 9007199254740992.0` are false; \
         \"not a number\" equals nothing, not even itself",
        "refused, because a tensor holds many values: `item(x) > 0.0` compares the number of \
         a tensor with one value, `greater(a, b)` and `equal(a, b)` give a mask for \
         `choose`; `x == ()` and `x != ()` check for nothing",
    ),
    rule(
        &["if", "&&", "||", "!"],
        "a number is not a truth value: `if n` is refused; write the comparison, as in \
         `if n != 0`",
        "a tensor is not a truth value either",
    ),
    rule(
        &["+", "-", "*"],
        "whole numbers stay whole and stop with an error when they overflow; with a number \
         with a point the whole number is converted, and refused where a number with a point \
         cannot hold it exactly (beyond 2^53)",
        "value by value in f32; a number becomes an f32 first, and is refused where that \
         would change it by more than rounding: a whole number an f32 does not hold exactly \
         (it holds all up to 2^24 in size, and some larger ones such as 2^25), and a number \
         that would become infinite or fall below about 1.2e-38 in size, unless an f32 holds \
         it exactly (such as 2^-149); the same holds for every function that takes a number \
         next to a tensor",
    ),
    rule(
        &["/"],
        "whole numbers divide only without remainder: `6 / 3` is 2, `1 / 2` is refused and \
         `1.0 / 2` is 0.5; a whole number divided by 0 is an error, a number with a point \
         divided by 0 an infinity",
        "value by value with a fraction: `x / 2` halves",
    ),
    rule(
        &["%"],
        "the remainder of values of at least 0, `7 % 3` is 1; a negative value is refused, \
         because `-7 % 3` is -1 in one convention and 2 in another",
        "not available",
    ),
    rule(
        &["**"],
        "the power, grouped from the right: `2 ** 3 ** 2` is 512; a minus sign belongs to the \
         number before the power is taken, so `-2 ** 2` is 4 and `-(2 ** 2)` is -4; a whole \
         number to a negative power is an error, `2.0 ** -1` is 0.5",
        "not available; `square(x)` or `x * x`",
    ),
    rule(
        &["^"],
        "refused for whole numbers, where it would be the bitwise exclusive or (`2 ^ 3` is \
         1); the power is `**`; for true and false it is the exclusive or",
        "not available",
    ),
    rule(
        &["round", "floor", "ceiling"],
        "numbers with a point; `round` goes half away from zero: `round(2.5)` is 3 and \
         `round(-2.5)` is -3",
        "not available",
    ),
    rule(
        &["min", "max"],
        "the smaller or larger of two numbers; \"not a number\" on either side gives \"not a \
         number\", as `minimum` and `maximum` do",
        "`max(x)` is the largest value and `max_axis(x, axis)` the largest along an axis; \
         `minimum` and `maximum` compare value by value; `min` and `max` of a tensor and \
         another value are refused",
    ),
    rule(
        &["log", "log10", "ln", "exp", "sqrt", "abs", "tanh"],
        "functions of numbers with a point: `log(100.0)` is the natural logarithm, as \
         `ln(100.0)`, `log10` the one to base 10 and `log(x, base)` the one to any base; a \
         whole number is written with a point, as in `log(100.0)`; `abs` also takes whole \
         numbers",
        "`log`, `exp`, `sqrt`, `abs` and `tanh` value by value, `log` natural; `log10` and \
         `ln` are for numbers only, `log(x) / log(10.0)` is the logarithm to base 10 of a \
         tensor",
    ),
];

/// Functions of the script language for numbers with a point, which a whole number does
/// not fit: `log(100)` has to be written `log(100.0)`.
pub(crate) const POINT_FUNCTIONS: &[&str] = &[
    "log", "log10", "ln", "exp", "sqrt", "tanh", "floor", "ceiling", "round", "sin", "cos", "tan",
];
