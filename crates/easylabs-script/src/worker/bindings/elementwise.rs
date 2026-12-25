//! Host functions that work value by value: arithmetic, activations, comparisons.

use super::make::dtype_from_name;
use super::{Made, host_fn};
use crate::error::Fault;
use crate::exact;
use crate::protocol::{Halt, Reply, Request};
use crate::value::ScriptTensor;
use crate::worker::link::{Link, number, stop, unexpected_reply};
use easylabs_api::{Binary, Comparison, Unary};
use easylabs_ir::DType;
use rhai::{Dynamic, Engine, ImmutableString};
use std::cmp::Ordering;
use std::rc::Rc;

pub(super) fn register(engine: &mut Engine, link: &Rc<Link>) {
    unary(engine, link);
    binary(engine, link);
    operators(engine, link);
    host_fn! { engine, link, "scale", |x: ScriptTensor, factor: Dynamic| -> Made {
        let factor = number(&factor, "scale", "a number as its second value")?;
        let factor = link.tensor(Request::Scalar(factor))?;
        link.tensor(Request::Binary(Binary::Multiply, x.0, factor.0))
    }}
    host_fn! { engine, link, "square", |x: ScriptTensor| -> Made {
        link.tensor(Request::Binary(Binary::Multiply, x.0, x.0))
    }}
    host_fn! { engine, link, "greater", |a: Dynamic, b: Dynamic| -> Made {
        compare(&link, Comparison::Greater, a, b)
    }}
    host_fn! { engine, link, "equal", |a: Dynamic, b: Dynamic| -> Made {
        compare(&link, Comparison::Equal, a, b)
    }}
    host_fn! { engine, link, "choose", |condition: ScriptTensor, yes: Dynamic, no: Dynamic| -> Made {
        let (yes, no) = (link.operand(yes, "choose")?, link.operand(no, "choose")?);
        link.tensor(Request::Where(condition.0, yes, no))
    }}
    host_fn! { engine, link, "cast", |x: ScriptTensor, dtype: ImmutableString| -> Made {
        let Some(dtype) = dtype_from_name(&dtype) else {
            return Err(stop(Halt::new(
                Fault::WrongArguments,
                format!("`cast` does not know the element type \"{dtype}\""),
                "the element types are \"f32\", \"i64\" and \"bool\"",
            )));
        };
        link.tensor(Request::Cast(x.0, dtype))
    }}
}

/// The mask of `a comparison b`. A number next to a tensor becomes the `f32` that a tensor
/// makes of it. Two numbers are compared as they are, exactly, as the operators of the
/// script language compare them: both would be rounded to `f32` on their own, and two
/// different numbers such as 16777216.0 and 16777217.0 would become equal. Each number is
/// still checked as an `f32` first, so a number a tensor cannot take is refused as before.
fn compare(link: &Link, comparison: Comparison, a: Dynamic, b: Dynamic) -> Made {
    let function = comparison.name();
    if a.is::<ScriptTensor>() || b.is::<ScriptTensor>() {
        let (a, b) = (link.operand(a, function)?, link.operand(b, function)?);
        return link.tensor(Request::Compare(comparison, a, b));
    }
    let needed = "a tensor or a number";
    number(&a, function, needed)?;
    number(&b, function, needed)?;
    let ordering = exact_order(&a, &b);
    let holds = match comparison {
        Comparison::Greater => ordering == Some(Ordering::Greater),
        Comparison::Equal => ordering == Some(Ordering::Equal),
    };
    // The answer is decided; the tensor operations make the mask of it, from two numbers
    // that compare the same way, so it has the type and shape it always had.
    let left = match (comparison, holds) {
        (Comparison::Greater, true) | (Comparison::Equal, false) => 1.0,
        (Comparison::Greater, false) | (Comparison::Equal, true) => 0.0,
    };
    let left = link.tensor(Request::Scalar(left))?;
    let right = link.tensor(Request::Scalar(0.0))?;
    link.tensor(Request::Compare(comparison, left.0, right.0))
}

/// How two numbers of the script language compare, exactly; `None` if one is not a
/// number. Both have passed [`number`], so each is a whole number or one with a point.
fn exact_order(a: &Dynamic, b: &Dynamic) -> Option<Ordering> {
    match (a.as_int(), b.as_int()) {
        (Ok(a), Ok(b)) => Some(a.cmp(&b)),
        (Ok(a), Err(_)) => exact::compare_int_float(a, b.as_float().ok()?),
        (Err(_), Ok(b)) => exact::compare_int_float(b, a.as_float().ok()?).map(Ordering::reverse),
        (Err(_), Err(_)) => a.as_float().ok()?.partial_cmp(&b.as_float().ok()?),
    }
}

/// Registers `name` as a function of one tensor.
macro_rules! one {
    ($engine:ident, $link:ident, $name:literal, $operation:expr) => {
        host_fn! { $engine, $link, $name, |x: ScriptTensor| -> Made {
            $link.tensor(Request::Unary($operation, x.0))
        }}
    };
}

fn unary(engine: &mut Engine, link: &Rc<Link>) {
    one!(engine, link, "neg", Unary::Neg);
    one!(engine, link, "-", Unary::Neg);
    one!(engine, link, "abs", Unary::Abs);
    one!(engine, link, "exp", Unary::Exp);
    one!(engine, link, "log", Unary::Log);
    one!(engine, link, "sqrt", Unary::Sqrt);
    one!(engine, link, "tanh", Unary::Tanh);
    host_fn! { engine, link, "sigmoid", |x: ScriptTensor| -> Made {
        sigmoid(&link, x)
    }}
    one!(engine, link, "relu", Unary::Relu);
    one!(engine, link, "gelu", Unary::Gelu);
}

/// Below this value the sigmoid is computed as `exp(x)`.
const SIGMOID_TAIL: f64 = -80.0;

/// A value below [`SIGMOID_TAIL`], where the sigmoid of the tensor operations is not used.
const BELOW_THE_TAIL: f64 = -81.0;

/// The sigmoid of every value of `x`.
///
/// The tensor operations compute 1 / (1 + exp(-x)), and exp(-x) is infinite below about
/// -88.7, where the true value is still above the smallest `f32` (down to about -103.3):
/// the sigmoid of -90 would be 0 instead of about 8.2e-40. Below -80, exp(x) is less than
/// 2e-35, so 1 + exp(x) is 1 in `f32` and exp(x) is exp(x) / (1 + exp(x)) to the last
/// step. From -80 on, the value is the sigmoid of the tensor operations, bit for bit.
///
/// Each side is computed from the values clamped to its own range, so that no infinite
/// value, and no derivative of one, comes from the side that is not taken. Without a
/// tensor of `f32` the tensor operations are asked as before, so that they refuse it.
fn sigmoid(link: &Link, x: ScriptTensor) -> Made {
    let x = x.0;
    match link.ask(Request::DType(x))? {
        Reply::DType(DType::F32) => {}
        Reply::DType(_) => return link.tensor(Request::Unary(Unary::Sigmoid, x)),
        other => return Err(unexpected_reply(&other)),
    }
    let tail = link.tensor(Request::Scalar(SIGMOID_TAIL))?.0;
    let below = link.tensor(Request::Scalar(BELOW_THE_TAIL))?.0;
    let in_tail = link
        .tensor(Request::Compare(Comparison::Greater, tail, x))?
        .0;
    let clamped = link.tensor(Request::Binary(Binary::Minimum, x, tail))?.0;
    let small = link.tensor(Request::Unary(Unary::Exp, clamped))?.0;
    let clamped = link.tensor(Request::Binary(Binary::Maximum, x, below))?.0;
    let usual = link.tensor(Request::Unary(Unary::Sigmoid, clamped))?.0;
    link.tensor(Request::Where(in_tail, small, usual))
}

/// Registers `name` as a function of two tensors or numbers.
macro_rules! two {
    ($engine:ident, $link:ident, $name:literal, $operation:expr) => {
        host_fn! { $engine, $link, $name, |a: Dynamic, b: Dynamic| -> Made {
            let (a, b) = ($link.operand(a, $name)?, $link.operand(b, $name)?);
            $link.tensor(Request::Binary($operation, a, b))
        }}
    };
}

fn binary(engine: &mut Engine, link: &Rc<Link>) {
    two!(engine, link, "add", Binary::Add);
    two!(engine, link, "sub", Binary::Subtract);
    two!(engine, link, "mul", Binary::Multiply);
    two!(engine, link, "div", Binary::Divide);
    two!(engine, link, "minimum", Binary::Minimum);
    two!(engine, link, "maximum", Binary::Maximum);
}

/// Registers the operator `name` for a tensor on the left, on the right and on both sides;
/// the other side may be a number.
macro_rules! operator {
    ($engine:ident, $link:ident, $name:literal, $operation:expr) => {
        host_fn! { $engine, $link, $name, |a: ScriptTensor, b: ScriptTensor| -> Made {
            $link.tensor(Request::Binary($operation, a.0, b.0))
        }}
        host_fn! { $engine, $link, $name, |a: ScriptTensor, b: Dynamic| -> Made {
            let b = $link.operand(b, $name)?;
            $link.tensor(Request::Binary($operation, a.0, b))
        }}
        host_fn! { $engine, $link, $name, |a: Dynamic, b: ScriptTensor| -> Made {
            let a = $link.operand(a, $name)?;
            $link.tensor(Request::Binary($operation, a, b.0))
        }}
    };
}

fn operators(engine: &mut Engine, link: &Rc<Link>) {
    operator!(engine, link, "+", Binary::Add);
    operator!(engine, link, "-", Binary::Subtract);
    operator!(engine, link, "*", Binary::Multiply);
    operator!(engine, link, "/", Binary::Divide);
}
