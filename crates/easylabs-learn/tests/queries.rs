//! Questions the window asks: which lesson next, which ones are locked and why, and what a
//! word, a block or an error code means.

mod common;

use common::{FakeApp, lesson};
use easylabs_learn::{Catalog, Language, Progress};

fn catalog() -> Catalog {
    Catalog::from_sources(
        easylabs_learn::builtin_glossary_source(),
        &[
            ("a.toml", &lesson("one", "[]")),
            ("b.toml", &lesson("two", "[\"one\"]")),
            ("c.toml", &lesson("three", "[]")),
            ("d.toml", &lesson("four", "[\"two\", \"three\"]")),
        ],
    )
    .expect("valid")
}

fn finish(progress: &mut Progress, catalog: &Catalog, id: &str) {
    progress.confirm(catalog, id, "read").expect("read");
    progress.confirm(catalog, id, "words").expect("words");
    let app = FakeApp {
        finished: Some(1),
        ..FakeApp::default()
    };
    progress
        .check_task(catalog, id, "train", &app)
        .expect("train");
    progress.answer(catalog, id, "quiz", &[0]).expect("quiz");
}

fn next(catalog: &Catalog, progress: &Progress) -> Option<String> {
    catalog
        .next_lesson(progress)
        .map(|lesson| lesson.id.clone())
}

#[test]
fn the_next_lesson_is_the_first_open_one_and_a_started_one_comes_first() {
    let catalog = catalog();
    let mut progress = Progress::new();
    assert_eq!(next(&catalog, &progress).as_deref(), Some("one"));
    progress
        .confirm(&catalog, "three", "read")
        .expect("start three");
    assert_eq!(
        next(&catalog, &progress).as_deref(),
        Some("three"),
        "a lesson that was begun is finished first"
    );
    finish(&mut progress, &catalog, "three");
    assert_eq!(next(&catalog, &progress).as_deref(), Some("one"));
    finish(&mut progress, &catalog, "one");
    assert_eq!(next(&catalog, &progress).as_deref(), Some("two"));
    finish(&mut progress, &catalog, "two");
    assert_eq!(next(&catalog, &progress).as_deref(), Some("four"));
    finish(&mut progress, &catalog, "four");
    assert_eq!(next(&catalog, &progress), None);
}

#[test]
fn locked_lessons_name_what_is_missing_in_the_chosen_language() {
    let catalog = catalog();
    let mut progress = Progress::new();
    let locked = catalog.locked(&progress, Language::De);
    let ids: Vec<&str> = locked.iter().map(|lock| lock.id).collect();
    assert_eq!(ids, ["two", "four"]);
    assert_eq!(locked[0].title, "Titel von two");
    assert_eq!(locked[0].missing, [("one", "Titel von one")]);
    assert_eq!(
        locked[1].missing,
        [("two", "Titel von two"), ("three", "Titel von three")]
    );
    assert!(catalog.is_locked("four", &progress));
    assert!(!catalog.is_locked("one", &progress));

    finish(&mut progress, &catalog, "one");
    let locked = catalog.locked(&progress, Language::En);
    assert_eq!(locked.len(), 1);
    assert_eq!(locked[0].id, "four");
    assert_eq!(
        locked[0].missing,
        [("two", "Title of two"), ("three", "Title of three")]
    );
    finish(&mut progress, &catalog, "two");
    let locked = catalog.locked(&progress, Language::En);
    assert_eq!(locked[0].missing, [("three", "Title of three")]);
}

#[test]
fn the_glossary_is_searched_without_regard_to_case_or_umlaut_spelling() {
    let catalog = Catalog::builtin().expect("built in");
    let terms = |query: &str, language: Language| -> Vec<String> {
        catalog
            .search_glossary(query, language)
            .iter()
            .map(|view| view.term.to_owned())
            .collect()
    };
    for query in [
        "überanpassung",
        "UEBERANPASSUNG",
        "Ueberanpassung",
        "ÜBERANPASSUNG",
    ] {
        assert_eq!(
            terms(query, Language::De).first().map(String::as_str),
            Some("Überanpassung"),
            "{query}"
        );
    }
    assert_eq!(
        terms("kontextlaenge", Language::De)
            .first()
            .map(String::as_str),
        Some("Kontextlänge")
    );
    assert_eq!(
        terms("Kontextlänge", Language::De)
            .first()
            .map(String::as_str),
        Some("Kontextlänge")
    );
    assert_eq!(
        terms("OVERFITTING", Language::En)
            .first()
            .map(String::as_str),
        Some("Overfitting")
    );
    let loss = terms("loss", Language::En);
    assert_eq!(
        loss.first().map(String::as_str),
        Some("Loss"),
        "an exact term comes first"
    );
    assert!(loss.iter().any(|term| term == "Loss curve"));
    assert_eq!(
        terms("loss", Language::De).first().map(String::as_str),
        Some("Verlust"),
        "the English word finds the German entry, shown in German"
    );
    assert!(terms("   ", Language::En).is_empty());
    assert!(terms("xyzzy-nothing", Language::En).is_empty());
}

#[test]
fn a_search_finds_words_in_the_explanations_after_the_terms() {
    let catalog = Catalog::builtin().expect("built in");
    let hits = catalog.search_glossary("backpropagation", Language::En);
    assert_eq!(hits.first().map(|view| view.id), Some("gradient"));
}

/// EasyLabs says block in the graph too. Whoever knows the word from elsewhere finds the entry.
#[test]
fn the_word_node_leads_to_the_entry_on_blocks() {
    let catalog = Catalog::builtin().expect("built in");
    for (word, language) in [("node", Language::En), ("Knoten", Language::De)] {
        let hits = catalog.search_glossary(word, language);
        let first = hits.first().map(|view| view.id);
        assert_eq!(first, Some("block"), "{word}");
        let graph = hits.iter().find(|view| view.id == "graph");
        assert!(graph.is_some(), "{word} is explained at the graph as well");
    }
}

#[test]
fn what_is_this_for_a_block_and_for_an_error_code() {
    let catalog = Catalog::builtin().expect("built in");
    let linear = catalog
        .term_for_block("std.linear", Language::De)
        .expect("std.linear has an entry");
    assert_eq!(linear.id, "linear-layer");
    assert_eq!(linear.term, "Lineare Schicht");
    assert!(linear.summary.starts_with("Eine Schicht"));
    assert_eq!(
        catalog
            .term_for_block("std.cosine", Language::En)
            .map(|view| view.id),
        Some("learning-rate-schedule")
    );
    assert!(
        catalog
            .term_for_block("std.unknown", Language::En)
            .is_none()
    );

    let finite = catalog
        .term_for_code("EL-API-404", Language::En)
        .expect("a loss that is not finite");
    assert_eq!(finite.id, "not-finite-value");
    assert_eq!(finite.term, "Not-finite value");
    assert!(catalog.term_for_code("EL-NOPE-001", Language::En).is_none());
}

#[test]
fn a_term_shows_its_group_and_related_entries_in_the_chosen_language() {
    let catalog = Catalog::builtin().expect("built in");
    let tensor = catalog.term("tensor", Language::De).expect("tensor");
    assert_eq!(tensor.group, "Zahlen und Formen");
    assert_eq!(
        tensor.see_also,
        [
            ("shape", "Form"),
            ("data-type", "Datentyp"),
            ("parameter", "Parameter")
        ]
    );
    assert!(catalog.term("nothing", Language::De).is_none());
}
