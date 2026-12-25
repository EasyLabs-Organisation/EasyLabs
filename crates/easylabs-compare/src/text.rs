//! Text from untrusted files, made fit to be shown, and numbers made short and stable.

use easylabs_ir::{PREVIEW_CHARACTERS, ParamValue};

/// `text` with control characters replaced by spaces, cut after `max_chars` characters and
/// marked with `...` if it was cut. A name or a message from a file can hold line breaks
/// and escape sequences; this keeps it on one line and harmless.
pub(crate) fn clean(text: &str, max_chars: usize) -> String {
    let mut out = String::new();
    for (count, character) in text.chars().enumerate() {
        if count == max_chars {
            out.push_str("...");
            break;
        }
        out.push(if character.is_control() {
            ' '
        } else {
            character
        });
    }
    out
}

/// `text` for the middle of a Markdown paragraph or table cell: every character that
/// Markdown or HTML could read as markup gets a backslash, and `|` cannot end a cell.
pub(crate) fn markdown(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for character in text.chars() {
        if matches!(
            character,
            '\\' | '`' | '*' | '_' | '[' | ']' | '<' | '>' | '|' | '&' | '~' | '#' | '!'
        ) {
            out.push('\\');
        }
        out.push(character);
    }
    out
}

/// The value of a parameter as one short piece of text: whole numbers as they are, other
/// numbers in the shortest form that reads back as the same number (`0.001`, `3.0`, `1e-7`).
pub(crate) fn param_text(value: &ParamValue) -> String {
    match value {
        ParamValue::Int(value) => value.to_string(),
        ParamValue::Float(value) => format!("{value:?}"),
        ParamValue::Bool(value) => value.to_string(),
        ParamValue::Text(value) => value.clone(),
    }
}

/// A number with at most six significant digits and no trailing zeros, in fixed notation
/// unless it is very large or very small. The same number always gives the same text.
pub(crate) fn number(value: f64) -> String {
    if value == 0.0 {
        return "0".to_owned();
    }
    if !value.is_finite() {
        return "n/a".to_owned();
    }
    let scientific = format!("{value:.5e}");
    let Some((mantissa, exponent)) = scientific.split_once('e') else {
        return scientific;
    };
    let exponent: i32 = exponent.parse().unwrap_or(0);
    if (-5..=6).contains(&exponent) {
        let decimals = usize::try_from(5 - exponent).unwrap_or(0);
        trim_zeros(&format!("{value:.decimals$}"))
    } else {
        format!("{}e{exponent}", trim_zeros(mantissa))
    }
}

fn trim_zeros(text: &str) -> String {
    if text.contains('.') {
        text.trim_end_matches('0').trim_end_matches('.').to_owned()
    } else {
        text.to_owned()
    }
}

/// The first 12 characters of a checksum, for display.
pub(crate) fn short_hash(hash: &str) -> String {
    hash.chars().take(12).collect()
}

/// `parts` joined as English prose: `a`, `a and b`, `a, b and c`.
pub(crate) fn join_and(parts: &[String]) -> String {
    match parts {
        [] => String::new(),
        [only] => only.clone(),
        [first @ .., last] => format!("{} and {last}", first.join(", ")),
    }
}

/// `text` cut after the number of characters the graph errors use, and marked with `...` if
/// it was cut. For names in error values, where the caller decides how to show them.
pub(crate) fn preview(text: &str) -> String {
    match text.char_indices().nth(PREVIEW_CHARACTERS) {
        Some((end, _)) => format!("{}...", &text[..end]),
        None => text.to_owned(),
    }
}
