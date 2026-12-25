//! Explanations of error codes: what happened, why, and what to do.

use easylabs_i18n::{LANGUAGES, Language, Translator};

fn english() -> Translator<'static> {
    Translator::builtin(Language::En).unwrap()
}

fn german() -> Translator<'static> {
    Translator::builtin(Language::De).unwrap()
}

#[test]
fn a_known_code_is_explained_in_three_parts_with_the_fields_filled_in() {
    let english = english().explain("EL-IR-108", &[("node", "hidden_1")]);
    assert!(english.known);
    assert_eq!(english.code, "EL-IR-108");
    for part in [&english.what, &english.why, &english.fix] {
        assert!(!part.is_empty());
    }
    assert!(english.what.contains("hidden_1"), "{}", english.what);
    assert!(
        english.what.contains("twice") || english.what.contains("same name"),
        "{}",
        english.what
    );

    let german = german().explain("EL-IR-108", &[("node", "hidden_1")]);
    assert!(german.known);
    assert!(german.what.contains("hidden_1"), "{}", german.what);
    assert!(german.what.contains("Baustein"), "{}", german.what);
    assert_ne!(german.what, english.what);
}

#[test]
fn an_unknown_code_gets_an_honest_general_message_with_the_code() {
    for language in LANGUAGES {
        let translator = Translator::builtin(language).unwrap();
        let explanation = translator.explain("EL-NOPE-999", &[("node", "x")]);
        assert!(!explanation.known);
        assert_eq!(explanation.code, "EL-NOPE-999");
        assert!(
            explanation.what.contains("EL-NOPE-999"),
            "{language:?}: {}",
            explanation.what
        );
        assert!(!explanation.why.is_empty() && !explanation.fix.is_empty());
        let shown = explanation.to_string();
        assert!(!shown.contains("[missing"), "{language:?}: {shown}");
    }
}

#[test]
fn text_that_is_not_a_code_at_all_does_not_break_the_explanation() {
    for odd in ["", "   ", "{node}", "EL-IR-108 ", "el-ir-108", "\u{0}"] {
        let explanation = english().explain(odd, &[]);
        assert!(!explanation.known, "{odd:?}");
        assert!(!explanation.what.is_empty());
    }
}

#[test]
fn names_of_kinds_in_the_fields_are_put_into_the_language_of_the_text() {
    let fields = [("what", "nodes"), ("found", "300"), ("maximum", "256")];
    let english = english().explain("EL-IR-103", &fields);
    let german = german().explain("EL-IR-103", &fields);
    assert!(
        english.what.contains("300") && english.what.contains("256"),
        "{}",
        english.what
    );
    assert!(english.what.contains("blocks"), "{}", english.what);
    assert!(
        german.what.contains("300") && german.what.contains("256"),
        "{}",
        german.what
    );
    assert!(german.what.contains("Baustein"), "{}", german.what);
    assert!(!german.what.contains("nodes"), "{}", german.what);
}

#[test]
fn a_field_value_that_has_no_translation_is_shown_as_it_is() {
    let german = german().explain(
        "EL-IR-103",
        &[("what", "gizmos"), ("found", "3"), ("maximum", "2")],
    );
    assert!(german.what.contains("gizmos"), "{}", german.what);
}

#[test]
fn a_missing_field_is_marked_in_the_text() {
    let explanation = english().explain("EL-IR-108", &[]);
    assert!(
        explanation.what.contains("[missing: node]"),
        "{}",
        explanation.what
    );
    assert!(explanation.known);
}

#[test]
fn extra_fields_are_ignored() {
    let given = [("node", "a"), ("anything", "b"), ("else", "c")];
    let with_extra = english().explain("EL-IR-108", &given);
    let exact = english().explain("EL-IR-108", &[("node", "a")]);
    assert_eq!(with_extra, exact);
}

#[test]
fn a_field_value_with_braces_is_not_read_as_a_placeholder() {
    let explanation = english().explain("EL-IR-108", &[("node", "{why}")]);
    assert!(explanation.what.contains("{why}"), "{}", explanation.what);
}

#[test]
fn the_explanation_reads_as_three_paragraphs() {
    let explanation = german().explain("EL-IR-108", &[("node", "hidden_1")]);
    let shown = explanation.to_string();
    assert_eq!(
        shown,
        format!(
            "{}\n\n{}\n\n{}",
            explanation.what, explanation.why, explanation.fix
        )
    );
}

#[test]
fn the_labels_of_the_three_parts_are_texts_of_the_catalog() {
    let german = german();
    assert_eq!(german.text("error_part.what"), "Was passiert ist");
    assert_eq!(german.text("error_part.why"), "Woran es liegt");
    assert_eq!(german.text("error_part.fix"), "Was du tun kannst");
    assert_eq!(english().text("error_part.what"), "What happened");
}

#[test]
fn the_codes_that_can_be_explained_can_be_listed() {
    let english = english();
    let codes: Vec<&str> = english.explained_codes().collect();
    assert!(
        codes.windows(2).all(|pair| pair[0] < pair[1]),
        "sorted and unique"
    );
    assert!(codes.contains(&"EL-API-237"));
    assert_eq!(
        english.error_placeholders("EL-IR-108"),
        Some(vec!["node".to_owned()])
    );
    assert_eq!(english.error_placeholders("EL-NOPE-999"), None);
}

/// A formula and a script bring their reference along: the explanation says so, and names
/// both as a way out for a block written in Rust without one.
#[test]
fn a_missing_reference_is_explained_with_the_ways_that_bring_one() {
    let fields = [("block", "my.loss"), ("kind", "loss")];
    let english = english().explain("EL-API-311", &fields);
    assert!(english.known);
    assert!(english.why.contains("script"), "{}", english.why);
    assert!(english.fix.contains("formula"), "{}", english.fix);
    assert!(english.fix.contains("script"), "{}", english.fix);
    let german = german().explain("EL-API-311", &fields);
    assert!(german.known);
    assert!(german.why.contains("Skript"), "{}", german.why);
    assert!(german.fix.contains("Formel"), "{}", german.fix);
    assert!(german.fix.contains("Skript"), "{}", german.fix);
}
