//! Texts with named placeholders: what a call may and may not do.

use easylabs_i18n::{I18nError, Language, Texts};

fn texts() -> Texts {
    let english = r#"
[error_unknown]
what = "Unknown ({code})."
why = "w"
fix = "f"

[message]
mismatch = "Node {node} expected {expected} but found {found}."
twice = "{name} and again {name}"
braces = "write {{name}} for a placeholder"
plain = "No placeholder here"

[plural.steps]
one = "{count} step"
other = "{count} steps"
"#;
    let german = r#"
[error_unknown]
what = "Unbekannt ({code})."
why = "w"
fix = "f"

[message]
mismatch = "Knoten {node} erwartet {expected}, gefunden wurde {found}."
twice = "{name} und noch einmal {name}"
braces = "schreibe {{name}} für einen Platzhalter"
plain = "Hier steht kein Platzhalter"

[plural.steps]
one = "{count} Schritt"
other = "{count} Schritte"
"#;
    Texts::from_sources(english, german).expect("the test texts are consistent")
}

const ALL: [(&str, &str); 3] = [("node", "head"), ("expected", "f32"), ("found", "i64")];

#[test]
fn named_placeholders_are_filled_in() {
    let texts = texts();
    let english = texts.translator(Language::En);
    assert_eq!(
        english.format("message.mismatch", &ALL),
        "Node head expected f32 but found i64."
    );
    assert_eq!(
        texts
            .translator(Language::De)
            .format("message.mismatch", &ALL),
        "Knoten head erwartet f32, gefunden wurde i64."
    );
}

#[test]
fn the_order_of_the_arguments_does_not_matter() {
    let texts = texts();
    let english = texts.translator(Language::En);
    let shuffled = [("found", "i64"), ("node", "head"), ("expected", "f32")];
    assert_eq!(
        english.format("message.mismatch", &shuffled),
        english.format("message.mismatch", &ALL)
    );
}

#[test]
fn a_placeholder_used_twice_is_filled_in_twice() {
    let texts = texts();
    assert_eq!(
        texts
            .translator(Language::En)
            .format("message.twice", &[("name", "x")]),
        "x and again x"
    );
}

#[test]
fn a_missing_argument_is_an_error_for_the_strict_call() {
    let texts = texts();
    let english = texts.translator(Language::En);
    let error = english
        .try_format("message.mismatch", &[("node", "head"), ("expected", "f32")])
        .unwrap_err();
    assert_eq!(
        error,
        I18nError::MissingPlaceholder {
            key: "message.mismatch".to_owned(),
            name: "found".to_owned(),
        }
    );
    assert_eq!(error.code(), "EL-I18N-007");
}

#[test]
fn a_missing_argument_shows_as_a_visible_marker_for_the_lenient_call() {
    let texts = texts();
    let shown = texts
        .translator(Language::En)
        .format("message.mismatch", &[("node", "head"), ("expected", "f32")]);
    assert_eq!(shown, "Node head expected f32 but found [missing: found].");
}

#[test]
fn an_extra_argument_is_an_error_for_the_strict_call_and_ignored_by_the_lenient_one() {
    let texts = texts();
    let english = texts.translator(Language::En);
    let mut args = ALL.to_vec();
    args.push(("color", "red"));
    let error = english.try_format("message.mismatch", &args).unwrap_err();
    assert_eq!(
        error,
        I18nError::UnexpectedPlaceholder {
            key: "message.mismatch".to_owned(),
            name: "color".to_owned(),
        }
    );
    assert_eq!(error.code(), "EL-I18N-008");
    assert_eq!(
        english.format("message.mismatch", &args),
        "Node head expected f32 but found i64."
    );
}

#[test]
fn a_text_without_placeholders_rejects_any_argument() {
    let texts = texts();
    let english = texts.translator(Language::En);
    assert_eq!(
        english.try_format("message.plain", &[]).unwrap(),
        "No placeholder here"
    );
    assert_eq!(
        english
            .try_format("message.plain", &[("x", "1")])
            .unwrap_err()
            .code(),
        "EL-I18N-008"
    );
    assert_eq!(english.text("message.plain"), "No placeholder here");
}

#[test]
fn an_unknown_key_is_an_error_and_a_visible_marker() {
    let texts = texts();
    let english = texts.translator(Language::En);
    let error = english.try_format("message.nothing", &[]).unwrap_err();
    assert_eq!(
        error,
        I18nError::UnknownKey {
            key: "message.nothing".to_owned()
        }
    );
    assert_eq!(error.code(), "EL-I18N-006");
    assert_eq!(
        english.text("message.nothing"),
        "[missing text: message.nothing]"
    );
    assert_eq!(
        texts
            .translator(Language::De)
            .plural("message.nothing", 2, &[]),
        "[missing text: message.nothing]"
    );
}

#[test]
fn a_plural_key_is_not_a_plain_key_and_the_other_way_round() {
    let texts = texts();
    let english = texts.translator(Language::En);
    let plain_as_plural = english.try_plural("message.plain", 1, &[]).unwrap_err();
    assert_eq!(
        plain_as_plural,
        I18nError::WrongKind {
            key: "message.plain".to_owned(),
            expected: "plural",
            found: "plain",
        }
    );
    let plural_as_plain = english.try_format("steps", &[]).unwrap_err();
    assert_eq!(plural_as_plain.code(), "EL-I18N-009");
    assert_eq!(english.text("steps"), "[missing text: steps]");
}

#[test]
fn doubled_braces_give_single_braces() {
    let texts = texts();
    assert_eq!(
        texts.translator(Language::En).text("message.braces"),
        "write {name} for a placeholder"
    );
}

#[test]
fn a_value_that_looks_like_a_placeholder_is_not_expanded() {
    let texts = texts();
    let english = texts.translator(Language::En);
    let shown = english.format(
        "message.mismatch",
        &[("node", "{found}"), ("expected", "{{x}}"), ("found", "}")],
    );
    assert_eq!(shown, "Node {found} expected {{x}} but found }.");
}

#[test]
fn the_known_placeholders_of_a_key_can_be_listed() {
    let texts = texts();
    let english = texts.translator(Language::En);
    assert_eq!(
        english.placeholders("message.mismatch"),
        Some(vec![
            "expected".to_owned(),
            "found".to_owned(),
            "node".to_owned()
        ])
    );
    assert_eq!(english.placeholders("message.plain"), Some(Vec::new()));
    assert_eq!(english.placeholders("steps"), Some(Vec::new()));
    assert_eq!(english.placeholders("message.nothing"), None);
}
