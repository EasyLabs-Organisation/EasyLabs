//! Why texts were refused when loaded, or why a call asked for something a text cannot give.

use crate::{Language, language_tag};

/// Why texts could not be loaded, or why a text could not be produced. Each kind has a
/// stable code `EL-I18N-<NNN>`.
///
/// The first five kinds come from loading and mean the text files are wrong; they are a
/// bug in the files, not something a person using EasyLabs can cause. The last four come
/// from a call of the strict functions of [`Translator`](crate::Translator).
/// The messages are for the people who write the texts and the code, and are English.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum I18nError {
    /// The text file of a language is not valid TOML, for example because a key stands twice.
    #[error("the {} texts are not valid TOML: {detail}", language_tag(*.language))]
    Toml {
        /// The language of the file.
        language: Language,
        /// What the TOML reader found.
        detail: String,
    },
    /// An entry has the wrong form: it is empty, not text, in the wrong place, or an
    /// explanation lacks one of its three parts.
    #[error("{} texts, entry \"{key}\": {detail}", language_tag(*.language))]
    Entry {
        /// The language of the file.
        language: Language,
        /// The dotted name of the entry.
        key: String,
        /// What is wrong with it.
        detail: String,
    },
    /// A text has a broken placeholder: a brace that is not closed, or a name that is not
    /// a lower-case word.
    #[error("{} texts, entry \"{key}\": {detail}", language_tag(*.language))]
    Template {
        /// The language of the file.
        language: Language,
        /// The dotted name of the entry.
        key: String,
        /// What is wrong with it.
        detail: String,
    },
    /// An entry exists in one language but not in the other.
    #[error(
        "the entry \"{key}\" exists in the {} texts but not in the {} texts",
        language_tag(*.present),
        language_tag(*.missing)
    )]
    MissingEntry {
        /// The dotted name of the entry.
        key: String,
        /// The language that has it.
        present: Language,
        /// The language that lacks it.
        missing: Language,
    },
    /// The two languages use different placeholders in the same entry.
    #[error(
        "the entry \"{key}\" uses the placeholders [{english}] in English but [{german}] in German"
    )]
    PlaceholderMismatch {
        /// The dotted name of the entry.
        key: String,
        /// The placeholders of the English text, sorted and comma separated.
        english: String,
        /// The placeholders of the German text, sorted and comma separated.
        german: String,
    },
    /// A call asked for a text that does not exist.
    #[error("there is no text \"{key}\"")]
    UnknownKey {
        /// The key that was asked for.
        key: String,
    },
    /// A call did not give a value for a placeholder of the text.
    #[error("the text \"{key}\" needs a value for the placeholder \"{name}\"")]
    MissingPlaceholder {
        /// The key of the text.
        key: String,
        /// The placeholder without a value.
        name: String,
    },
    /// A call gave a value for a name the text has no placeholder for.
    #[error("the text \"{key}\" has no placeholder \"{name}\"")]
    UnexpectedPlaceholder {
        /// The key of the text.
        key: String,
        /// The name that was given.
        name: String,
    },
    /// A call used a plain text as a plural, or a plural as a plain text.
    #[error("\"{key}\" is a {found} text, but a {expected} text was asked for")]
    WrongKind {
        /// The key of the text.
        key: String,
        /// The kind the call asked for: `plain` or `plural`.
        expected: &'static str,
        /// The kind the text is.
        found: &'static str,
    },
}

impl I18nError {
    /// The stable code of this kind of error.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Toml { .. } => "EL-I18N-001",
            Self::Entry { .. } => "EL-I18N-002",
            Self::Template { .. } => "EL-I18N-003",
            Self::MissingEntry { .. } => "EL-I18N-004",
            Self::PlaceholderMismatch { .. } => "EL-I18N-005",
            Self::UnknownKey { .. } => "EL-I18N-006",
            Self::MissingPlaceholder { .. } => "EL-I18N-007",
            Self::UnexpectedPlaceholder { .. } => "EL-I18N-008",
            Self::WrongKind { .. } => "EL-I18N-009",
        }
    }
}
