//! The texts the presentation of errors needs, in both languages.
//!
//! Explanations of the errors of `easylabs-ir`, `easylabs-api` and `easylabs-caps` live in
//! `easylabs-i18n`. The texts of this crate (the codes `EL-WB`, `EL-GRAPH` and `EL-COMP`,
//! the labels of actions and places) are in `locales/diagnostics.*.toml`. They follow the
//! layout of the files of `easylabs-i18n` so that they can move there unchanged; until they
//! do, [`diagnostic_texts`] reads both sets together.
//!
//! `easylabs-i18n` explains the codes `EL-COMP` too, with the values of the typed error.
//! The gateway passes those failures on by their code alone, so this crate keeps its own
//! explanations of them, which need no values; where both explain a code, the text of this
//! crate is the one drawn.

use easylabs_i18n::{I18nError, Texts};
use std::{collections::BTreeSet, sync::OnceLock};

/// The English texts of the presentation of errors, in the layout of `easylabs-i18n`.
pub const DIAGNOSTICS_EN: &str = include_str!("../locales/diagnostics.en.toml");
/// The German texts of the presentation of errors, with the same keys and placeholders as
/// [`DIAGNOSTICS_EN`].
pub const DIAGNOSTICS_DE: &str = include_str!("../locales/diagnostics.de.toml");

/// The texts of `easylabs-i18n` that ship with it; read at build time from its folder.
const I18N_EN: &str = include_str!("../../easylabs-i18n/locales/en.toml");
/// The German counterpart of [`I18N_EN`].
const I18N_DE: &str = include_str!("../../easylabs-i18n/locales/de.toml");

/// The texts of `easylabs-i18n` together with those of the presentation of errors, read and
/// checked once. Every text a [`Presentation`](crate::Presentation) or a
/// [`Problem`](crate::Problem) names can be drawn with a translator of these texts.
///
/// An error here means a text file is wrong; the tests of this crate load them, so a built
/// program does not have it.
pub fn diagnostic_texts() -> Result<&'static Texts, I18nError> {
    static TEXTS: OnceLock<Result<Texts, I18nError>> = OnceLock::new();
    TEXTS
        .get_or_init(|| {
            Texts::from_sources(
                &format!(
                    "{}\n{DIAGNOSTICS_EN}",
                    without_own_codes(I18N_EN, DIAGNOSTICS_EN)
                ),
                &format!(
                    "{}\n{DIAGNOSTICS_DE}",
                    without_own_codes(I18N_DE, DIAGNOSTICS_DE)
                ),
            )
        })
        .as_ref()
        .map_err(Clone::clone)
}

/// The English texts of the forms and run views of this crate.
pub const FORMS_EN: &str = include_str!("../locales/forms.en.toml");
/// The German texts of the forms and run views, with the same keys and placeholders as
/// [`FORMS_EN`].
pub const FORMS_DE: &str = include_str!("../locales/forms.de.toml");

/// Every text of this crate together with the texts of `easylabs-i18n`, read and checked
/// once: the explanations and labels of [`diagnostic_texts`], and the texts of the forms
/// and run views ([`FORMS_EN`]). A window that draws what this crate hands it (a
/// [`Msg`](crate::Msg) of a form, a place, a presentation) looks its texts up here, so that
/// none shows as a missing text.
pub fn workbench_texts() -> Result<&'static Texts, I18nError> {
    static TEXTS: OnceLock<Result<Texts, I18nError>> = OnceLock::new();
    TEXTS
        .get_or_init(|| {
            Texts::from_sources(
                &format!(
                    "{}\n{DIAGNOSTICS_EN}\n{FORMS_EN}",
                    without_own_codes(I18N_EN, DIAGNOSTICS_EN)
                ),
                &format!(
                    "{}\n{DIAGNOSTICS_DE}\n{FORMS_DE}",
                    without_own_codes(I18N_DE, DIAGNOSTICS_DE)
                ),
            )
        })
        .as_ref()
        .map_err(Clone::clone)
}

/// The text of a file of `easylabs-i18n` without the explanations (`[error.<code>]`, its sections
/// for one system and the lines up to the next section) of the codes that `own` explains itself.
///
/// Both files keep every section header at the start of a line and have no strings over
/// several lines, so a section ends where the next line starts with `[`.
fn without_own_codes(i18n: &str, own: &str) -> String {
    let own_codes: BTreeSet<&str> = own.lines().filter_map(explained_code).collect();
    let mut kept = String::with_capacity(i18n.len());
    let mut skipping = false;
    for line in i18n.lines() {
        if line.starts_with('[') {
            skipping = explained_code(line).is_some_and(|code| own_codes.contains(code));
        }
        if !skipping {
            kept.push_str(line);
            kept.push('\n');
        }
    }
    kept
}

/// The code of a line `[error.<code>]`, the header of an explanation, or
/// `[error.<code>.<system>]`, that of its words for one system.
fn explained_code(line: &str) -> Option<&str> {
    let of = line.trim_end().strip_prefix("[error.")?.strip_suffix(']')?;
    of.split('.').next()
}

#[cfg(test)]
mod tests {
    use super::without_own_codes;

    #[test]
    fn an_explanation_this_crate_writes_itself_replaces_the_one_of_i18n() {
        let i18n = "[app]\nname = \"x\"\n\n[error.EL-A-001]\nwhat = \"a\"\n# note\n\n\
                    [error.EL-A-001.linux]\nwhat = \"c\"\n\n\
                    [error.EL-A-002]\nwhat = \"b\"\n";
        let own = "[error.EL-A-001]\nwhat = \"mine\"\n";
        assert_eq!(
            without_own_codes(i18n, own),
            "[app]\nname = \"x\"\n\n[error.EL-A-002]\nwhat = \"b\"\n"
        );
        assert_eq!(without_own_codes(i18n, "[diag]\n"), i18n);
    }
}
