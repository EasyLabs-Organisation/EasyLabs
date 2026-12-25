//! The texts of the actions, the palette, the keys and the command line, in both languages.

use easylabs_i18n::{I18nError, Texts};
use std::sync::OnceLock;

/// The English texts, embedded when the crate is built.
const ENGLISH: &str = include_str!("../../locales/actions.en.toml");
/// The German texts, embedded when the crate is built.
const GERMAN: &str = include_str!("../../locales/actions.de.toml");

/// The texts of everything this crate says about actions: their titles
/// (`action_title.<name>`), further words the search finds them by (`action_words.<name>`), why
/// one cannot run (`action_reason.<name>`), the names of keys (`key_label.<key>`), the entries of
/// the palette and the notes of the command line.
///
/// Every [`Msg`](crate::Msg) that the actions, the palette and the command line hand out is
/// drawn with these texts: `msg.render(&action_texts()?.translator(language))`. They live
/// in this crate, in `locales/actions.en.toml` and `locales/actions.de.toml`, and are
/// checked like the texts of `easylabs-i18n`: both languages have the same entries with
/// the same placeholders.
///
/// They are read and checked once; the result, including an error, is kept. A test of this
/// crate reads them, so a released build does not have that error.
pub fn action_texts() -> Result<&'static Texts, I18nError> {
    static TEXTS: OnceLock<Result<Texts, I18nError>> = OnceLock::new();
    TEXTS
        .get_or_init(|| Texts::from_sources(ENGLISH, GERMAN))
        .as_ref()
        .map_err(Clone::clone)
}
