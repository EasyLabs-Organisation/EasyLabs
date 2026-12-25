//! Puts the parts of a converted script together: heading, entry function, helpers.

use super::emit::{self, Body};
use super::helpers::Helper;
use super::reader::Formula;
use easylabs_api::BlockKind;
use std::fmt::Write as _;

/// The formula as comment lines. A character that is not printable becomes `?`: a `\r`
/// ends a comment of Rhai, and what followed it would be code.
fn quoted_source(source: &str) -> String {
    let mut text = String::new();
    for line in source.split('\n') {
        let line: String = line
            .chars()
            .map(|c| {
                if c.is_control() || matches!(c, '\u{2028}' | '\u{2029}') {
                    '?'
                } else {
                    c
                }
            })
            .collect();
        let line = line.trim_end();
        if line.is_empty() {
            text.push_str("//\n");
        } else {
            let _ = writeln!(text, "//     {line}");
        }
    }
    text
}

/// The lines that read and check the parameters.
fn parameters(formula: &Formula) -> Result<String, String> {
    let mut text = String::new();
    for (index, name) in formula.params.iter().enumerate() {
        if name.is_empty() || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
            return Err(format!("the parameter name {name:?} cannot be written"));
        }
        let _ = writeln!(
            text,
            "    let p{index} = formula_parameter(setting(\"{name}\"), \"{name}\");"
        );
    }
    Ok(text)
}

/// The statements as lines of a function body.
fn lines(statements: &[String]) -> String {
    statements
        .iter()
        .map(|statement| format!("    {statement}\n"))
        .collect()
}

/// The check of the types of a formula with `pick`: without one, a script takes no target of
/// whole numbers.
const ACCEPTS_ANSWERS: &str = "
// The formula reads the target as the number of the right answer at every position.
fn accepts(pred, target) {
    let positions = pred.shape;
    if pred.dtype != \"f32\" || positions.len() == 0 {
        \"the prediction has to hold f32 values, one for every possible answer\"
    } else if target.dtype != \"i64\" {
        \"the target has to hold the number of the right answer at every position, as i64\"
    } else {
        positions.pop();
        if positions == target.shape {
            true
        } else {
            \"the target needs the shape of the prediction without its last axis\"
        }
    }
}
";

/// The script for `formula`, read from `source`, as a block of `kind`.
pub(super) fn assemble(
    source: &str,
    kind: BlockKind,
    formula: &Formula,
    all_helpers: &[Helper],
) -> Result<String, String> {
    let entry = emit::entry(kind)?;
    let mut body: Body = emit::body(formula)?;
    if !formula.params.is_empty() {
        body.helpers.insert("formula_parameter");
    }
    let params = parameters(formula)?;
    let last = formula
        .parts
        .last()
        .map(|(_, place)| format!("\"line {}, column {}\"", place.line, place.column))
        .unwrap_or_default();
    let as_tensor = |body: &mut Body| {
        if body.tensor {
            body.result.clone()
        } else {
            body.helpers.insert("formula_single");
            format!("scalar(formula_single({}, {last}))", body.result)
        }
    };
    let mut text = String::from(
        "// Made once from a formula. Changes here do not flow back into the formula.\n\
         // The formula was:\n",
    );
    text.push_str(&quoted_source(source));
    text.push_str(
        "//\n// Every part of the formula is one variable, computed in the order of the formula\n\
         // and refused where the formula refuses it, with its line and column.\n\n",
    );
    let first = lines(&body.first);
    let second = lines(&body.second);
    match kind {
        BlockKind::Layer => {
            let value = as_tensor(&mut body);
            let out = if body.tensor && body.per_element {
                value
            } else {
                format!("{value} + zeros_like(x)")
            };
            text.push_str(
                "fn infer(inputs) {\n    let x = inputs.x;\n    if x.dtype != \"f32\" {\n        \
                 throw \"the input x has to hold f32 values\";\n    }\n    #{ out: x }\n}\n\n",
            );
            let _ = write!(
                text,
                "fn {entry}(inputs, params) {{\n    let x = inputs.x;\n{params}{first}{second}    #{{ out: {out} }}\n}}\n"
            );
        }
        BlockKind::Loss | BlockKind::Metric => {
            let value = as_tensor(&mut body);
            let _ = write!(
                text,
                "fn {entry}(pred, target) {{\n{params}{first}{second}    {value}\n}}\n"
            );
            if !emit::uses(formula, "target") {
                text.push_str(
                    "\n// The formula does not use the target, so only the prediction is checked.\n\
                     fn accepts(pred, target) {\n    if pred.dtype == \"f32\" { true } else { \
                     \"the prediction has to hold f32 values\" }\n}\n",
                );
            }
            if emit::picks(formula) {
                text.push_str(ACCEPTS_ANSWERS);
            }
        }
        _ => {
            if body.tensor {
                return Err("a schedule computes a number, not a tensor".to_owned());
            }
            let mut counts = String::new();
            for name in ["step", "total_steps"] {
                if emit::uses(formula, name) {
                    body.helpers.insert("formula_step");
                    let _ = writeln!(counts, "    let {name} = formula_step({name}, \"{name}\");");
                }
            }
            body.helpers.insert("formula_single");
            let _ = write!(
                text,
                "fn {entry}(step, total_steps) {{\n{params}{first}{counts}{second}    \
                 formula_single({}, {last})\n}}\n",
                body.result
            );
        }
    }
    for helper in emit::needed(all_helpers, &body.helpers) {
        text.push('\n');
        text.push_str(helper.text());
    }
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::{parameters, quoted_source};
    use crate::convert::reader::read;

    #[test]
    fn a_parameter_becomes_a_variable_by_its_place_never_by_its_name() {
        let formula =
            read("param let = 2\nparam p_let = 3\nparam p0 = 4\nlet + p_let + p0").unwrap();
        assert_eq!(
            parameters(&formula).unwrap(),
            "    let p0 = formula_parameter(setting(\"let\"), \"let\");\n    \
             let p1 = formula_parameter(setting(\"p_let\"), \"p_let\");\n    \
             let p2 = formula_parameter(setting(\"p0\"), \"p0\");\n"
        );
    }

    #[test]
    fn a_comment_keeps_no_character_that_ends_a_line_of_rhai() {
        assert_eq!(
            quoted_source("x # a\rthrow 1;\u{2028}y\n\nz"),
            "//     x # a?throw 1;?y\n//\n//     z\n"
        );
    }
}
