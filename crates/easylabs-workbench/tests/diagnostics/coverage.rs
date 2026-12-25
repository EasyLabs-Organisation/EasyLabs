//! Which codes the presentation explains, and that the explanations it adds are for codes
//! that exist.

use crate::common::typed_failures;
use easylabs_i18n::Language;
use easylabs_workbench::{diagnostic_texts, present};
use std::{collections::BTreeSet, fs, path::Path};

/// The codes an explanation of this crate is written for: the crates they belong to.
const OWN_PREFIXES: [(&str, &str); 3] = [
    ("EL-GRAPH-", "../easylabs-graph-model/src"),
    ("EL-COMP-", "../easylabs-components/src"),
    ("EL-WB-", "src"),
];

fn codes_in_sources(folder: &Path) -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    let mut folders = vec![folder.to_owned()];
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(&folder).expect("a source folder can be read") {
            let path = entry.expect("an entry can be read").path();
            if path.is_dir() {
                folders.push(path);
            } else if path.extension().is_some_and(|extension| extension == "rs") {
                let text = fs::read_to_string(&path).expect("a source file can be read");
                for piece in text.split('"') {
                    let is_code = piece.starts_with("EL-")
                        && piece.len() >= 9
                        && piece.rsplit('-').next().is_some_and(|number| {
                            number.len() == 3 && number.bytes().all(|b| b.is_ascii_digit())
                        });
                    if is_code {
                        found.insert(piece.to_owned());
                    }
                }
            }
        }
    }
    found
}

#[test]
fn every_explanation_written_here_is_for_a_code_that_exists() {
    let texts = diagnostic_texts().expect("the texts load");
    let translator = texts.translator(Language::En);
    let explained: Vec<&str> = translator.explained_codes().collect();
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    for (prefix, folder) in OWN_PREFIXES {
        let existing = codes_in_sources(&root.join(folder));
        let mine: Vec<&&str> = explained
            .iter()
            .filter(|code| code.starts_with(prefix))
            .collect();
        assert!(!mine.is_empty(), "{prefix}");
        for code in mine {
            assert!(existing.contains(*code), "{code} is not a code of {folder}");
        }
    }
}

#[test]
fn every_code_of_the_workbench_the_user_can_meet_is_explained() {
    let texts = diagnostic_texts().expect("the texts load");
    let translator = texts.translator(Language::En);
    let explained: BTreeSet<&str> = translator.explained_codes().collect();
    for code in [
        "EL-WB-001",
        "EL-WB-004",
        "EL-WB-005",
        "EL-WB-006",
        "EL-WB-007",
        "EL-WB-008",
        "EL-WB-009",
        "EL-WB-010",
        "EL-WB-011",
        "EL-WB-012",
        "EL-WB-013",
        "EL-WB-031",
        "EL-WB-101",
        "EL-WB-102",
        "EL-WB-103",
        "EL-WB-104",
        "EL-WB-105",
        "EL-WB-106",
        "EL-WB-107",
    ] {
        assert!(explained.contains(code), "{code}");
    }
}

#[test]
fn the_codes_of_the_graph_editor_are_all_explained() {
    let texts = diagnostic_texts().expect("the texts load");
    let translator = texts.translator(Language::En);
    for number in 1..=7 {
        let code = format!("EL-GRAPH-{number:03}");
        assert!(translator.error_placeholders(&code).is_some(), "{code}");
    }
}

/// Lists the codes the typed paths explain; run with `--nocapture` to read it.
#[test]
fn the_codes_that_are_covered_are_listed() {
    let covered: BTreeSet<String> = typed_failures()
        .iter()
        .map(|failure| present(failure).code)
        .collect();
    println!("covered typed codes ({}): {covered:?}", covered.len());
    assert!(covered.len() >= 40, "only {} codes", covered.len());
}
