//! Loading refuses texts that are not complete, consistent or well formed.

use easylabs_i18n::{I18nError, Language, System, Texts};

const BASE: &str = r#"
[error_unknown]
what = "Something went wrong ({code})."
why = "The program does not know this code."
fix = "Report it."
"#;

fn load(english: &str, german: &str) -> Result<Texts, I18nError> {
    Texts::from_sources(&format!("{BASE}{english}"), &format!("{BASE}{german}"))
}

fn code_of(result: Result<Texts, I18nError>) -> &'static str {
    result.expect_err("loading should have been refused").code()
}

#[test]
fn a_matching_pair_loads() {
    let texts = load(
        "[area]\nstart = \"Start\"\n[plural.steps]\none = \"{count} step\"\nother = \"{count} steps\"\n",
        "[area]\nstart = \"Start\"\n[plural.steps]\none = \"{count} Schritt\"\nother = \"{count} Schritte\"\n",
    )
    .unwrap();
    assert_eq!(texts.translator(Language::De).text("area.start"), "Start");
}

#[test]
fn a_key_missing_in_german_is_refused() {
    let error = load("[area]\nstart = \"Start\"\n", "").unwrap_err();
    assert_eq!(
        error,
        I18nError::MissingEntry {
            key: "area.start".to_owned(),
            present: Language::En,
            missing: Language::De,
        }
    );
    assert_eq!(error.code(), "EL-I18N-004");
}

#[test]
fn a_key_missing_in_english_is_refused() {
    let error = load("", "[area]\nstart = \"Start\"\n").unwrap_err();
    assert_eq!(
        error,
        I18nError::MissingEntry {
            key: "area.start".to_owned(),
            present: Language::De,
            missing: Language::En,
        }
    );
}

#[test]
fn a_different_set_of_placeholders_is_refused() {
    let error = load(
        "[state]\nfailed = \"{node} failed\"\n",
        "[state]\nfailed = \"{node} ist fehlgeschlagen ({detail})\"\n",
    )
    .unwrap_err();
    assert_eq!(error.code(), "EL-I18N-005");
    assert!(
        matches!(error, I18nError::PlaceholderMismatch { ref key, .. } if key == "state.failed")
    );
}

#[test]
fn the_order_of_placeholders_may_differ() {
    load(
        "[state]\nmoved = \"{from} to {to}\"\n",
        "[state]\nmoved = \"nach {to} von {from}\"\n",
    )
    .unwrap();
}

#[test]
fn a_placeholder_used_twice_counts_once() {
    load(
        "[state]\ntwice = \"{x} and {x}\"\n",
        "[state]\ntwice = \"{x}\"\n",
    )
    .unwrap();
}

#[test]
fn the_placeholders_of_the_parts_of_an_explanation_are_compared_one_by_one() {
    let english = "[error.EL-IR-108]\nwhat = \"{node}\"\nwhy = \"y\"\nfix = \"f\"\n";
    let german = "[error.EL-IR-108]\nwhat = \"w\"\nwhy = \"{node}\"\nfix = \"f\"\n";
    let error = load(english, german).unwrap_err();
    assert!(
        matches!(error, I18nError::PlaceholderMismatch { ref key, .. } if key == "error.EL-IR-108.what"),
        "{error:?}"
    );
}

#[test]
fn the_placeholders_of_plural_forms_are_compared_for_the_whole_entry() {
    let error = load(
        "[plural.steps]\none = \"{count} step\"\nother = \"{count} steps\"\n",
        "[plural.steps]\none = \"{count} Schritt\"\nother = \"{count} Schritte in {where}\"\n",
    )
    .unwrap_err();
    assert!(
        matches!(error, I18nError::PlaceholderMismatch { ref key, .. } if key == "plural.steps")
    );
}

#[test]
fn a_plural_needs_both_forms_and_no_others() {
    for broken in [
        "[plural.steps]\nother = \"{count} steps\"\n",
        "[plural.steps]\none = \"{count} step\"\n",
        "[plural.steps]\none = \"a\"\nother = \"b\"\nfew = \"c\"\n",
        "[plural]\nsteps = \"{count} steps\"\n",
    ] {
        let error = load(broken, broken).unwrap_err();
        assert_eq!(error.code(), "EL-I18N-002", "{broken}");
    }
}

#[test]
fn an_explanation_needs_what_why_and_fix_and_nothing_else() {
    for broken in [
        "[error.EL-IR-108]\nwhat = \"w\"\nwhy = \"y\"\n",
        "[error.EL-IR-108]\nwhat = \"w\"\nwhy = \"y\"\nfix = \"f\"\nnote = \"n\"\n",
        "[error]\nEL-IR-108 = \"one text\"\n",
        "[error.not-a-code]\nwhat = \"w\"\nwhy = \"y\"\nfix = \"f\"\n",
    ] {
        let error = load(broken, broken).unwrap_err();
        assert_eq!(error.code(), "EL-I18N-002", "{broken}");
    }
}

#[test]
fn a_section_for_one_system_replaces_the_parts_it_holds() {
    let general = "[error.EL-IR-108]\nwhat = \"w\"\nwhy = \"y {node}\"\nfix = \"f\"\n";
    let source = format!(
        "{general}[error.EL-IR-108.linux]\nfix = \"f on Linux, {{node}}\"\n\
         [error.EL-IR-108.macos]\nwhy = \"y on a Mac\"\nfix = \"f on a Mac\"\n"
    );
    let texts = load(&source, &source).unwrap();
    let german = texts.translator(Language::De);
    for (system, why, fix) in [
        (System::Windows, "y a", "f"),
        (System::Linux, "y a", "f on Linux, a"),
        (System::MacOs, "y on a Mac", "f on a Mac"),
    ] {
        let said = german.explain_on(system, "EL-IR-108", &[("node", "a")]);
        assert_eq!((&*said.what, &*said.why, &*said.fix), ("w", why, fix));
    }
    let here = german.explain_on(System::here(), "EL-IR-108", &[("node", "a")]);
    assert_eq!(german.explain("EL-IR-108", &[("node", "a")]), here);
    // The two languages have the same sections with the same placeholders.
    let error = load(&source, general).unwrap_err();
    assert!(
        matches!(error, I18nError::MissingEntry { ref key, .. } if key == "error.EL-IR-108.linux.fix"),
        "{error:?}"
    );
}

#[test]
fn a_section_for_one_system_holds_parts_of_the_explanation_only() {
    let general = "[error.EL-IR-108]\nwhat = \"w\"\nwhy = \"y\"\nfix = \"f\"\n";
    for broken in [
        "[error.EL-IR-108.linux]\n",
        "[error.EL-IR-108.linux]\nnote = \"n\"\n",
        "[error.EL-IR-108.linux]\nfix = \"\"\n",
        // The general text is the one for Windows.
        "[error.EL-IR-108.windows]\nfix = \"f\"\n",
        "[error.EL-IR-108.amiga]\nfix = \"f\"\n",
    ] {
        let source = format!("{general}{broken}");
        let error = load(&source, &source).unwrap_err();
        assert_eq!(error.code(), "EL-I18N-002", "{broken}");
    }
    let unknown = format!("{BASE}[error_unknown.linux]\nfix = \"f\"\n");
    let error = Texts::from_sources(&unknown, &unknown).unwrap_err();
    assert_eq!(error.code(), "EL-I18N-002");
}

#[test]
fn the_general_explanation_for_unknown_codes_is_required() {
    let error = Texts::from_sources("", "").unwrap_err();
    assert_eq!(error.code(), "EL-I18N-002");
}

#[test]
fn empty_texts_and_loose_texts_are_refused() {
    for broken in [
        "[area]\nstart = \"\"\n",
        "start = \"Start\"\n",
        "[area]\nstart = 3\n",
        "[area]\nstart = [\"a\"]\n",
    ] {
        let error = load(broken, broken).unwrap_err();
        assert_eq!(error.code(), "EL-I18N-002", "{broken}");
    }
}

#[test]
fn a_broken_placeholder_is_refused_with_the_entry_it_is_in() {
    for broken in [
        "{node", "node}", "{}", "{Node}", "{no de}", "{1node}", "a { b", "{{node}",
    ] {
        let source = format!("[state]\nfailed = \"{broken}\"\n");
        let error = load(&source, &source).unwrap_err();
        assert_eq!(error.code(), "EL-I18N-003", "{broken}");
        assert!(matches!(error, I18nError::Template { ref key, .. } if key == "state.failed"));
    }
}

#[test]
fn doubled_braces_are_literal_braces() {
    let texts = load(
        "[state]\nbraces = \"use {{name}} here\"\n",
        "[state]\nbraces = \"hier {{name}}\"\n",
    )
    .unwrap();
    assert_eq!(
        texts.translator(Language::En).text("state.braces"),
        "use {name} here"
    );
}

#[test]
fn text_that_is_not_toml_is_refused_and_names_its_language() {
    let error = Texts::from_sources("this is = = not toml", BASE).unwrap_err();
    assert_eq!(error.code(), "EL-I18N-001");
    assert!(error.to_string().starts_with("the en texts"), "{error}");
    let error = Texts::from_sources(BASE, "[broken").unwrap_err();
    assert!(matches!(
        error,
        I18nError::Toml {
            language: Language::De,
            ..
        }
    ));
}

#[test]
fn a_key_written_twice_is_refused() {
    let doubled = "[area]\nstart = \"a\"\nstart = \"b\"\n";
    assert_eq!(code_of(load(doubled, doubled)), "EL-I18N-001");
}

#[test]
fn the_words_for_field_values_must_exist_in_both_languages() {
    let error = load(
        "[field_value.what]\nnodes = \"nodes\"\n",
        "[field_value.what]\noutputs = \"Ausgänge\"\n",
    )
    .unwrap_err();
    assert_eq!(error.code(), "EL-I18N-004");
    assert!(
        matches!(error, I18nError::MissingEntry { ref key, .. } if key == "field_value.what.nodes")
    );
}

#[test]
fn a_value_with_dots_is_a_valid_word_key() {
    let texts = load(
        "[field_value.file]\n\"project file (easylabs.toml)\" = \"project file\"\n\
         [error.EL-IR-201]\nwhat = \"The {file} is bad.\"\nwhy = \"y\"\nfix = \"f\"\n",
        "[field_value.file]\n\"project file (easylabs.toml)\" = \"Projektdatei\"\n\
         [error.EL-IR-201]\nwhat = \"Die {file} ist schlecht.\"\nwhy = \"y\"\nfix = \"f\"\n",
    )
    .unwrap();
    let fields = [("file", "project file (easylabs.toml)")];
    let german = texts.translator(Language::De).explain("EL-IR-201", &fields);
    assert_eq!(german.what, "Die Projektdatei ist schlecht.");
}

#[test]
fn words_for_field_values_take_no_placeholders_and_must_be_text() {
    for broken in [
        "[field_value.what]\nnodes = \"{x} nodes\"\n",
        "[field_value.what]\nnodes = 3\n",
        "[field_value]\nwhat = \"nodes\"\n",
        "[field_value.what.deeper]\nnodes = \"nodes\"\n",
    ] {
        let error = load(broken, broken).unwrap_err();
        assert_eq!(error.code(), "EL-I18N-002", "{broken}");
    }
}

#[test]
fn every_error_has_its_own_code() {
    let language = Language::En;
    let errors = [
        I18nError::Toml {
            language,
            detail: String::new(),
        },
        I18nError::Entry {
            language,
            key: String::new(),
            detail: String::new(),
        },
        I18nError::Template {
            language,
            key: String::new(),
            detail: String::new(),
        },
        I18nError::MissingEntry {
            key: String::new(),
            present: language,
            missing: Language::De,
        },
        I18nError::PlaceholderMismatch {
            key: String::new(),
            english: String::new(),
            german: String::new(),
        },
        I18nError::UnknownKey { key: String::new() },
        I18nError::MissingPlaceholder {
            key: String::new(),
            name: String::new(),
        },
        I18nError::UnexpectedPlaceholder {
            key: String::new(),
            name: String::new(),
        },
        I18nError::WrongKind {
            key: String::new(),
            expected: "plain",
            found: "plural",
        },
    ];
    let codes: Vec<&str> = errors.iter().map(I18nError::code).collect();
    assert_eq!(
        codes,
        [
            "EL-I18N-001",
            "EL-I18N-002",
            "EL-I18N-003",
            "EL-I18N-004",
            "EL-I18N-005",
            "EL-I18N-006",
            "EL-I18N-007",
            "EL-I18N-008",
            "EL-I18N-009",
        ]
    );
}
