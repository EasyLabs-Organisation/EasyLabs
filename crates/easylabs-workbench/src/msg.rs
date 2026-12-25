//! A text to show, kept as a key and values until the moment it is drawn.

use easylabs_i18n::number::{Digits, format_number};
use easylabs_i18n::{Language, Translator};
use std::borrow::Cow;

/// A value for a placeholder of a [`Msg`].
#[derive(Debug, Clone, PartialEq)]
pub enum Arg {
    /// Text, inserted as it is: a name, a path, user data.
    Text(String),
    /// A whole number.
    Int(i64),
    /// A number with a fraction, written with `decimals` digits after the separator of the
    /// language (a comma in German).
    Float {
        /// The number.
        value: f64,
        /// The digits after the separator.
        decimals: u8,
    },
    /// A code or identifier, inserted as it is: `EL-API-232`, `linear_1`.
    Code(String),
    /// A number of things. For a plural text the placeholder `count` chooses the form.
    Count(u64),
    /// A word of the interface, given by the key of its text and written in the language
    /// of the sentence it stands in: the kind of a value, the name of a setting.
    Word(Cow<'static, str>),
}

/// A text of the interface: a key of the translation files and the values of its
/// placeholders.
///
/// The text is chosen when it is drawn ([`Msg::render`]), so a change of language shows at
/// once and the logic below the window never holds finished sentences.
///
/// A key that names a plural text (`steps`) and an [`Arg::Count`] called `count` choose
/// the plural form; every other key is a plain text.
#[derive(Debug, Clone, PartialEq)]
pub struct Msg {
    key: Cow<'static, str>,
    args: Vec<(Cow<'static, str>, Arg)>,
}

impl Msg {
    /// The name of the placeholder that chooses the form of a plural text.
    pub const COUNT: &'static str = "count";

    /// The text `key` without values.
    pub fn new(key: impl Into<Cow<'static, str>>) -> Self {
        Self {
            key: key.into(),
            args: Vec::new(),
        }
    }

    /// The same text with a value for the placeholder `name`.
    #[must_use]
    pub fn with(mut self, name: impl Into<Cow<'static, str>>, value: Arg) -> Self {
        self.args.push((name.into(), value));
        self
    }

    /// The key of the text.
    pub fn key(&self) -> &str {
        &self.key
    }

    /// The values, in the order they were given.
    pub fn args(&self) -> &[(Cow<'static, str>, Arg)] {
        &self.args
    }

    /// The text in the language of `translator`. A missing key or value shows as a visible
    /// marker, as [`Translator::format`] does.
    ///
    /// A key of the form `error.<code>.what`, `error.<code>.why` or `error.<code>.fix` names
    /// one part of the explanation of an error code ([`Translator::explain`]); its values
    /// are the fields of the error.
    pub fn render(&self, translator: &Translator<'_>) -> String {
        if let Some((code, part)) = self.explained_part() {
            let values: Vec<(&str, String)> = self
                .args
                .iter()
                .map(|(name, value)| (name.as_ref(), written(value, translator)))
                .collect();
            let pairs: Vec<(&str, &str)> = values
                .iter()
                .map(|(name, value)| (*name, value.as_str()))
                .collect();
            let explanation = translator.explain(code, &pairs);
            return match part {
                ExplanationPart::What => explanation.what,
                ExplanationPart::Why => explanation.why,
                ExplanationPart::Fix => explanation.fix,
            };
        }
        let count = self.args.iter().find_map(|(name, value)| match value {
            Arg::Count(count) if name == Self::COUNT => Some(*count),
            _ => None,
        });
        let is_plural = translator.plural_keys().any(|key| key == self.key);
        let values: Vec<(&str, String)> = self
            .args
            .iter()
            .filter(|(name, _)| !(is_plural && count.is_some() && name == Self::COUNT))
            .map(|(name, value)| (name.as_ref(), written(value, translator)))
            .collect();
        let pairs: Vec<(&str, &str)> = values
            .iter()
            .map(|(name, value)| (*name, value.as_str()))
            .collect();
        match count {
            Some(count) if is_plural => translator.plural(&self.key, count, &pairs),
            _ => translator.format(&self.key, &pairs),
        }
    }
}

/// The part of the explanation of an error code that a [`Msg`] stands for.
enum ExplanationPart {
    What,
    Why,
    Fix,
}

impl Msg {
    /// The error code and the part, if the key is `error.<code>.<part>`.
    fn explained_part(&self) -> Option<(&str, ExplanationPart)> {
        let (code, part) = self.key.strip_prefix("error.")?.rsplit_once('.')?;
        let part = match part {
            "what" => ExplanationPart::What,
            "why" => ExplanationPart::Why,
            "fix" => ExplanationPart::Fix,
            _ => return None,
        };
        Some((code, part))
    }
}

/// `value` as it is written in the language of `translator`.
fn written(value: &Arg, translator: &Translator<'_>) -> String {
    let language = translator.language();
    match value {
        Arg::Word(key) => translator.text(key),
        Arg::Text(text) | Arg::Code(text) => text.clone(),
        Arg::Int(number) => number.to_string(),
        Arg::Count(number) => number.to_string(),
        Arg::Float { value, decimals } => format_float(*value, *decimals, language),
    }
}

/// `value` with `decimals` digits after the decimal separator of `language`.
///
/// A value that would show as zero with so few digits, or that is too large for a line,
/// is written with an exponent (`1.00e-10`); a value that is not finite is said in words.
/// The rules are those of [`easylabs_i18n::number::format_number`].
pub fn format_float(value: f64, decimals: u8, language: Language) -> String {
    format_number(value, Digits::Decimals(decimals), language)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn german_numbers_use_a_comma() {
        assert_eq!(format_float(1.26, 1, Language::De), "1,3");
        assert_eq!(format_float(1.25, 2, Language::En), "1.25");
        assert_eq!(format_float(3.0, 0, Language::De), "3");
    }
}
