//! What the built-in texts say about components agrees with the component catalog: an
//! entry of the glossary, or a lesson, may call a component something to install only
//! where the catalog offers it.
//!
//! The catalog is the file `easylabs-components` ships (`catalog/components.json`). An
//! entry there is offered when its files are published (`"availability": "published"`);
//! an entry that is announced only (`"not_yet_available"`) cannot be installed.

use easylabs_learn::{Catalog, Language};
use serde_json::Value;
use std::path::Path;

/// The words by which a text names each entry of the component catalog, in lower case.
/// Every entry of the catalog is named here, so that a new entry cannot be missed.
const NAMES: [(&str, &[&str]); 7] = [
    ("compute.nvidia-cuda", &["cuda"]),
    ("compute.intel-openvino", &["openvino", "npu"]),
    ("compute.amd-rocm", &["rocm"]),
    ("compute.google-colab", &["colab"]),
    ("models.smollm2-135m-instruct", &["smollm2", "smollm"]),
    ("models.qwen2.5-0.5b-instruct", &["qwen"]),
    (
        "data.sample-stories",
        &["sample stories", "beispielgeschichten"],
    ),
];

/// Words that say something can be added or installed, in lower case, in English and in
/// German: a text that holds one of them speaks of installing.
const INSTALLING: [&str; 14] = [
    "install",
    "component",
    "add-on",
    "plug-in",
    "plugin",
    "download",
    "set up in the settings",
    "installier",
    "komponente",
    "zusatz",
    "erweiterung",
    "herunterl",
    "nachrüst",
    "in den einstellungen einricht",
];

/// The component catalog that ships with `easylabs-components`: each entry with whether it
/// can be installed.
fn catalog() -> Vec<(String, bool)> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("easylabs-components")
        .join("catalog")
        .join("components.json");
    let text = std::fs::read_to_string(&path).expect("the component catalog");
    let value: Value = serde_json::from_str(&text).expect("the component catalog is JSON");
    value["entries"]
        .as_array()
        .expect("the catalog lists entries")
        .iter()
        .map(|entry| {
            let id = entry["id"].as_str().expect("an id").to_owned();
            let availability = entry["availability"].as_str().expect("an availability");
            (id, availability == "published")
        })
        .collect()
}

/// Whether `text` (in lower case) names `name` as a word of its own.
fn names(text: &str, name: &str) -> bool {
    text.match_indices(name).any(|(at, _)| {
        let before = text[..at].chars().next_back();
        let after = text[at + name.len()..].chars().next();
        !before.is_some_and(char::is_alphanumeric) && !after.is_some_and(char::is_alphanumeric)
    })
}

/// The components that cannot be installed which `text` (one entry or one lesson, in one
/// language) calls something to install: it speaks of installing and names them.
fn claims(text: &str, offered: &[(String, bool)]) -> Vec<String> {
    let text = text.to_lowercase();
    if !INSTALLING.iter().any(|word| text.contains(word)) {
        return Vec::new();
    }
    NAMES
        .iter()
        .filter(|(id, _)| offered.iter().any(|(other, can)| other == id && !can))
        .filter(|(_, words)| words.iter().any(|word| names(&text, word)))
        .map(|(id, _)| (*id).to_owned())
        .collect()
}

#[test]
fn every_entry_of_the_component_catalog_has_names_here() {
    let offered = catalog();
    let listed: Vec<&str> = offered.iter().map(|(id, _)| id.as_str()).collect();
    let named: Vec<&str> = NAMES.iter().map(|(id, _)| *id).collect();
    let mut sorted_listed = listed.clone();
    sorted_listed.sort_unstable();
    let mut sorted_named = named.clone();
    sorted_named.sort_unstable();
    assert_eq!(
        sorted_listed, sorted_named,
        "the catalog and the names of this test differ"
    );
}

#[test]
fn no_text_calls_a_component_installable_that_the_catalog_does_not_offer() {
    let offered = catalog();
    let content = Catalog::builtin().expect("the built-in content is valid");
    let mut wrong = Vec::new();
    let mut texts = 0;
    for language in [Language::En, Language::De] {
        for entry in &content.glossary().entries {
            texts += 1;
            let text = [&entry.term, &entry.summary, &entry.detail]
                .map(|part| part.get(language))
                .join("\n");
            for id in claims(&text, &offered) {
                wrong.push(format!("glossary entry {} ({language:?}): {id}", entry.id));
            }
        }
    }
    // The lessons, read as they ship or wait to ship: every text of a file, sentence by sentence.
    let content = Path::new(env!("CARGO_MANIFEST_DIR")).join("content");
    let files = ["lessons", "upcoming"].map(|folder| content.join(folder));
    for file in files
        .iter()
        .flat_map(|folder| std::fs::read_dir(folder).expect("the lessons"))
    {
        let path = file.expect("a lesson").path();
        let text = std::fs::read_to_string(&path).expect("a lesson file");
        for sentence in text.split(['.', '\n', '!', '?']) {
            texts += 1;
            for id in claims(sentence, &offered) {
                wrong.push(format!(
                    "lesson {}: {id} in {:?}",
                    path.file_name().unwrap().to_string_lossy(),
                    sentence.trim()
                ));
            }
        }
    }
    assert!(texts > 100, "only {texts} texts");
    assert!(
        wrong.is_empty(),
        "texts that call components installable which the catalog does not offer:\n{}",
        wrong.join("\n")
    );
}

/// The check itself finds a claim, and passes a component the catalog offers.
#[test]
fn the_check_finds_a_claim_and_passes_an_offered_component() {
    let none = vec![("compute.nvidia-cuda".to_owned(), false)];
    let claim = "In EasyLabs, the CUDA path is an optional component that you install.";
    assert_eq!(claims(claim, &none), vec!["compute.nvidia-cuda".to_owned()]);
    let german = "Der CUDA-Weg ist eine optionale Komponente, die du installierst.";
    assert_eq!(
        claims(german, &none),
        vec!["compute.nvidia-cuda".to_owned()]
    );
    assert!(claims("EasyLabs does not compute through CUDA so far.", &none).is_empty());
    let published = vec![("compute.nvidia-cuda".to_owned(), true)];
    assert!(claims(claim, &published).is_empty());
    // A word that only holds the name is not the name.
    assert!(
        claims(
            "an npus2 component",
            &[("compute.intel-openvino".to_owned(), false)]
        )
        .is_empty()
    );
}
