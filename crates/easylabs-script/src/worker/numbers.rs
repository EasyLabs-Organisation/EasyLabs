//! The operators and functions of the script language on plain numbers, where the
//! language's own would change a number or mean something else than for a tensor.
//! Functions registered on the engine are found before the built-in operators, so these
//! take their place.
//!
//! - Comparisons are exact. The language compares numbers with a point within a relative
//!   tolerance of `f64::EPSILON`, so `1.0 == 1.0000000000000002`, and a whole number with a
//!   number with a point after converting it, so `9007199254740993 == 9007199254740992.0`.
//! - A whole number meets a number with a point only if `f64` holds it exactly.
//! - Whole numbers divide only without remainder: a tensor divides with a fraction, so
//!   `1 / 2` would be 0 for numbers but 0.5 for a tensor.
//! - `%` of a negative value is refused: its sign follows the dividend here (`-7 % 3` is
//!   -1), the divisor in the floored convention and neither in the Euclidean one (2).
//! - `^` of whole numbers is refused: it is the bitwise exclusive or (`2 ^ 3` is 1), where a
//!   formula means a power, written `**`.
//! - `min` and `max` give "not a number" when either side is one, as `minimum` and `maximum`
//!   of tensors do; the language gave `max(NaN, 1.0) = 1` but `max(1.0, NaN) = NaN`.
//! - Every result with a point that is rounded, every comparison and every step to a whole
//!   number goes through [`Rounding`]: in a usual call it changes nothing, in a call that
//!   computes the script again it moves the result to a neighbouring number.

use crate::error::Fault;
use crate::exact;
use crate::protocol::Halt;
use crate::worker::link::{Link, Stop, placed, stop};
use crate::worker::rounding::{Rounding, exact_product, exact_quotient, exact_sum};
use rhai::{Engine, EvalAltResult, FLOAT, INT, NativeCallContext, Position};
use std::cmp::Ordering;
use std::rc::Rc;

/// Registers the exact operators and functions of numbers.
pub(crate) fn register(engine: &mut Engine, link: &Rc<Link>) {
    comparisons(engine, link);
    operators(engine, link);
    whole(engine);
    extremes(engine);
    functions(engine, link);
    steps(engine, link);
}

/// When a comparison holds for an ordering; `None` stands for "not a number".
type Holds = fn(Option<Ordering>) -> bool;

fn equal(order: Option<Ordering>) -> bool {
    order == Some(Ordering::Equal)
}

fn unequal(order: Option<Ordering>) -> bool {
    order != Some(Ordering::Equal)
}

fn less(order: Option<Ordering>) -> bool {
    order == Some(Ordering::Less)
}

fn greater(order: Option<Ordering>) -> bool {
    order == Some(Ordering::Greater)
}

fn at_most(order: Option<Ordering>) -> bool {
    matches!(order, Some(Ordering::Less | Ordering::Equal))
}

fn at_least(order: Option<Ordering>) -> bool {
    matches!(order, Some(Ordering::Greater | Ordering::Equal))
}

/// The comparison operators and when they hold.
const COMPARISONS: [(&str, Holds); 6] = [
    ("==", equal),
    ("!=", unequal),
    ("<", less),
    (">", greater),
    ("<=", at_most),
    (">=", at_least),
];

fn comparisons(engine: &mut Engine, link: &Rc<Link>) {
    for (operator, holds) in COMPARISONS {
        let own = Rc::clone(link);
        engine.register_fn(operator, move |a: FLOAT, b: FLOAT| {
            own.rounding().holds(holds(a.partial_cmp(&b)))
        });
        let own = Rc::clone(link);
        engine.register_fn(operator, move |a: INT, b: FLOAT| {
            own.rounding().holds(holds(exact::compare_int_float(a, b)))
        });
        let own = Rc::clone(link);
        engine.register_fn(operator, move |a: FLOAT, b: INT| {
            let order = exact::compare_int_float(b, a).map(Ordering::reverse);
            own.rounding().holds(holds(order))
        });
    }
}

/// An arithmetic operator on numbers with a point; `%` may refuse.
type Arithmetic = fn(&Rounding, FLOAT, FLOAT) -> Result<FLOAT, Halt>;

/// A function of two numbers as the standard library offers it.
type OfTwo = fn(FLOAT, FLOAT) -> FLOAT;

fn add(rounding: &Rounding, a: FLOAT, b: FLOAT) -> Result<FLOAT, Halt> {
    let sum = a + b;
    Ok(rounding.result(sum, || exact_sum(a, b, sum)))
}

fn subtract(rounding: &Rounding, a: FLOAT, b: FLOAT) -> Result<FLOAT, Halt> {
    let difference = a - b;
    Ok(rounding.result(difference, || exact_sum(a, -b, difference)))
}

fn multiply(rounding: &Rounding, a: FLOAT, b: FLOAT) -> Result<FLOAT, Halt> {
    let product = a * b;
    Ok(rounding.result(product, || exact_product(a, b, product)))
}

fn divide(rounding: &Rounding, a: FLOAT, b: FLOAT) -> Result<FLOAT, Halt> {
    let quotient = a / b;
    Ok(rounding.result(quotient, || exact_quotient(a, b, quotient)))
}

fn power(rounding: &Rounding, a: FLOAT, b: FLOAT) -> Result<FLOAT, Halt> {
    let a = no_lower_than(rounding, a, 0.0);
    let exact =
        || [0.0, 1.0].contains(&a) || [0.0, 1.0].contains(&b) || !(a.is_finite() && b.is_finite());
    Ok(rounding.result(a.powf(b), exact))
}

fn remainder(rounding: &Rounding, a: FLOAT, b: FLOAT) -> Result<FLOAT, Halt> {
    if a < 0.0 || b < 0.0 {
        return Err(negative_remainder(if a < 0.0 { a } else { b }));
    }
    // The remainder is exact, but it jumps where the quotient passes a whole number.
    let left = a % b;
    let times = ((a - left) / b).round();
    let kept = rounding.step(times);
    Ok(if kept == times || kept.is_nan() {
        left
    } else {
        (-kept).mul_add(b, a)
    })
}

/// `x`, held at `low` where a rounding moved it below although it was not in the call
/// before: the root of `1 - c * c` must not fail because `c * c` was moved above 1.
fn no_lower_than(rounding: &Rounding, x: FLOAT, low: FLOAT) -> FLOAT {
    if rounding.holds(x >= low) && x < low {
        low
    } else {
        x
    }
}

/// The arithmetic operators, their assigning forms and what they compute.
const ARITHMETIC: [(&str, &str, Arithmetic); 6] = [
    ("+", "+=", add),
    ("-", "-=", subtract),
    ("*", "*=", multiply),
    ("/", "/=", divide),
    ("%", "%=", remainder),
    ("**", "**=", power),
];

/// The operators on two numbers with a point, and on a whole number and one with a point:
/// the whole number is converted exactly or the operation is refused. `a op= b` for a whole
/// number `a` falls back to `a = a op b`.
fn operators(engine: &mut Engine, link: &Rc<Link>) {
    for (operator, assign, apply) in ARITHMETIC {
        let own = Rc::clone(link);
        engine.register_fn(
            operator,
            move |context: NativeCallContext, a: FLOAT, b: FLOAT| -> Result<FLOAT, Stop> {
                let result = apply(own.rounding(), a, b);
                placed(result.map_err(stop), context.call_position())
            },
        );
        let own = Rc::clone(link);
        engine.register_fn(
            operator,
            move |context: NativeCallContext, a: INT, b: FLOAT| -> Result<FLOAT, Stop> {
                let result = float_of(a, operator).and_then(|a| apply(own.rounding(), a, b));
                placed(result.map_err(stop), context.call_position())
            },
        );
        let own = Rc::clone(link);
        engine.register_fn(
            operator,
            move |context: NativeCallContext, a: FLOAT, b: INT| -> Result<FLOAT, Stop> {
                let result = float_of(b, operator).and_then(|b| apply(own.rounding(), a, b));
                placed(result.map_err(stop), context.call_position())
            },
        );
        let own = Rc::clone(link);
        engine.register_fn(
            assign,
            move |context: NativeCallContext, a: &mut FLOAT, b: FLOAT| -> Result<(), Stop> {
                let result = apply(own.rounding(), *a, b).map(|value| *a = value);
                placed(result.map_err(stop), context.call_position())
            },
        );
        let own = Rc::clone(link);
        engine.register_fn(
            assign,
            move |context: NativeCallContext, a: &mut FLOAT, b: INT| -> Result<(), Stop> {
                let result = float_of(b, operator)
                    .and_then(|b| apply(own.rounding(), *a, b))
                    .map(|value| *a = value);
                placed(result.map_err(stop), context.call_position())
            },
        );
    }
}

/// A function of one number with a point.
type OfOne = fn(FLOAT) -> FLOAT;

/// The functions of one number with a point whose results are rounded, each with an
/// operand for which the result is exact.
const FUNCTIONS: [(&str, OfOne, FLOAT); 18] = [
    ("sin", FLOAT::sin, 0.0),
    ("cos", FLOAT::cos, 0.0),
    ("tan", FLOAT::tan, 0.0),
    ("sinh", FLOAT::sinh, 0.0),
    ("cosh", FLOAT::cosh, 0.0),
    ("tanh", FLOAT::tanh, 0.0),
    ("asin", FLOAT::asin, 0.0),
    ("acos", FLOAT::acos, 1.0),
    ("atan", FLOAT::atan, 0.0),
    ("asinh", FLOAT::asinh, 0.0),
    ("acosh", FLOAT::acosh, 1.0),
    ("atanh", FLOAT::atanh, 0.0),
    ("exp", FLOAT::exp, 0.0),
    // Rhai's `log` of a single number is the logarithm to base 10; `log` of a tensor, and
    // `log` in the formula language, is the natural one. Functions registered on the engine
    // are found before those of the packages, so a number follows the tensor, and the
    // logarithm to base 10 keeps its own name.
    ("log", FLOAT::ln, 1.0),
    ("ln", FLOAT::ln, 1.0),
    ("log10", FLOAT::log10, 1.0),
    ("to_radians", FLOAT::to_radians, 0.0),
    ("to_degrees", FLOAT::to_degrees, 0.0),
];

/// The functions of numbers with a point whose results are rounded. They compute what the
/// packages of the language compute.
fn functions(engine: &mut Engine, link: &Rc<Link>) {
    for (name, function, exact_at) in FUNCTIONS {
        let own = Rc::clone(link);
        engine.register_fn(name, move |x: FLOAT| -> FLOAT {
            let rounding = own.rounding();
            // A rounding must not carry the operand out of the domain of the function.
            let x = match name {
                "asin" | "acos" => {
                    -no_lower_than(rounding, -no_lower_than(rounding, x, -1.0), -1.0)
                }
                "acosh" => no_lower_than(rounding, x, 1.0),
                _ => x,
            };
            rounding.result(function(x), || x == exact_at || !x.is_finite())
        });
    }
    let own = Rc::clone(link);
    engine.register_fn("sqrt", move |x: FLOAT| -> FLOAT {
        let x = no_lower_than(own.rounding(), x, 0.0);
        let root = x.sqrt();
        own.rounding()
            .result(root, || !x.is_finite() || root.mul_add(root, -x) == 0.0)
    });
    let of_two: [(&str, OfTwo); 3] = [
        ("log", FLOAT::log),
        ("atan", FLOAT::atan2),
        ("hypot", FLOAT::hypot),
    ];
    for (name, function) in of_two {
        let own = Rc::clone(link);
        engine.register_fn(name, move |x: FLOAT, y: FLOAT| -> FLOAT {
            own.rounding()
                .result(function(x, y), || !(x.is_finite() && y.is_finite()))
        });
    }
    let own = Rc::clone(link);
    engine.register_fn("to_float", move |whole: INT| -> FLOAT {
        own.rounding()
            .result(whole as FLOAT, || exact::int_as_f64(whole).is_some())
    });
}

/// The functions that turn a number with a point into a whole one: they jump.
fn steps(engine: &mut Engine, link: &Rc<Link>) {
    let to_whole: [(&str, OfOne); 4] = [
        ("floor", FLOAT::floor),
        ("ceiling", FLOAT::ceil),
        ("round", FLOAT::round),
        ("int", FLOAT::trunc),
    ];
    for (name, function) in to_whole {
        let own = Rc::clone(link);
        engine.register_fn(name, move |x: FLOAT| own.rounding().step(function(x)));
        let own = Rc::clone(link);
        engine.register_get(name, move |x: &mut FLOAT| own.rounding().step(function(*x)));
    }
    let own = Rc::clone(link);
    let fraction = move |x: FLOAT| {
        let whole = own.rounding().step(x.trunc());
        if whole == x.trunc() {
            x.fract()
        } else {
            x - whole
        }
    };
    let field = fraction.clone();
    engine.register_fn("fraction", fraction);
    engine.register_get("fraction", move |x: &mut FLOAT| field(*x));
    let own = Rc::clone(link);
    engine.register_fn("to_int", move |x: FLOAT| -> Result<INT, Stop> {
        let whole = own.rounding().step(x.trunc());
        if whole > INT::MAX as FLOAT || whole < INT::MIN as FLOAT {
            return Err(failed(format!("Integer overflow: to_int({x})")));
        }
        Ok(whole as INT)
    });
    let own = Rc::clone(link);
    engine.register_fn("sign", move |x: FLOAT| -> Result<INT, Stop> {
        if x.is_nan() {
            return Err(failed("Sign of NaN is undefined".to_owned()));
        }
        let sign = if x == 0.0 { 0.0 } else { x.signum() };
        Ok(own.rounding().step(sign) as INT)
    });
}

/// The error of the language for a calculation without a result.
fn failed(message: String) -> Stop {
    Box::new(EvalAltResult::ErrorArithmetic(message, Position::NONE))
}

/// `whole` as a number with a point, if it converts exactly.
fn float_of(whole: INT, operator: &str) -> Result<FLOAT, Halt> {
    exact::int_as_f64(whole).ok_or_else(|| {
        Halt::new(
            Fault::Inexact,
            format!(
                "`{operator}` combines the whole number {whole} with a number with a point, \
                 which cannot hold it exactly: it would become {:?}",
                whole as FLOAT
            ),
            "numbers with a point hold every whole number up to 9007199254740992 (2^53) \
             exactly; keep larger counts as whole numbers, or convert on purpose with \
             `to_float()`",
        )
    })
}

/// Division, remainder and `^` of two whole numbers.
fn whole(engine: &mut Engine) {
    engine.register_fn(
        "/",
        |context: NativeCallContext, a: INT, b: INT| -> Result<INT, Stop> {
            placed(quotient(a, b), context.call_position())
        },
    );
    engine.register_fn(
        "/=",
        |context: NativeCallContext, a: &mut INT, b: INT| -> Result<(), Stop> {
            placed(
                quotient(*a, b).map(|value| *a = value),
                context.call_position(),
            )
        },
    );
    engine.register_fn(
        "%",
        |context: NativeCallContext, a: INT, b: INT| -> Result<INT, Stop> {
            placed(whole_remainder(a, b), context.call_position())
        },
    );
    engine.register_fn(
        "%=",
        |context: NativeCallContext, a: &mut INT, b: INT| -> Result<(), Stop> {
            placed(
                whole_remainder(*a, b).map(|value| *a = value),
                context.call_position(),
            )
        },
    );
    engine.register_fn(
        "^",
        |context: NativeCallContext, _: INT, _: INT| -> Result<INT, Stop> {
            placed(Err(stop(caret())), context.call_position())
        },
    );
    engine.register_fn(
        "^=",
        |context: NativeCallContext, _: &mut INT, _: INT| -> Result<(), Stop> {
            placed(Err(stop(caret())), context.call_position())
        },
    );
}

/// `a / b` of whole numbers, if it leaves no remainder.
fn quotient(a: INT, b: INT) -> Result<INT, Stop> {
    let Some(left) = a.checked_rem(b) else {
        return Err(arithmetic(a, b));
    };
    if left != 0 {
        return Err(stop(Halt::new(
            Fault::Inexact,
            format!(
                "`{a} / {b}` divides whole numbers and leaves the remainder {left}, which would \
                 be dropped; a tensor divides with a fraction"
            ),
            "write a number with a point for the fraction, as in `1.0 / 2` or \
             `a.to_float() / b`; to drop the remainder on purpose, write `(a - a % b) / b`",
        )));
    }
    a.checked_div(b).ok_or_else(|| arithmetic(a, b))
}

/// `a % b` of whole numbers of at least 0.
fn whole_remainder(a: INT, b: INT) -> Result<INT, Stop> {
    if a < 0 || b < 0 {
        let negative = if a < 0 { a } else { b };
        return Err(stop(negative_remainder(negative as FLOAT)));
    }
    a.checked_rem(b).ok_or_else(|| arithmetic(a, b))
}

/// The error of the language for a division of whole numbers by zero or one that
/// overflows.
fn arithmetic(a: INT, b: INT) -> Stop {
    let what = if b == 0 {
        "Division by zero"
    } else {
        "Division overflow"
    };
    Box::new(EvalAltResult::ErrorArithmetic(
        format!("{what}: {a} / {b}"),
        Position::NONE,
    ))
}

/// The halt for `%` with a negative value.
fn negative_remainder(value: FLOAT) -> Halt {
    Halt::new(
        Fault::Ambiguous,
        format!(
            "`%` was used with the negative value {value}: the sign of a remainder differs \
             between conventions, -7 % 3 is -1 in the script language and 2 in mathematics"
        ),
        "use `%` with values of at least 0, or write the convention out: \
         `a - b * floor(a / b)` with numbers with a point has the sign of `b`",
    )
}

/// The halt for `^` of whole numbers.
fn caret() -> Halt {
    Halt::new(
        Fault::Ambiguous,
        "`^` of whole numbers is the bitwise exclusive or in the script language (2 ^ 3 is \
         1), not a power",
        "the power is written `**`, as in `2 ** 3`; `^` of true and false stays the exclusive \
         or",
    )
}

/// `min` and `max` of numbers.
fn extremes(engine: &mut Engine) {
    for (name, larger) in [("max", true), ("min", false)] {
        let pick = move |order: Ordering| (order != Ordering::Less) == larger;
        engine.register_fn(name, move |a: FLOAT, b: FLOAT| -> FLOAT {
            match a.partial_cmp(&b) {
                None => FLOAT::NAN,
                Some(order) if order == Ordering::Equal || pick(order) => a,
                Some(_) => b,
            }
        });
        engine.register_fn(
            name,
            move |context: NativeCallContext, a: INT, b: FLOAT| -> Result<FLOAT, Stop> {
                let result = match exact::compare_int_float(a, b) {
                    None => Ok(FLOAT::NAN),
                    Some(order) if order == Ordering::Equal || pick(order) => float_of(a, name),
                    Some(_) => Ok(b),
                };
                placed(result.map_err(stop), context.call_position())
            },
        );
        engine.register_fn(
            name,
            move |context: NativeCallContext, a: FLOAT, b: INT| -> Result<FLOAT, Stop> {
                let result = match exact::compare_int_float(b, a).map(Ordering::reverse) {
                    None => Ok(FLOAT::NAN),
                    Some(order) if order == Ordering::Equal || pick(order) => Ok(a),
                    Some(_) => float_of(b, name),
                };
                placed(result.map_err(stop), context.call_position())
            },
        );
    }
}
