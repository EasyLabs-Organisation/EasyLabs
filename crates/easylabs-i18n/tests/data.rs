//! The text files that ship with the crate.

use easylabs_i18n::{LANGUAGES, Language, Texts, Translator};
use std::{collections::BTreeSet, fs, path::Path};

fn locale_file(name: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("locales")
        .join(name);
    fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("cannot read {}: {error}", path.display()))
}

fn translators() -> (Translator<'static>, Translator<'static>) {
    (
        Translator::builtin(Language::En).unwrap(),
        Translator::builtin(Language::De).unwrap(),
    )
}

#[test]
fn the_built_in_texts_load() {
    Texts::builtin().unwrap();
    // The text that is embedded is the text of the files.
    Texts::from_sources(&locale_file("en.toml"), &locale_file("de.toml")).unwrap();
}

#[test]
fn both_languages_have_the_same_keys() {
    let (english, german) = translators();
    let keys = |translator: &Translator<'_>| -> BTreeSet<String> {
        translator.keys().map(str::to_owned).collect()
    };
    assert_eq!(keys(&english), keys(&german));
    let plurals = |translator: &Translator<'_>| -> BTreeSet<String> {
        translator.plural_keys().map(str::to_owned).collect()
    };
    assert_eq!(plurals(&english), plurals(&german));
    assert!(
        keys(&english).len() >= INTERFACE_KEYS.len(),
        "fewer texts than the interface needs: {}",
        keys(&english).len()
    );
}

#[test]
fn both_languages_have_the_same_placeholders_for_every_key() {
    let (english, german) = translators();
    for key in english.keys().chain(english.plural_keys()) {
        assert_eq!(
            english.placeholders(key),
            german.placeholders(key),
            "placeholders of {key}"
        );
    }
    for code in english.explained_codes() {
        assert_eq!(
            english.error_placeholders(code),
            german.error_placeholders(code),
            "placeholders of {code}"
        );
    }
}

#[test]
fn every_text_without_placeholders_reads_as_text() {
    for language in LANGUAGES {
        let translator = Translator::builtin(language).unwrap();
        for key in translator.keys() {
            if translator.placeholders(key) == Some(Vec::new()) {
                let text = translator.try_format(key, &[]).unwrap();
                assert!(
                    !text.trim().is_empty() && text == text.trim(),
                    "{language:?}: {key} is empty or has spaces at its ends: {text:?}"
                );
            }
        }
    }
}

/// The texts the interface relies on. A translator who removes one breaks this test.
const INTERFACE_KEYS: &[&str] = &[
    "app.name",
    "app.tagline",
    "area.start",
    "area.design",
    "area.data",
    "area.train",
    "area.compare",
    "area.library",
    "area_hint.start",
    "area_hint.design",
    "area_hint.data",
    "area_hint.train",
    "area_hint.compare",
    "area_hint.library",
    "window.try_out",
    "action.new",
    "action.open",
    "action.save",
    "action.undo",
    "action.redo",
    "action.cancel",
    "action.resume",
    "action.pause",
    "action.start_run",
    "action.create_variant",
    "action.discard_variant",
    "action.check_updates",
    "action.install",
    "action.remove",
    "action.close",
    "action.retry",
    "action.show_details",
    "action.hide_details",
    "component_state.not_installed",
    "component_state.downloading",
    "component_state.installed",
    "component_state.update_available",
    "component_state.not_suitable",
    "component_state_hint.not_installed",
    "component_state_hint.downloading",
    "component_state_hint.installed",
    "component_state_hint.update_available",
    "component_state_hint.not_suitable",
    "component_category.compute",
    "component_category.models",
    "component_category.data",
    "component_category.extensions",
    "profile.learning",
    "profile.standard",
    "profile.free",
    "profile_hint.learning",
    "profile_hint.standard",
    "profile_hint.free",
    "profile_note.cap",
    "profile_note.free_confirm",
    "block_values.reference",
    "block_values.recomputed",
    "block_values.consistent_only",
    "block_values_hint.reference",
    "block_values_hint.recomputed",
    "block_values_hint.consistent_only",
    "block_origin.confirmed",
    "block_origin.confirmed_in_project",
    "block_origin.not_confirmed",
    "block_origin.unknown",
    "block_origin.other_source",
    "block_origin.converted",
    "block_origin.other_params",
    "proposal_origin.recorded",
    "proposal_origin.not_recorded",
    "proposal_origin_hint.recorded",
    "proposal_origin_hint.not_recorded",
    "interrupted_change.title",
    "interrupted_change.hint",
    "interrupted_change.as_before",
    "interrupted_change.changed",
    "interrupted_change.changed_since",
    "interrupted_change.unreadable",
    "empty.start",
    "empty.design",
    "empty.data",
    "empty.train",
    "empty.compare",
    "empty.library",
    "empty.try_out",
    "view_state.loading",
    "view_state.failed",
    "view_state.empty",
    "run_state.running",
    "run_state.paused",
    "run_state.finished",
    "run_state.cancelled",
    "run_state.failed",
    "run_state.incomplete",
    "error_part.what",
    "error_part.why",
    "error_part.fix",
    "error_part.details",
];

#[test]
fn the_texts_of_the_interface_exist_in_both_languages() {
    for language in LANGUAGES {
        let translator = Translator::builtin(language).unwrap();
        for key in INTERFACE_KEYS {
            assert!(
                translator.placeholders(key).is_some(),
                "{language:?}: the text {key} is missing"
            );
        }
        for key in [
            "steps",
            "runs",
            "nodes",
            "blocks",
            "parameters",
            "projects",
            "models",
            "datasets",
        ] {
            assert!(
                translator.plural_keys().any(|plural| plural == key),
                "{language:?}: the plural {key} is missing"
            );
        }
    }
}

#[test]
fn the_six_areas_and_the_try_window_have_their_names() {
    let (english, german) = translators();
    let names = |translator: &Translator<'_>| -> Vec<String> {
        ["start", "design", "data", "train", "compare", "library"]
            .iter()
            .map(|area| translator.text(&format!("area.{area}")))
            .collect()
    };
    assert_eq!(
        names(&english),
        ["Start", "Design", "Data", "Train", "Compare", "Library"]
    );
    assert_eq!(
        names(&german),
        [
            "Start",
            "Entwerfen",
            "Daten",
            "Trainieren",
            "Vergleichen",
            "Bibliothek"
        ]
    );
    assert_eq!(english.text("window.try_out"), "Try it");
    assert_eq!(german.text("window.try_out"), "Ausprobieren");
}

#[test]
fn the_usual_actions_have_their_names() {
    let (english, german) = translators();
    let expected = [
        ("new", "New", "Neu"),
        ("open", "Open", "Öffnen"),
        ("save", "Save", "Speichern"),
        ("undo", "Undo", "Rückgängig"),
        ("redo", "Redo", "Wiederholen"),
        ("cancel", "Cancel", "Abbrechen"),
        ("resume", "Resume", "Fortsetzen"),
        ("create_variant", "Create variant", "Variante anlegen"),
        ("check_updates", "Check for updates", "Nach Updates suchen"),
    ];
    for (action, in_english, in_german) in expected {
        assert_eq!(english.text(&format!("action.{action}")), in_english);
        assert_eq!(german.text(&format!("action.{action}")), in_german);
    }
}

#[test]
fn the_states_of_a_component_follow_the_design() {
    let (english, german) = translators();
    assert_eq!(
        english.text("component_state.not_installed"),
        "Not installed"
    );
    assert_eq!(
        german.text("component_state.not_installed"),
        "Nicht installiert"
    );
    assert_eq!(english.text("component_state.installed"), "Installed");
    assert_eq!(german.text("component_state.installed"), "Installiert");
    assert_eq!(
        english.text("component_state.update_available"),
        "Update available"
    );
    assert_eq!(
        german.text("component_state.update_available"),
        "Update verfügbar"
    );
    assert!(
        english
            .text("component_state.not_suitable")
            .contains("computer")
    );
    assert!(
        german
            .text("component_state.not_suitable")
            .contains("Rechner")
    );
    assert_eq!(
        english.format("component_state.downloading", &[("percent", "42")]),
        "Downloading… 42 %"
    );
    assert_eq!(
        german.format("component_state.downloading", &[("percent", "42")]),
        "Wird heruntergeladen … 42 %"
    );
}

#[test]
fn each_safety_profile_has_a_name_and_an_explaining_sentence() {
    let (english, german) = translators();
    for translator in [&english, &german] {
        for profile in ["learning", "standard", "free"] {
            let name = translator.text(&format!("profile.{profile}"));
            let hint = translator.text(&format!("profile_hint.{profile}"));
            assert!(!name.is_empty() && name.chars().count() < 20, "{name}");
            assert!(hint.chars().count() > 30 && hint.ends_with('.'), "{hint}");
        }
    }
    assert_eq!(german.text("profile.learning"), "Lernen");
    assert_eq!(german.text("profile.standard"), "Standard");
    assert_eq!(german.text("profile.free"), "Frei");
}

#[test]
fn every_area_has_an_empty_state_that_says_how_to_go_on() {
    for language in LANGUAGES {
        let translator = Translator::builtin(language).unwrap();
        for area in [
            "start", "design", "data", "train", "compare", "library", "try_out",
        ] {
            let text = translator.text(&format!("empty.{area}"));
            assert!(
                text.chars().count() > 30,
                "{language:?}: empty.{area}: {text}"
            );
        }
    }
}

/// Texts that name a user folder or a person.
const PATH_MARKERS: &[&str] = &[
    "\\Users\\",
    "/Users/",
    "/home/",
    "AppData",
    "~/",
    "%USERPROFILE%",
    "$HOME",
];

#[test]
fn no_text_contains_a_user_path() {
    for name in ["en.toml", "de.toml"] {
        let text = locale_file(name);
        for marker in PATH_MARKERS {
            assert!(!text.contains(marker), "{name} contains {marker}");
        }
        for (number, line) in text.lines().enumerate() {
            let bytes = line.as_bytes();
            let drive = bytes.windows(3).any(|window| {
                window[0].is_ascii_alphabetic()
                    && window[1] == b':'
                    && (window[2] == b'\\' || window[2] == b'/')
            });
            assert!(!drive, "{name}, line {}: a drive path: {line}", number + 1);
        }
    }
}

#[test]
fn the_german_texts_address_the_reader_with_du() {
    let text = locale_file("de.toml");
    // "Sie" can also mean "she" or "they", so only the signs of the formal address count.
    for formal in [
        " Ihre",
        " Ihr ",
        " Ihnen",
        "en Sie ",
        "Sie können",
        "Sie müssen",
        "Sie haben",
        "Sie sind",
        "Sie möchten",
        "Sie wollen",
    ] {
        assert!(!text.contains(formal), "the formal form {formal:?} is used");
    }
}

#[test]
fn no_german_text_was_left_in_english() {
    let text = locale_file("de.toml");
    for line in text
        .lines()
        .filter(|line| !line.trim_start().starts_with('#'))
    {
        let Some((_, value)) = line.split_once(" = ") else {
            continue;
        };
        for word in [
            " the ", " and ", " is ", " are ", " of ", " your ", " you ", " with ", " not ",
        ] {
            assert!(!value.contains(word), "an English word {word:?} in: {line}");
        }
    }
}

#[test]
fn the_files_say_how_to_translate_them() {
    for name in ["en.toml", "de.toml"] {
        let text = locale_file(name);
        assert!(
            text.starts_with('#'),
            "{name} starts with an explaining comment"
        );
        assert!(
            text.contains("{name}") || text.contains("placeholder"),
            "{name}"
        );
    }
}
