//! What lies behind an error, explained in the language of the person.
//!
//! The command line itself speaks English. An error that names what lies behind it by a code
//! would leave the person alone with that code, and the explanations of EasyLabs are there in
//! every language the window has. They also say what helps where the message of an error gives
//! its reason only.

use easylabs_core::{CoreError, clean_text};
use easylabs_i18n::{LANGUAGES, Language, Translator, language_tag};
use easylabs_update::InstallError;
use std::{env, path::Path};

/// The settings of the window. They are in the same folder as those of the command line.
const WINDOW_SETTINGS: &str = "settings.json";

/// The code of a run that was to compute on a graphics card where none can be used. What helps
/// depends on the computer that was to compute, and only the texts say it.
const NO_CARD: &str = "EL-API-401";

/// What lies behind `error`, for the person whose settings are in the folder `settings`. None if
/// the core names nothing and the message says it all, or if the texts do not explain it.
pub fn behind(error: &CoreError, settings: &Path) -> Option<String> {
    let CoreError::Worker(failure) = error else {
        return None;
    };
    let itself = (failure.code == NO_CARD).then_some(&failure.code);
    explained(failure.cause.as_ref().or(itself)?, &[], language(settings))
}

/// What `error`, which has to do with an update, means and what helps, for the person whose
/// settings are in the folder `settings`.
pub fn of_update(error: &InstallError, settings: &Path) -> Option<String> {
    let fields = error.fields();
    let given: Vec<(&str, &str)> = fields
        .iter()
        .map(|(name, value)| (*name, value.as_str()))
        .collect();
    explained(error.code(), &given, language(settings))
}

/// The explanation of `code` with the values `fields` in `language`: what happened, why, and
/// what to do.
fn explained(code: &str, fields: &[(&str, &str)], language: Language) -> Option<String> {
    let found = Translator::builtin(language).ok()?.explain(code, fields);
    // A part that needs a value only the message has would show a gap.
    let whole = |part: &str| !part.contains("[missing");
    if !found.known || !whole(&found.what) {
        return None;
    }
    let mut text = format!("{code}: {}", found.what);
    for part in [found.why, found.fix] {
        if whole(&part) {
            text.push('\n');
            text.push_str(&part);
        }
    }
    Some(clean_text(&text, true, crate::MAX_REPORT_BYTES))
}

/// The language of the person: the one chosen in the window, else the one of the terminal, else
/// English.
fn language(settings: &Path) -> Language {
    chosen(settings)
        .or_else(|| of_terminal(&|name| env::var(name).ok()))
        .unwrap_or(Language::En)
}

/// The language chosen in the window, if somebody chose one there.
fn chosen(settings: &Path) -> Option<Language> {
    let settings = easylabs_ir::load(&settings.join(WINDOW_SETTINGS)).ok()?;
    spoken(settings.get("language")?.as_str()?)
}

/// The language that the first of the usual variables of a terminal with something in it names.
fn of_terminal(variable: &dyn Fn(&str) -> Option<String>) -> Option<Language> {
    let tag = ["LC_ALL", "LC_MESSAGES", "LANG"]
        .into_iter()
        .filter_map(variable)
        .find(|value| !matches!(value.trim(), "" | "C" | "POSIX"))?;
    spoken(&tag)
}

/// The language of a tag such as `de`, `de-DE` or `de_AT.UTF-8`, if EasyLabs speaks it.
fn spoken(tag: &str) -> Option<Language> {
    let name = tag.trim().split(['-', '_', '.', '@']).next()?;
    LANGUAGES
        .into_iter()
        .find(|language| language_tag(*language).eq_ignore_ascii_case(name))
}

#[cfg(test)]
mod tests {
    use super::*;
    use easylabs_core::Failure;
    use std::fs;

    /// The error of a run on another machine without a connection, because of `cause`.
    fn goes_on(cause: Option<&str>) -> CoreError {
        CoreError::Worker(Failure {
            cause: cause.map(str::to_owned),
            ..Failure::new("EL-CORE-181", "there is no connection to the run")
        })
    }

    #[test]
    fn what_lies_behind_an_error_is_explained_in_the_language_chosen_in_the_window() {
        let folder = env::temp_dir().join(format!("easylabs-cli-behind-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).unwrap();
        let error = goes_on(Some("EL-REMOTE-121"));
        for language in LANGUAGES {
            let settings = format!("{{\"language\": \"{}\"}}", language_tag(language));
            fs::write(folder.join(WINDOW_SETTINGS), settings).unwrap();
            let expected = Translator::builtin(language)
                .unwrap()
                .explain("EL-REMOTE-121", &[]);
            let said = behind(&error, &folder).unwrap();
            let lines: Vec<&str> = said.lines().collect();
            let first = format!("EL-REMOTE-121: {}", expected.what);
            assert_eq!(lines, [&*first, &*expected.why, &*expected.fix]);
        }
        fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn nothing_is_added_to_an_error_without_a_cause_the_texts_explain() {
        let nowhere = Path::new("no-such-folder");
        for none in [None, Some("EL-UNKNOWN")] {
            assert_eq!(behind(&goes_on(none), nowhere), None, "{none:?}");
        }
        let refused = CoreError::Invalid {
            what: "--on".to_owned(),
            reason: "it is not needed".to_owned(),
        };
        assert_eq!(behind(&refused, nowhere), None);
        // This explanation needs values that only the message has.
        let gaps = explained("EL-REMOTE-056", &[], Language::En).unwrap_or_default();
        assert!(!gaps.contains("[missing"), "{gaps}");
    }

    #[test]
    fn what_an_update_left_is_explained_with_the_file_it_is_about() {
        let error = InstallError::NotUndone {
            path: "easylabs.exe".to_owned(),
            detail: "access denied".to_owned(),
        };
        let said = of_update(&error, Path::new("no-such-folder")).unwrap();
        assert!(said.starts_with("EL-UPDATE-081: "), "{said}");
        for part in ["easylabs.exe", "access denied."] {
            assert!(said.contains(part), "{said}");
        }
        assert_eq!(said.lines().count(), 3, "{said}");
    }

    #[test]
    fn a_missing_graphics_card_is_explained_by_its_own_code() {
        // The message gives the reason. What helps depends on the computer that was to compute,
        // and only the texts say it.
        let missing = CoreError::Worker(Failure::new("EL-API-401", "no usable graphics card"));
        let said = behind(&missing, Path::new("no-such-folder")).unwrap();
        assert!(said.starts_with("EL-API-401: "), "{said}");
        assert!(said.contains("vulkaninfo --summary"), "{said}");
    }

    #[test]
    fn settings_without_a_language_leave_the_choice_to_the_terminal() {
        let folder = env::temp_dir().join(format!("easylabs-cli-chosen-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).unwrap();
        assert_eq!(chosen(&folder), None);
        for text in ["{\"language\": null}", "{\"language\": \"fr\"}", "{}", "{"] {
            fs::write(folder.join(WINDOW_SETTINGS), text).unwrap();
            assert_eq!(chosen(&folder), None, "{text}");
        }
        fs::remove_dir_all(&folder).unwrap();

        let with = |set: &'static [(&'static str, &'static str)]| {
            of_terminal(&move |name| {
                let found = set.iter().find(|(given, _)| *given == name);
                found.map(|(_, value)| (*value).to_owned())
            })
        };
        assert_eq!(with(&[]), None);
        assert_eq!(with(&[("LANG", "de_AT.UTF-8")]), Some(Language::De));
        let plain = with(&[("LC_ALL", "C"), ("LANG", "de")]);
        assert_eq!(plain, Some(Language::De));
        let both = with(&[("LC_ALL", "en_US.UTF-8"), ("LANG", "de_DE")]);
        assert_eq!(both, Some(Language::En));
        assert_eq!(with(&[("LC_ALL", "fr_FR"), ("LANG", "de_DE")]), None);
    }
}
