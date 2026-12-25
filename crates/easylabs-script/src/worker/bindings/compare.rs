//! The comparison operators where a tensor takes part.
//!
//! A tensor holds many values, so it has no single truth value: `x > 0` could mean "every
//! value", "some value" or a mask of the values. Without these functions the script
//! language would answer a comparison of a tensor with a number by `false`, which looks
//! like a decision. So every comparison operator with a tensor on either side is refused
//! with the ways to say what is meant; only the check for nothing, `x == ()` and
//! `x != ()`, keeps its answer, because a missing state is `()`.
//!
//! `max` and `min` of a tensor and a number are refused as well: for two numbers they give
//! the larger or smaller one, so `max(x, 1)` must not mean something else for a tensor.

use crate::error::Fault;
use crate::protocol::Halt;
use crate::value::ScriptTensor;
use crate::worker::link::{Stop, describe, placed, stop};
use rhai::{Dynamic, Engine, NativeCallContext};

/// The comparison operators of the script language.
const OPERATORS: [&str; 6] = ["==", "!=", "<", ">", "<=", ">="];

pub(super) fn register(engine: &mut Engine) {
    extremes(engine);
    for operator in OPERATORS {
        engine.register_fn(
            operator,
            move |context: NativeCallContext, left: ScriptTensor, right: Dynamic| {
                let left = Dynamic::from(left);
                placed(compared(operator, &left, &right), context.call_position())
            },
        );
        engine.register_fn(
            operator,
            move |context: NativeCallContext, left: Dynamic, right: ScriptTensor| {
                let right = Dynamic::from(right);
                placed(compared(operator, &left, &right), context.call_position())
            },
        );
        engine.register_fn(
            operator,
            move |context: NativeCallContext, left: ScriptTensor, right: ScriptTensor| {
                let (left, right) = (Dynamic::from(left), Dynamic::from(right));
                placed(compared(operator, &left, &right), context.call_position())
            },
        );
    }
}

/// The answer to `left operator right` where one side is a tensor: whether a tensor is
/// nothing, or the refusal.
fn compared(operator: &str, left: &Dynamic, right: &Dynamic) -> Result<bool, Stop> {
    let nothing = left.is_unit() || right.is_unit();
    match operator {
        "==" if nothing => Ok(false),
        "!=" if nothing => Ok(true),
        _ => Err(stop(Halt::new(
            Fault::Ambiguous,
            format!(
                "`{operator}` was used with {} and {}, but a tensor holds many values and has \
                 no single truth value",
                describe(left),
                describe(right)
            ),
            "for a tensor with one value compare its number, as in `item(x) > 0.0`; for a mask \
             of the values use `greater(a, b)` or `equal(a, b)` (`a < b` is `greater(b, a)`) \
             and pick values with `choose(mask, when_true, when_false)`; only `x == ()` and \
             `x != ()`, the check for nothing, work on a tensor",
        ))),
    }
}

/// `max` and `min` with a tensor and another value, and `min` of a tensor.
fn extremes(engine: &mut Engine) {
    for name in ["max", "min"] {
        engine.register_fn(
            name,
            move |context: NativeCallContext, left: ScriptTensor, right: Dynamic| {
                let left = Dynamic::from(left);
                placed(extreme::<()>(name, &left, &right), context.call_position())
            },
        );
        engine.register_fn(
            name,
            move |context: NativeCallContext, left: Dynamic, right: ScriptTensor| {
                let right = Dynamic::from(right);
                placed(extreme::<()>(name, &left, &right), context.call_position())
            },
        );
    }
    engine.register_fn("min", |context: NativeCallContext, _: ScriptTensor| {
        placed(
            Err::<(), _>(stop(Halt::new(
                Fault::Ambiguous,
                "`min` of a tensor is not given, because `min(a, b)` is the smaller of two numbers",
                SMALLER,
            ))),
            context.call_position(),
        )
    });
}

/// How to say what `min` means for a tensor.
const SMALLER: &str = "the smaller of matching values is `minimum(a, b)`; the smallest value \
     of a tensor is `-max(-x)`, along an axis `-max_axis(-x, axis)`";

/// The refusal of `max` or `min` with a tensor and `left` or `right`.
fn extreme<T>(name: &str, left: &Dynamic, right: &Dynamic) -> Result<T, Stop> {
    let hint = if name == "max" {
        "the larger of matching values is `maximum(a, b)`; the largest value along an axis is \
         `max_axis(x, axis)`, of the whole tensor `max(x)`"
    } else {
        SMALLER
    };
    Err(stop(Halt::new(
        Fault::Ambiguous,
        format!(
            "`{name}` was given {} and {}: for two numbers it is the {} of them, which is not \
             what it would compute for a tensor",
            describe(left),
            describe(right),
            if name == "max" { "larger" } else { "smaller" }
        ),
        hint,
    )))
}
