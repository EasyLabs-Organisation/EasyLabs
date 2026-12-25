//! Writes a formula as a Rhai script that computes each part as `easylabs-formula` does.
//!
//! `easylabs-formula` works in two passes, and the script follows them:
//!
//! 1. When a block is built, every part made of numbers and parameters alone is computed
//!    and checked in the order of the parts, and so is every divisor made of them. A
//!    parameter is checked against the largest number the project allows before that.
//! 2. At every call, the parts are computed in order: plain numbers in `f64` with the same
//!    checks, tensors through the tensor operations, and a number that meets a tensor is
//!    checked once more before it becomes one: it has to become an `f32` without changing
//!    by more than a rounding.
//!
//! The script does both at every call, the first pass first. Every part of an operation
//! gets a variable of its own, named after its place in the list of parts, so the order of
//! the operations is the order of the formula and no name of the formula ever becomes a
//! name of the script. A refused part throws the line and column of the formula.

use super::helpers::{Helper, literal};
use super::reader::{Formula, Part, Place};
use easylabs_api::BlockKind;
use std::collections::BTreeSet;

/// What is known about one part while the script is written.
struct Value {
    /// How the script names the value: a literal, an input, a parameter or a variable.
    name: String,
    /// Whether it is a tensor.
    tensor: bool,
    /// Whether it has one number per element of an input.
    per_element: bool,
    /// Whether it is made of numbers and parameters alone.
    known: bool,
}

/// The text `line L, column C` of a place, as a Rhai string.
fn quoted(place: Place) -> String {
    format!("\"line {}, column {}\"", place.line, place.column)
}

/// The statements of both passes and the helpers they use.
pub(super) struct Body {
    /// The statements of the first pass: what a formula checks when its block is built.
    pub first: Vec<String>,
    /// The statements of the second pass: what a formula computes at every call.
    pub second: Vec<String>,
    /// The result.
    pub result: String,
    /// Whether the result is a tensor.
    pub tensor: bool,
    /// Whether the result has one number per element of an input.
    pub per_element: bool,
    /// The helpers used.
    pub helpers: BTreeSet<&'static str>,
}

/// The computation of a part of plain numbers, with the check of the formula.
fn number_part(
    part: &Part,
    values: &[Value],
    at: &str,
    helpers: &mut BTreeSet<&'static str>,
) -> Result<String, String> {
    let get = |index: &usize| {
        values
            .get(*index)
            .map(|value| value.name.clone())
            .ok_or_else(|| "a part uses a later part".to_owned())
    };
    let mut use_helper = |name: &'static str| {
        helpers.insert(name);
    };
    use_helper("formula_number");
    use_helper("formula_kept");
    // Every part has to stay at or above the smallest normal `f64` unless it is 0, and is 0
    // only where its exact result is, as `easylabs-formula` decides it: only exp, sigmoid,
    // a square, a product and a quotient can round a result that is not 0 to 0.
    let mut exact_is_zero = "true".to_owned();
    let inner = match part {
        Part::Negate(a) => format!("-{}", get(a)?),
        Part::Function(function, a) => {
            let a = get(a)?;
            match *function {
                "relu" => {
                    use_helper("formula_relu");
                    format!("formula_relu({a})")
                }
                "sigmoid" => {
                    exact_is_zero = "false".to_owned();
                    use_helper("formula_sigmoid");
                    format!("formula_sigmoid({a})")
                }
                "square" => {
                    exact_is_zero = format!("sign({a}) == 0");
                    format!("{a} * {a}")
                }
                "log" => format!("ln({a})"),
                "exp" => {
                    exact_is_zero = "false".to_owned();
                    format!("exp({a})")
                }
                "tanh" | "abs" | "sqrt" => format!("{function}({a})"),
                other => return Err(format!("the function \"{other}\" is not known")),
            }
        }
        Part::Binary('/', a, b) => {
            use_helper("formula_divide");
            let (a, b) = (get(a)?, get(b)?);
            return Ok(format!(
                "formula_kept(formula_divide({a}, {b}, {at}), sign({a}) == 0, {at})"
            ));
        }
        Part::Binary(operator @ ('+' | '-' | '*'), a, b) => {
            let (a, b) = (get(a)?, get(b)?);
            if *operator == '*' {
                exact_is_zero = format!("sign({a}) == 0 || sign({b}) == 0");
            }
            format!("{a} {operator} {b}")
        }
        Part::Pair(function @ ("min" | "max"), a, b) => {
            let helper = if *function == "min" {
                "formula_min"
            } else {
                "formula_max"
            };
            use_helper(helper);
            format!("{helper}({}, {})", get(a)?, get(b)?)
        }
        other => return Err(format!("the part {other:?} is not an operation on numbers")),
    };
    Ok(format!(
        "formula_kept(formula_number({inner}, {at}), {exact_is_zero}, {at})"
    ))
}

/// The computation of a part that involves a tensor; a number that meets a tensor is
/// checked first, as the formula does.
fn tensor_part(
    part: &Part,
    values: &[Value],
    at: &str,
    helpers: &mut BTreeSet<&'static str>,
) -> Result<String, String> {
    let get = |index: &usize| {
        values
            .get(*index)
            .ok_or_else(|| "a part uses a later part".to_owned())
    };
    let mut operand = |value: &Value| {
        if value.tensor {
            value.name.clone()
        } else {
            helpers.insert("formula_single");
            format!("formula_single({}, {at})", value.name)
        }
    };
    Ok(match part {
        Part::Negate(a) => format!("-{}", get(a)?.name),
        Part::Function(function, a) => format!("{function}({})", get(a)?.name),
        Part::Fold(function, a) => format!("{function}({})", get(a)?.name),
        Part::Binary(operator @ ('+' | '-' | '*' | '/'), a, b) => {
            let (a, b) = (get(a)?, get(b)?);
            let left = operand(a);
            format!("{left} {operator} {}", operand(b))
        }
        Part::Pair(function @ ("min" | "max"), a, b) => {
            let (a, b) = (get(a)?, get(b)?);
            let name = if *function == "min" {
                "minimum"
            } else {
                "maximum"
            };
            let left = operand(a);
            format!("{name}({left}, {})", operand(b))
        }
        Part::LogSoftmax(a) => format!("log_softmax({}, -1)", get(a)?.name),
        Part::Pick(a, target) => {
            helpers.insert("formula_pick");
            format!("formula_pick({}, {})", get(a)?.name, get(target)?.name)
        }
        other => return Err(format!("the part {other:?} cannot meet a tensor")),
    })
}

/// The operands of a part.
fn operands(part: &Part) -> Vec<usize> {
    match part {
        Part::Number(_) | Part::Input(_) | Part::Param(_) => Vec::new(),
        Part::Negate(a) | Part::Function(_, a) | Part::Fold(_, a) | Part::LogSoftmax(a) => vec![*a],
        Part::Binary(_, a, b) | Part::Pair(_, a, b) | Part::Pick(a, b) => vec![*a, *b],
    }
}

/// The two passes of `formula`, see the documentation of this module.
pub(super) fn body(formula: &Formula) -> Result<Body, String> {
    let mut values: Vec<Value> = Vec::with_capacity(formula.parts.len());
    let mut first = Vec::new();
    let mut second = Vec::new();
    let mut helpers = BTreeSet::new();
    for (index, (part, place)) in formula.parts.iter().enumerate() {
        let at = quoted(*place);
        let inputs: Vec<&Value> = operands(part)
            .iter()
            .map(|operand| values.get(*operand).ok_or("a part uses a later part"))
            .collect::<Result<_, _>>()?;
        let tensor = inputs.iter().any(|value| value.tensor);
        let per_element = inputs.iter().any(|value| value.per_element);
        let known = inputs.iter().all(|value| value.known);
        let variable = format!("v{index}");
        let value = match part {
            Part::Number(number) => Value {
                name: literal(*number),
                tensor: false,
                per_element: false,
                known: true,
            },
            Part::Input(name) => {
                let is_tensor = !matches!(*name, "step" | "total_steps");
                Value {
                    name: (*name).to_owned(),
                    tensor: is_tensor,
                    per_element: is_tensor,
                    known: false,
                }
            }
            Part::Param(index) => Value {
                name: format!("p{index}"),
                tensor: false,
                per_element: false,
                known: true,
            },
            Part::Fold(_, a) if !tensor => Value {
                name: inputs
                    .first()
                    .map(|value| value.name.clone())
                    .unwrap_or_default(),
                tensor: false,
                per_element: false,
                known: values.get(*a).is_some_and(|value| value.known),
            },
            _ => {
                if let (Part::Binary('/', _, b), false) = (part, known)
                    && let Some(divisor) = values.get(*b).filter(|value| value.known)
                {
                    helpers.insert("formula_divisor");
                    first.push(format!("formula_divisor({}, {at});", divisor.name));
                }
                let text = if tensor {
                    tensor_part(part, &values, &at, &mut helpers)?
                } else {
                    number_part(part, &values, &at, &mut helpers)?
                };
                let statement = format!("let {variable} = {text};");
                if known { &mut first } else { &mut second }.push(statement);
                Value {
                    name: variable,
                    tensor,
                    per_element: per_element && !matches!(part, Part::Fold(..)),
                    known,
                }
            }
        };
        values.push(value);
    }
    let result = values.pop().ok_or("the formula has no expression")?;
    Ok(Body {
        first,
        second,
        result: result.name,
        tensor: result.tensor,
        per_element: result.per_element,
        helpers,
    })
}

/// The helpers in `used` and those they need, in the order of `all`.
pub(super) fn needed<'a>(all: &'a [Helper], used: &BTreeSet<&'static str>) -> Vec<&'a Helper> {
    let mut wanted: BTreeSet<&'static str> = used.clone();
    for helper in all {
        if wanted.contains(helper.name) {
            wanted.extend(helper.needs.iter().copied());
        }
    }
    all.iter()
        .filter(|helper| wanted.contains(helper.name))
        .collect()
}

/// Whether the formula reads the input `name`.
pub(super) fn uses(formula: &Formula, name: &str) -> bool {
    formula
        .parts
        .iter()
        .any(|(part, _)| matches!(part, Part::Input(input) if *input == name))
}

/// Whether the formula reads the target as numbers of answers, with `pick`.
pub(super) fn picks(formula: &Formula) -> bool {
    formula
        .parts
        .iter()
        .any(|(part, _)| matches!(part, Part::Pick(..)))
}

/// The kinds of block a formula can describe and the function each one defines.
pub(super) fn entry(kind: BlockKind) -> Result<&'static str, String> {
    match kind {
        BlockKind::Layer => Ok("forward"),
        BlockKind::Loss => Ok("loss"),
        BlockKind::Metric => Ok("measure"),
        BlockKind::Schedule => Ok("learning_rate"),
        other => Err(format!(
            "a formula cannot describe a block of the kind \"{other}\""
        )),
    }
}
