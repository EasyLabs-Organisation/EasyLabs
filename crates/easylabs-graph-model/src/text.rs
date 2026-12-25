//! Texts as data: a key and its values, translated only by whoever draws them.
//!
//! The shape is the one of `easylabs-i18n` (`Msg`, `Arg`, plural forms under the keys `.one`
//! and `.other`). This crate does not depend on it, so it carries its own copy of the two
//! types and its texts in both languages.

use std::borrow::Cow;

/// A value inside a text.
#[derive(Debug, Clone, PartialEq)]
pub enum Arg {
    /// Plain text, for example a node id.
    Text(String),
    /// A whole number shown as it is.
    Int(i64),
    /// A decimal number with this many decimals, written in the style of the language.
    Float {
        /// The value.
        value: f64,
        /// The number of decimals.
        decimals: u8,
    },
    /// A code shown verbatim, for example `EL-GRAPH-303`.
    Code(String),
    /// A count: the text has the plural forms `<key>.one` and `<key>.other`.
    Count(u64),
}

/// A text: its key in the locale files and the values of its placeholders `{name}`.
#[derive(Debug, Clone, PartialEq)]
pub struct Msg {
    /// The key, for example `graph.connect.done`.
    pub key: Cow<'static, str>,
    /// The values by placeholder name, in the order they were added.
    pub args: Vec<(Cow<'static, str>, Arg)>,
}

impl Msg {
    /// A text without values.
    pub fn new(key: impl Into<Cow<'static, str>>) -> Self {
        Self {
            key: key.into(),
            args: Vec::new(),
        }
    }

    /// The text with one more value.
    #[must_use]
    pub fn with(mut self, name: impl Into<Cow<'static, str>>, arg: Arg) -> Self {
        self.args.push((name.into(), arg));
        self
    }

    /// The value of the placeholder `name`.
    pub fn arg(&self, name: &str) -> Option<&Arg> {
        self.args
            .iter()
            .find(|(stated, _)| stated == name)
            .map(|(_, arg)| arg)
    }
}

/// A count as an [`Arg::Count`].
pub(crate) fn count(value: usize) -> Arg {
    Arg::Count(u64::try_from(value).unwrap_or(u64::MAX))
}

/// A whole number as an [`Arg::Int`].
pub(crate) fn int(value: usize) -> Arg {
    Arg::Int(i64::try_from(value).unwrap_or(i64::MAX))
}

/// Text as an [`Arg::Text`].
pub(crate) fn text(value: impl ToString) -> Arg {
    Arg::Text(value.to_string())
}

/// The English texts of this crate: a TOML table of keys and texts.
pub const LOCALE_EN: &str = include_str!("../locales/en.toml");

/// The German texts of this crate, with the same keys and placeholders as [`LOCALE_EN`].
pub const LOCALE_DE: &str = include_str!("../locales/de.toml");
