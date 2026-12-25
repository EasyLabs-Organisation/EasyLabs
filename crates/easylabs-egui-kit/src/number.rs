//! Numbers on screen and in fields, written the same way in every area.
//!
//! Every area shows a number with a fraction through [`format_number`] and reads one from a
//! field through [`parse_number`] (or [`NumberEntry`], which holds both sides of a field).
//! That way English always has a decimal point and German a decimal comma, no number has a
//! thousands separator, a tiny or huge value is written with an exponent instead of `0.000`
//! or hundreds of digits, a value that is not finite is said in words, and a German `1.000`
//! is refused instead of being read as one.
//!
//! What a field shows reads back as the same value: `parse_number(&format_number(v,
//! Digits::Exact, language), language) == Ok(v)` for every finite `v`. A value shown with
//! fewer digits reads back as the number the text says, which shows the same text again.

pub use easylabs_i18n::number::{Digits, NumberError, format_number, parse_number};

use easylabs_i18n::Language;

/// The text of a number field and the value it stands for.
///
/// The field starts with the exact text of its value. While a person types, the text may be
/// anything; [`commit`](Self::commit) takes it as the new value if it is a number, and
/// otherwise keeps the last value and says why.
#[derive(Debug, Clone, PartialEq)]
pub struct NumberEntry {
    text: String,
    value: f64,
}

impl NumberEntry {
    /// A field that shows `value` in `language`.
    pub fn new(value: f64, language: Language) -> Self {
        Self {
            text: format_number(value, Digits::Exact, language),
            value,
        }
    }

    /// The text in the field, for a text edit.
    pub fn text_mut(&mut self) -> &mut String {
        &mut self.text
    }

    /// The text in the field.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// The last value the field took.
    pub fn value(&self) -> f64 {
        self.value
    }

    /// Takes the text as the new value. On success the text is written again in its exact
    /// form, so that the field shows what was stored.
    pub fn commit(&mut self, language: Language) -> Result<f64, NumberError> {
        let value = parse_number(&self.text, language)?;
        self.value = value;
        self.text = format_number(value, Digits::Exact, language);
        Ok(value)
    }
}
