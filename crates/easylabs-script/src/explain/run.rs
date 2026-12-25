//! Explanations of errors that stop a script while it runs.

use super::{Sources, did_you_mean, naming_with_similar, parse_error, place};
use crate::catalog;
use crate::error::{Fault, Report, ScriptError};
use crate::number_rules::POINT_FUNCTIONS;
use crate::protocol::Halt;
use rhai::{EvalAltResult, ParseError, Position};

/// The hint for a value that is `()`, the most common hidden cause of a wrong call.
const NOTHING_HINT: &str = "a value is `()` (nothing): a variable that was never given a \
     value, a misspelled name in `state(...)`, or `state(...)` on the first step, before \
     anything was kept; check with `if x == () { ... }`";

/// An error that stopped the script, explained.
pub(crate) fn run_error(error: &EvalAltResult, sources: &Sources<'_>) -> ScriptError {
    let (inner, position) = innermost(error);
    if let EvalAltResult::ErrorParsing(kind, at) = inner {
        return parse_error(&ParseError(Box::new(kind.clone()), *at), sources);
    }
    let (line, column) = place(position);
    if let EvalAltResult::ErrorTerminated(token, _) = inner
        && let Some(halt) = token.clone().try_cast::<Halt>()
    {
        return halt.into_error(sources.source, line, column);
    }
    let (kind, what, hint) = classify(inner, sources);
    let report = Report::new(what, hint)
        .at(sources.source, line, column)
        .with_detail(error.to_string());
    kind.with(with_values(report, kind, inner, sources))
}

/// `report` of `error` with the values that an explanation of its `kind` names.
fn with_values(
    report: Report,
    kind: Fault,
    error: &EvalAltResult,
    sources: &Sources<'_>,
) -> Report {
    match error {
        EvalAltResult::ErrorVariableNotFound(name, _)
        | EvalAltResult::ErrorPropertyNotFound(name, _) => {
            naming_with_similar(report, name, sources.similar_name(name))
        }
        EvalAltResult::ErrorFunctionNotFound(signature, _) => {
            let (name, given) = split_signature(signature);
            if kind == Fault::UnknownFunction {
                return naming_with_similar(report, name, sources.similar_function(name));
            }
            let report = report.naming("name", name).naming("found", given.len());
            match inputs_of(name, sources) {
                Some(inputs) => report.naming("expected", inputs),
                None => report,
            }
        }
        _ => report,
    }
}

/// How many values the function `name` takes, if it is one of this script or can be called in
/// one way only.
fn inputs_of(name: &str, sources: &Sources<'_>) -> Option<usize> {
    if let Some(entry) = catalog::lookup(name) {
        return entry.inputs();
    }
    let own = sources.functions.iter().find(|(own, _)| own == name);
    own.map(|(_, inputs)| *inputs)
}

/// A number of values as words: `1 value`, `2 values`.
fn values(count: usize) -> String {
    match count {
        1 => "1 value".to_owned(),
        count => format!("{count} values"),
    }
}

/// The error where it happened, below the calls that led there, and the most precise
/// position along the way.
fn innermost(error: &EvalAltResult) -> (&EvalAltResult, Position) {
    let mut current = error;
    let mut position = error.position();
    loop {
        let inner = match current {
            EvalAltResult::ErrorInFunctionCall(_, _, inner, _)
            | EvalAltResult::ErrorInModule(_, inner, _) => inner,
            _ => return (current, position),
        };
        if !inner.position().is_none() {
            position = inner.position();
        }
        current = inner;
    }
}

fn classify(error: &EvalAltResult, sources: &Sources<'_>) -> (Fault, String, String) {
    let limits = sources.limits;
    let runtime = |what: String, hint: &str| (Fault::Runtime, what, hint.to_owned());
    match error {
        EvalAltResult::ErrorFunctionNotFound(signature, _) => {
            function_not_found(signature, sources)
        }
        EvalAltResult::ErrorVariableNotFound(name, _) => (
            Fault::UnknownVariable,
            format!("the variable `{name}` is not defined here"),
            did_you_mean(
                sources.similar_name(name),
                "define it with `let` before using it",
            ),
        ),
        EvalAltResult::ErrorPropertyNotFound(name, _) => (
            Fault::UnknownField,
            format!("the map has no field `{name}`"),
            did_you_mean(
                sources.similar_name(name),
                "check the spelling of the field; `keys(map)` lists the fields a map has",
            ),
        ),
        EvalAltResult::ErrorTooManyOperations(_) => (
            Fault::TooManyOperations,
            format!(
                "the script ran more than {} operations in one call and was stopped",
                limits.max_operations
            ),
            "this is usually an endless loop: check that every `loop`, `while` and `for` ends; \
             compute on whole tensors instead of single numbers; the limit `max_operations` \
             comes from the safety profile of the project"
                .to_owned(),
        ),
        EvalAltResult::ErrorStackOverflow(_) => (
            Fault::TooDeep,
            format!(
                "functions called each other more than {} levels deep",
                limits.max_call_depth
            ),
            "this is usually an endless recursion: check that a function that calls itself \
             has a case in which it does not; the limit `max_call_depth` comes from the safety \
             profile of the project"
                .to_owned(),
        ),
        EvalAltResult::ErrorDataTooLarge(what, _) => (
            Fault::TooLarge,
            format!("{what} grew beyond the limits"),
            "lists, texts and maps are bounded by `max_array_length`, `max_string_bytes` and \
             `max_map_entries` from the safety profile; keep numbers in tensors, not in lists"
                .to_owned(),
        ),
        EvalAltResult::ErrorTooManyVariables(_) => (
            Fault::TooLarge,
            format!(
                "more than {} variables are alive at once",
                limits.max_variables
            ),
            "use fewer variables; the limit `max_variables` comes from the safety profile"
                .to_owned(),
        ),
        EvalAltResult::ErrorModuleNotFound(..) | EvalAltResult::ErrorTooManyModules(_) => (
            Fault::NotAllowed,
            "scripts cannot load other files or modules".to_owned(),
            catalog::FORBIDDEN_HINT.to_owned(),
        ),
        EvalAltResult::Exit(..) => (
            Fault::NotAllowed,
            "scripts cannot end the program".to_owned(),
            catalog::FORBIDDEN_HINT.to_owned(),
        ),
        EvalAltResult::ErrorMismatchOutputType(expected, found, _) => (
            Fault::WrongResult,
            format!("the function returned {found}, but {expected} is needed"),
            "the last expression of a function, without `;`, is what it returns".to_owned(),
        ),
        EvalAltResult::ErrorMismatchDataType(expected, found, _) => (
            Fault::WrongArguments,
            format!("a value of the type {found} is used where {expected} is needed"),
            "check the kind of the value at this place".to_owned(),
        ),
        EvalAltResult::ErrorRuntime(value, _) => runtime(
            format!("the script stopped with: {value}"),
            "this comes from a `throw` in the script, or from a value that cannot be used here",
        ),
        EvalAltResult::ErrorArithmetic(message, _) => runtime(
            format!("a calculation with whole numbers failed: {message}"),
            "a whole number was divided by zero or grew too large; write numbers with a \
             fraction, such as `1.0`, to compute with fractions",
        ),
        EvalAltResult::ErrorArrayBounds(length, index, _) => runtime(
            format!("the position {index} is outside a list of {length} values"),
            "positions are counted from 0; `-1` is the last value",
        ),
        EvalAltResult::ErrorUnboundThis(_) => runtime(
            "`this` has no meaning in EasyLabs scripts".to_owned(),
            "keep values from step to step with `state(key)` and `set_state(key, tensor)`",
        ),
        other => runtime(
            format!("the script stopped: {other}"),
            "check the value used at this place",
        ),
    }
}

/// Rhai reports a call with the wrong kind of values as an unknown function, with the
/// types it was given: `scale (Tensor, Tensor)`. Knowing the functions, this says what
/// was wrong.
fn function_not_found(signature: &str, sources: &Sources<'_>) -> (Fault, String, String) {
    let (name, given) = split_signature(signature);
    let given: Vec<&'static str> = given
        .iter()
        .map(|type_name| describe_type(type_name))
        .collect();
    let listed = given.join(", ");
    let has_nothing = given.contains(&NOTHING);
    let needs_point = POINT_FUNCTIONS.contains(&name) && given.contains(&"a whole number");
    let with_nothing = |hint: String| {
        let hint = if needs_point {
            format!("{hint}; a whole number is written with a point here, as in `{name}(2.0)`")
        } else {
            hint
        };
        if has_nothing {
            format!("{hint}; {NOTHING_HINT}")
        } else {
            hint
        }
    };
    if let Some(reason) = catalog::forbidden(name) {
        return (
            Fault::NotAllowed,
            format!("`{name}` is not allowed in scripts: scripts have no access to {reason}"),
            catalog::FORBIDDEN_HINT.to_owned(),
        );
    }
    let is_operator = !name.is_empty() && !name.chars().any(char::is_alphanumeric);
    if sources.reference
        && given.contains(&"a list")
        && (is_operator || catalog::lookup(name).is_some())
    {
        return (
            Fault::WrongArguments,
            format!("`{name}` cannot be used on ({listed}) inside `reference`"),
            "`reference` gets lists of plain numbers, not tensors: go through them with \
             `for i in 0..prediction.len()`, take single numbers such as `prediction[i][0]` \
             and compute with them"
                .to_owned(),
        );
    }
    let inputs = inputs_of(name, sources).filter(|inputs| *inputs != given.len());
    if let Some(entry) = catalog::lookup(name) {
        let hint = with_nothing(format!("it is called as `{}`", entry.signature));
        return match inputs {
            Some(inputs) => (
                Fault::ArgumentCount,
                format!(
                    "`{name}` takes {}, but was called with {}",
                    values(inputs),
                    given.len()
                ),
                hint,
            ),
            None => (
                Fault::WrongArguments,
                format!("`{name}` cannot be called with ({listed})"),
                hint,
            ),
        };
    }
    if let Some(inputs) = inputs {
        return (
            Fault::ArgumentCount,
            format!(
                "the function `{name}` of this script takes {}, but was called with {}",
                values(inputs),
                given.len()
            ),
            "call it with as many values as its definition lists".to_owned(),
        );
    }
    if is_operator {
        return (
            Fault::WrongArguments,
            format!("the operator `{name}` cannot be used with ({listed})"),
            with_nothing(
                "tensors are compared with `equal(a, b)` and `greater(a, b)`, and combined with \
                 numbers and other tensors by `+ - * /`"
                    .to_owned(),
            ),
        );
    }
    if catalog::LANGUAGE_FUNCTIONS.contains(&name) {
        return (
            Fault::WrongArguments,
            format!("the function `{name}` cannot be called with ({listed})"),
            with_nothing(
                "it works on numbers, texts or lists; for tensors use the tensor functions such \
                 as `shape(x)`"
                    .to_owned(),
            ),
        );
    }
    (
        Fault::UnknownFunction,
        format!("there is no function `{name}`"),
        did_you_mean(
            sources.similar_function(name),
            "check the spelling; the functions a script can call are listed in the script reference",
        ),
    )
}

/// The words for a value that is `()`.
const NOTHING: &str = "nothing (`()`)";

/// The name and the parameter types of a signature such as `scale (Tensor, f64)`.
fn split_signature(signature: &str) -> (&str, Vec<&str>) {
    let Some((name, rest)) = signature.split_once(" (") else {
        return (signature.trim(), Vec::new());
    };
    let inner = rest.strip_suffix(')').unwrap_or(rest).trim();
    let types = if inner.is_empty() {
        Vec::new()
    } else {
        inner.split(", ").collect()
    };
    (name.trim(), types)
}

/// A type name of the script language in words.
fn describe_type(type_name: &str) -> &'static str {
    match type_name.trim() {
        "Tensor" => "a tensor",
        "f64" | "f32" => "a number",
        "i64" | "i32" => "a whole number",
        "bool" => "true or false",
        "()" => NOTHING,
        "array" | "Array" => "a list",
        "map" | "Map" => "a map",
        "char" => "a character",
        "Fn" | "FnPtr" => "a function pointer",
        other if other.contains("String") || other.contains("str") => "text",
        _ => "a value of another type",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signatures_are_split_into_name_and_types() {
        assert_eq!(
            split_signature("scale (Tensor, f64)"),
            ("scale", vec!["Tensor", "f64"])
        );
        assert_eq!(split_signature("timestamp ()"), ("timestamp", Vec::new()));
        assert_eq!(
            split_signature("scale (Tensor, &str | ImmutableString | String)"),
            ("scale", vec!["Tensor", "&str | ImmutableString | String"])
        );
        assert_eq!(describe_type("&str | ImmutableString | String"), "text");
        assert_eq!(describe_type("()"), NOTHING);
    }
}
