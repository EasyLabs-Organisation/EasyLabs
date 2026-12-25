//! Numbers as people type them into a field, and as a field writes them back.

use easylabs_i18n::Language;
use easylabs_i18n::number::{Digits, NumberError, format_number, parse_number};
use easylabs_ir::ParamValue;

/// Why the text of a field is not the number it should be.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NumberFault {
    /// The text is not a number in the written form of the language.
    NotANumber,
    /// The text is not a whole number: it has a fraction, an exponent, a separator or a
    /// character that does not belong to a number.
    NotWhole,
    /// The text is a number, but too large for the field (or not finite).
    TooLarge,
    /// In German, a point followed by exactly three digits (`1.000`): it may be meant as a
    /// thousands separator or as a decimal point, so it is not guessed.
    Ambiguous,
}

/// A number with a fraction, as a person types it.
///
/// The text may have a sign, digits with one decimal separator, and an exponent
/// (`1e-3`). The point always separates the decimals; in German the comma does as well, so
/// `0,1` and `0.1` are the same. Thousands separators are not taken: two separators are
/// refused, and in German a point followed by exactly three digits (`1.000`) is refused as
/// [`NumberFault::Ambiguous`], unless the number begins with a zero (`0.001`).
/// `inf`, `NaN` and a number too large for a `f64` are refused.
/// The rules are those of [`easylabs_i18n::number::parse_number`].
pub fn parse_decimal(text: &str, language: Language) -> Result<f64, NumberFault> {
    parse_number(text, language).map_err(|error| match error {
        NumberError::NotANumber => NumberFault::NotANumber,
        NumberError::Ambiguous => NumberFault::Ambiguous,
        NumberError::TooLarge => NumberFault::TooLarge,
    })
}

/// A whole number, as a person types it: an optional sign and digits, nothing else.
pub fn parse_whole(text: &str) -> Result<i64, NumberFault> {
    let text = text.trim();
    let digits = text.strip_prefix(['+', '-']).unwrap_or(text);
    if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(NumberFault::NotWhole);
    }
    text.strip_prefix('+')
        .unwrap_or(text)
        .parse()
        .map_err(|_| NumberFault::TooLarge)
}

/// A count of 0 or more, as a person types it: digits, nothing else.
pub(crate) fn parse_count(text: &str) -> Result<u64, NumberFault> {
    let text = text.trim();
    if text.is_empty() || !text.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(NumberFault::NotWhole);
    }
    text.parse().map_err(|_| NumberFault::TooLarge)
}

/// The text of a parameter value, in the written form of `language`.
///
/// A number with a fraction always shows its fraction (`1.0`, not `1`), so that a whole
/// number and a float do not look alike, and is written so that [`parse_decimal`] reads
/// back the same number; a very small or very large one with an exponent (`1e-10`). A value
/// that is not finite is said in words of the language. A switch is `true` or `false` in
/// every language.
pub fn value_text(value: &ParamValue, language: Language) -> String {
    match value {
        ParamValue::Int(number) => number.to_string(),
        ParamValue::Float(number) => format_number(*number, Digits::Exact, language),
        ParamValue::Bool(switch) => switch.to_string(),
        ParamValue::Text(text) => text.clone(),
    }
}
