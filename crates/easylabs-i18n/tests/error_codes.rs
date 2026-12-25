//! Every error code of the crates of the workspace has an explanation, in both languages.
//!
//! The codes are read from the source of the crates listed in `common::SOURCES`. A code added
//! later without an explanation makes a test fail with its name, and so does a crate with
//! codes of its own that is not listed.

mod common;

use common::{
    SOURCES, all_assigned_codes, all_mentioned_codes, code_prefixes_in, crates_folder, rust_files,
};
use easylabs_i18n::{LANGUAGES, Language, System, Translator};
use std::{collections::BTreeSet, fs};

fn explained(translator: &Translator<'_>) -> BTreeSet<String> {
    translator.explained_codes().map(str::to_owned).collect()
}

#[test]
fn the_scan_of_the_sources_finds_the_codes_that_are_known() {
    let assigned = all_assigned_codes();
    for known in [
        "EL-IR-001",
        "EL-IR-249",
        "EL-API-001",
        "EL-API-407",
        "EL-CAPS-001",
        "EL-CAPS-107",
        "EL-SCRIPT-001",
        "EL-SCRIPT-021",
        "EL-SCRIPT-030",
        "EL-COMP-001",
        "EL-COMP-605",
        "EL-CMP-001",
        "EL-CMP-028",
        "EL-TOK-001",
        "EL-TOK-112",
        "EL-TOK-201",
        "EL-TOK-216",
        "EL-THEME-001",
        "EL-THEME-110",
        "EL-BLOCKS-001",
        "EL-BLOCKS-022",
        "EL-BLOCKS-027",
        "EL-DATA-001",
        "EL-DATA-111",
        "EL-KIT-001",
        "EL-KIT-002",
        "EL-FORMULA-001",
        "EL-FORMULA-016",
        "EL-FORMULA-023",
        "EL-FORMULA-025",
        "EL-GRAPH-001",
        "EL-GRAPH-401",
        "EL-I18N-001",
        "EL-I18N-009",
        "EL-REMOTE-001",
        "EL-REMOTE-110",
        "EL-WB-001",
        "EL-WB-107",
        "EL-MCP-001",
        "EL-MCP-405",
        "EL-MCP-505",
        "EL-DECODE-001",
        "EL-DECODE-303",
        "EL-WEIGHTS-001",
        "EL-WEIGHTS-029",
        "EL-LEARN-001",
        "EL-LEARN-027",
        "EL-GUI-001",
        "EL-GUI-008",
        "EL-DEVICES-001",
        "EL-DEVICES-408",
        "EL-GVIEW-001",
        "EL-GVIEW-002",
        "EL-LEGACY-001",
        "EL-LEGACY-013",
        "EL-UPDATE-001",
        "EL-UPDATE-043",
        "EL-UPDATE-070",
        "EL-UPDATE-082",
        "EL-CORE-001",
        "EL-CORE-023",
        "EL-CORE-024",
        "EL-CORE-026",
        "EL-WORKER-001",
        "EL-WORKER-011",
        "EL-ENGINE-001",
        "EL-ENGINE-104",
        "EL-ENGINE-203",
        "EL-ENGINE-315",
        "EL-ENGINE-415",
        "EL-ENGINE-517",
        "EL-STD-001",
        "EL-STD-009",
    ] {
        assert!(
            assigned.contains_key(known),
            "the scan did not find {known}"
        );
    }
    for source in &SOURCES {
        let count = assigned
            .keys()
            .filter(|code| code.starts_with(source.prefix))
            .count();
        assert!(count > 0, "the scan found no code of {}", source.folder);
    }
    // What an error carries is found too, in an enum and in the table of a macro.
    assert_eq!(
        assigned["EL-FORMULA-010"],
        ["position", "function", "expected", "found"]
    );
    assert_eq!(assigned["EL-SCRIPT-030"], ["name", "expected", "found"]);
    assert!(assigned["EL-SCRIPT-002"].is_empty());
    let mentioned = all_mentioned_codes();
    assert!(assigned.keys().all(|code| mentioned.contains(code)));
}

#[test]
fn every_crate_with_codes_of_its_own_is_listed() {
    let listed: BTreeSet<&str> = SOURCES.iter().map(|source| source.prefix).collect();
    let mut seen = BTreeSet::new();
    for entry in fs::read_dir(crates_folder()).unwrap() {
        let source = entry.unwrap().path().join("src");
        for path in rust_files(&source) {
            let text = fs::read_to_string(&path).unwrap();
            for prefix in code_prefixes_in(&text) {
                assert!(
                    listed.contains(prefix),
                    "{} has a code that begins with {prefix}, which no crate of the list has",
                    path.display()
                );
                seen.insert(prefix.to_owned());
            }
        }
    }
    assert_eq!(seen.len(), listed.len(), "{seen:?}");
}

#[test]
fn every_code_in_the_sources_has_an_explanation_in_both_languages() {
    let mentioned = all_mentioned_codes();
    assert!(!mentioned.is_empty());
    for language in LANGUAGES {
        let translator = Translator::builtin(language).unwrap();
        let have = explained(&translator);
        let missing: Vec<&String> = mentioned
            .iter()
            .filter(|code| !have.contains(*code))
            .collect();
        assert!(
            missing.is_empty(),
            "{language:?}: these codes have no explanation yet: {missing:?}"
        );
    }
}

#[test]
fn no_explanation_belongs_to_a_code_the_sources_do_not_have() {
    let mentioned = all_mentioned_codes();
    for language in LANGUAGES {
        let translator = Translator::builtin(language).unwrap();
        let stale: Vec<String> = explained(&translator)
            .into_iter()
            .filter(|code| {
                SOURCES.iter().any(|source| code.starts_with(source.prefix))
                    && !mentioned.contains(code)
            })
            .collect();
        assert!(
            stale.is_empty(),
            "{language:?}: these explanations match no code in the sources: {stale:?}"
        );
    }
}

#[test]
fn an_explanation_names_only_fields_its_error_has() {
    for (code, fields) in all_assigned_codes() {
        for language in LANGUAGES {
            let translator = Translator::builtin(language).unwrap();
            let placeholders = translator
                .error_placeholders(&code)
                .unwrap_or_else(|| panic!("{language:?}: {code} has no explanation"));
            let unknown: Vec<&String> = placeholders
                .iter()
                .filter(|name| name.as_str() != "code" && !fields.contains(name))
                .collect();
            assert!(
                unknown.is_empty(),
                "{language:?}: the explanation of {code} uses {unknown:?}, \
                 but the error has only the fields {fields:?}"
            );
        }
    }
}

/// Every language on every system.
fn everywhere() -> impl Iterator<Item = (Language, System)> {
    LANGUAGES
        .into_iter()
        .flat_map(|language| System::ALL.map(|system| (language, system)))
}

/// What only one system has: names of its folders, menus, programs and settings.
#[test]
fn an_explanation_sends_nobody_to_what_only_another_system_has() {
    let windows = [
        (
            Language::En,
            [
                "Controlled folder access",
                "right-click",
                "“Properties”",
                "“Read-only”",
                "as administrator",
                "Program Files",
                "ZIP",
                "Extract All",
                "Notepad",
                ".exe",
                "OneDrive",
                "Optional features",
            ],
        ),
        (
            Language::De,
            [
                "Überwachte Ordnerzugriff",
                "rechten Maustaste",
                "„Eigenschaften“",
                "„Schreibgeschützt“",
                "als Administrator",
                "Häkchen",
                "ZIP",
                "Alle extrahieren",
                "Notepad",
                ".exe",
                "OneDrive",
                "Optionale Features",
            ],
        ),
    ];
    for (language, words) in windows {
        let translator = Translator::builtin(language).unwrap();
        for word in words {
            let naming = |system: System| -> Vec<&str> {
                let says = |code: &&str| {
                    let said = translator.explain_on(system, code, &[]);
                    said.to_string().contains(word)
                };
                translator.explained_codes().filter(says).collect()
            };
            assert!(!naming(System::Windows).is_empty(), "{language:?}: {word}");
            for system in [System::Linux, System::MacOs] {
                let codes = naming(system);
                assert!(
                    codes.is_empty(),
                    "{language:?}, {system:?}: {word}: {codes:?}"
                );
            }
        }
    }
}

#[test]
fn every_explanation_reads_complete_when_all_fields_are_given() {
    for (code, fields) in all_assigned_codes() {
        let values: Vec<(String, String)> = fields
            .iter()
            .map(|name| (name.clone(), format!("<{name}>")))
            .collect();
        let given: Vec<(&str, &str)> = values
            .iter()
            .map(|(name, value)| (name.as_str(), value.as_str()))
            .collect();
        for (language, system) in everywhere() {
            let translator = Translator::builtin(language).unwrap();
            let explanation = translator.explain_on(system, &code, &given);
            let place = format!("{language:?}, {system:?}");
            assert!(explanation.known, "{place}: {code} counts as unknown");
            assert_eq!(explanation.code, code);
            let parts = [&explanation.what, &explanation.why, &explanation.fix];
            for part in parts {
                assert!(
                    part.chars().count() >= 20,
                    "{place}: a part of {code} is too short: {part:?}"
                );
                assert!(
                    !part.contains("[missing") && !part.contains('{') && !part.contains('}'),
                    "{place}: a part of {code} has a gap or a stray brace: {part:?}"
                );
            }
            assert!(
                explanation.what != explanation.why
                    && explanation.why != explanation.fix
                    && explanation.what != explanation.fix,
                "{place}: the three parts of {code} are not three different texts"
            );
        }
    }
}

#[test]
fn the_two_languages_explain_the_same_codes_with_the_same_fields() {
    let english = Translator::builtin(LANGUAGES[0]).unwrap();
    let german = Translator::builtin(LANGUAGES[1]).unwrap();
    assert_eq!(explained(&english), explained(&german));
    for code in english.explained_codes() {
        assert_eq!(
            english.error_placeholders(code),
            german.error_placeholders(code),
            "{code}"
        );
    }
}
