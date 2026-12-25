//! The texts of both languages, checked against each other.

use crate::{I18nError, Language, Translator, catalog::Catalog};
use std::{collections::BTreeSet, sync::OnceLock};

/// The English texts that ship with the crate, embedded when it is built.
const ENGLISH: &str = include_str!("../locales/en.toml");
/// The German texts that ship with the crate, embedded when it is built.
const GERMAN: &str = include_str!("../locales/de.toml");

/// The texts of both languages.
///
/// Loading checks that the two languages have the same entries and, for every entry, the
/// same placeholders, so that a text cannot exist in one language only and a translation
/// cannot lose or invent a value.
#[derive(Debug)]
pub struct Texts {
    english: Catalog,
    german: Catalog,
}

impl Texts {
    /// The texts that ship with the crate. They are read and checked once; the result,
    /// including an error, is kept for later calls.
    ///
    /// An error here means the text files of the crate are wrong. A test of this crate
    /// loads them, so a released build does not have that error.
    pub fn builtin() -> Result<&'static Self, I18nError> {
        static BUILTIN: OnceLock<Result<Texts, I18nError>> = OnceLock::new();
        BUILTIN
            .get_or_init(|| Self::from_sources(ENGLISH, GERMAN))
            .as_ref()
            .map_err(Clone::clone)
    }

    /// Reads and checks texts from the text of two TOML files. Meant for tests and for
    /// tools that check a translation before it is shipped.
    pub fn from_sources(english: &str, german: &str) -> Result<Self, I18nError> {
        let texts = Self {
            english: Catalog::parse(Language::En, english)?,
            german: Catalog::parse(Language::De, german)?,
        };
        texts.check_consistency()?;
        Ok(texts)
    }

    /// The same texts as pseudo texts ([`pseudo`](crate::pseudo)): every text in brackets,
    /// with accented letters and two fifths longer, every placeholder kept. For looking at
    /// the window for texts that are cut off or that do not come from a text file.
    pub fn pseudo(&self) -> Self {
        Self {
            english: self.english.pseudo(),
            german: self.german.pseudo(),
        }
    }

    /// The texts in `language`.
    pub fn translator(&self, language: Language) -> Translator<'_> {
        let catalog = match language {
            Language::En => &self.english,
            Language::De => &self.german,
        };
        Translator::new(language, catalog)
    }

    /// Fails for the first entry that one language has and the other lacks, or whose
    /// placeholders differ. Entries are visited in the order of their names.
    fn check_consistency(&self) -> Result<(), I18nError> {
        let english = self.english.signatures();
        let german = self.german.signatures();
        let keys: BTreeSet<&String> = english.keys().chain(german.keys()).collect();
        for key in keys {
            match (english.get(key), german.get(key)) {
                (Some(_), None) => {
                    return Err(I18nError::MissingEntry {
                        key: key.clone(),
                        present: Language::En,
                        missing: Language::De,
                    });
                }
                (None, Some(_)) => {
                    return Err(I18nError::MissingEntry {
                        key: key.clone(),
                        present: Language::De,
                        missing: Language::En,
                    });
                }
                (Some(in_english), Some(in_german)) if in_english != in_german => {
                    let list = |names: &BTreeSet<String>| {
                        names
                            .iter()
                            .map(String::as_str)
                            .collect::<Vec<_>>()
                            .join(", ")
                    };
                    return Err(I18nError::PlaceholderMismatch {
                        key: key.clone(),
                        english: list(in_english),
                        german: list(in_german),
                    });
                }
                _ => {}
            }
        }
        Ok(())
    }
}
