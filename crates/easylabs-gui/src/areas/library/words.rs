//! The texts of the area Library: its own text files (`locales/library.*.toml`) first,
//! then the texts of the window and of EasyLabs.

use crate::UiTexts;
use easylabs_i18n::{Explanation, I18nError, Language, Texts, Translator};
use std::sync::OnceLock;

/// The English texts of the area, embedded when the crate is built.
const ENGLISH: &str = include_str!("../../../locales/library.en.toml");
/// The German texts of the area, embedded when the crate is built.
const GERMAN: &str = include_str!("../../../locales/library.de.toml");

/// The texts of the area in both languages, read and checked once.
pub(crate) fn library_texts() -> Result<&'static Texts, I18nError> {
    static TEXTS: OnceLock<Result<Texts, I18nError>> = OnceLock::new();
    TEXTS
        .get_or_init(|| Texts::from_sources(ENGLISH, GERMAN))
        .as_ref()
        .map_err(Clone::clone)
}

/// The texts of the area in the language of the window, chosen anew each frame so that a
/// change of language shows at once.
#[derive(Clone, Copy)]
pub(crate) struct Words<'a> {
    own: Translator<'static>,
    /// The texts of EasyLabs alone. The window explains some codes with texts of the
    /// workbench that need no values; the area has the typed errors and their values.
    easylabs: Translator<'static>,
    window: &'a UiTexts,
}

impl<'a> Words<'a> {
    /// The texts in the language of `window`.
    pub(crate) fn new(window: &'a UiTexts) -> Result<Self, I18nError> {
        let own = library_texts()?.translator(window.language());
        let easylabs = Translator::builtin(window.language())?;
        Ok(Self {
            own,
            easylabs,
            window,
        })
    }

    /// The language of the texts.
    pub(crate) fn language(&self) -> Language {
        self.window.language()
    }

    /// The text `key` of the area.
    pub(crate) fn t(&self, key: &str) -> String {
        self.own.text(key)
    }

    /// The text `key` of the area with its placeholders filled in.
    pub(crate) fn f(&self, key: &str, args: &[(&str, &str)]) -> String {
        self.own.format(key, args)
    }

    /// The plural text `key` of the area for `count`.
    pub(crate) fn n(&self, key: &str, count: u64, args: &[(&str, &str)]) -> String {
        self.own.plural(key, count, args)
    }

    /// The text `key` that EasyLabs shares between the window and its tools (for example
    /// the names of the states of the library), with its placeholders filled in.
    pub(crate) fn g(&self, key: &str, args: &[(&str, &str)]) -> String {
        self.window.general().format(key, args)
    }

    /// The text `key` of the window outside the area, such as the label of a button there.
    pub(crate) fn shell(&self, key: &str) -> String {
        self.window.text(key)
    }

    /// The explanation of the error `code`: from the texts of EasyLabs if they know it,
    /// with the values of the error, else from the texts of the area, which explain the
    /// codes of the library and those of other crates that EasyLabs has no text for yet.
    pub(crate) fn explain(&self, code: &str, fields: &[(&str, &str)]) -> Explanation {
        let general = self.easylabs.explain(code, fields);
        if general.known {
            return general;
        }
        let own = self.own.explain(code, fields);
        if own.known {
            own
        } else {
            self.window.general().explain(code, fields)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_texts_of_the_area_load_in_both_languages() {
        let english = UiTexts::new(Language::En).unwrap();
        let german = UiTexts::new(Language::De).unwrap();
        assert_eq!(
            Words::new(&english).unwrap().t("section.components"),
            "Components"
        );
        assert_eq!(
            Words::new(&german).unwrap().t("section.components"),
            "Komponenten"
        );
    }

    #[test]
    fn every_error_of_the_library_is_explained_as_its_own() {
        use super::super::error::LibraryError;
        // A code another part of the window uses as well would show that part's text.
        let errors = [
            (
                LibraryError::SettingsUnreadable {
                    detail: "x".to_owned(),
                },
                "library.json",
            ),
            (
                LibraryError::SettingsNotSaved {
                    detail: "x".to_owned(),
                },
                "library.json",
            ),
            (
                LibraryError::PreviewFailed {
                    id: "entry-x".to_owned(),
                    detail: "x".to_owned(),
                },
                "entry-x",
            ),
            (
                LibraryError::AddressRefused {
                    address: "x".to_owned(),
                },
                "http",
            ),
        ];
        for language in [Language::En, Language::De] {
            let window = UiTexts::new(language).unwrap();
            let words = Words::new(&window).unwrap();
            for (error, word) in &errors {
                let fields = error.fields();
                let fields: Vec<(&str, &str)> = fields
                    .iter()
                    .map(|(name, value)| (*name, value.as_str()))
                    .collect();
                let shown = words.explain(error.code(), &fields);
                let text = format!("{} {} {}", shown.what, shown.why, shown.fix);
                assert!(
                    shown.known && text.contains(word),
                    "{language:?} {}: {text}",
                    error.code()
                );
            }
        }
    }

    #[test]
    fn codes_without_a_text_of_easylabs_are_explained_by_the_area() {
        let german = UiTexts::new(Language::De).unwrap();
        let words = Words::new(&german).unwrap();
        let known = words.explain(
            "EL-COMP-309",
            &[("path", "a"), ("found", "1"), ("expected", "2")],
        );
        assert!(known.known && known.what.contains("„a“"), "{known:?}");
        for code in [
            "EL-COMP-312",
            "EL-COMP-313",
            "EL-COMP-314",
            "EL-COMP-315",
            "EL-COMP-316",
            "EL-COMP-406",
            "EL-COMP-407",
            "EL-GUI-301",
            "EL-GUI-302",
            "EL-GUI-303",
            "EL-GUI-304",
            "EL-DEVICES-004",
            "EL-DEVICES-005",
            "EL-DEVICES-008",
        ] {
            let explanation = words.explain(code, &[]);
            assert!(explanation.known, "{code} has a text");
        }
    }

    /// The sources of the area, read when the tests are built.
    const SOURCES: [(&str, &str); 31] = [
        ("change_view.rs", include_str!("change_view.rs")),
        ("entry_actions.rs", include_str!("entry_actions.rs")),
        ("entry_view.rs", include_str!("entry_view.rs")),
        ("error.rs", include_str!("error.rs")),
        ("failure.rs", include_str!("failure.rs")),
        ("fit.rs", include_str!("fit.rs")),
        ("handle.rs", include_str!("handle.rs")),
        ("list_view.rs", include_str!("list_view.rs")),
        ("machine_detail.rs", include_str!("machine_detail.rs")),
        ("machine_reasons.rs", include_str!("machine_reasons.rs")),
        ("machine_settings.rs", include_str!("machine_settings.rs")),
        ("machine_view.rs", include_str!("machine_view.rs")),
        ("open_data/cards.rs", include_str!("open_data/cards.rs")),
        ("open_data/detail.rs", include_str!("open_data/detail.rs")),
        ("open_data/mod.rs", include_str!("open_data/mod.rs")),
        ("open_data/side.rs", include_str!("open_data/side.rs")),
        ("open_data/work.rs", include_str!("open_data/work.rs")),
        ("own_blocks/create.rs", include_str!("own_blocks/create.rs")),
        ("own_blocks/detail.rs", include_str!("own_blocks/detail.rs")),
        ("own_blocks/list.rs", include_str!("own_blocks/list.rs")),
        ("own_blocks/mod.rs", include_str!("own_blocks/mod.rs")),
        ("mod.rs", include_str!("mod.rs")),
        ("numbers.rs", include_str!("numbers.rs")),
        ("preview.rs", include_str!("preview.rs")),
        ("settings.rs", include_str!("settings.rs")),
        ("shown.rs", include_str!("shown.rs")),
        ("side_work.rs", include_str!("side_work.rs")),
        ("take_model.rs", include_str!("take_model.rs")),
        ("widgets.rs", include_str!("widgets.rs")),
        ("words.rs", include_str!("words.rs")),
        ("work.rs", include_str!("work.rs")),
    ];

    /// Whether a literal that looks like a key names something else: an id of a widget or of
    /// a block, a file, an example host or a number written out.
    fn names_something_else(text: &str) -> bool {
        text.starts_with("easylabs.")
            || text.starts_with("std.")
            || text.starts_with("my.")
            || text.starts_with(|c: char| c.is_ascii_digit())
            || text.ends_with(".rs")
            || text.ends_with(".json")
            || text.contains("example")
    }

    /// The string literals of `source` that look like a key: lower-case words joined by dots.
    fn key_like(source: &str) -> Vec<String> {
        source
            .split('"')
            .skip(1)
            .step_by(2)
            .filter(|text| {
                text.contains('.')
                    && !text.starts_with('.')
                    && !text.ends_with('.')
                    && !text.contains("..")
                    && text.chars().all(|c| {
                        c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '.'
                    })
            })
            .map(str::to_owned)
            .collect()
    }

    #[test]
    fn every_key_named_in_the_sources_has_a_text_in_both_languages() {
        let mut missing = Vec::new();
        for language in [Language::En, Language::De] {
            let window = UiTexts::new(language).unwrap();
            let words = Words::new(&window).unwrap();
            for (file, source) in SOURCES {
                for key in key_like(source) {
                    if names_something_else(&key) {
                        continue;
                    }
                    let own = words.t(&key);
                    let shell = window.text(&key);
                    if own.starts_with("[missing text") && shell.starts_with("[missing text") {
                        missing.push(format!("{language:?} {file}: {key}"));
                    }
                }
            }
        }
        assert!(missing.is_empty(), "keys without a text: {missing:#?}");
    }
}
