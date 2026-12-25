//! Plural forms for numbers, in both languages.

use easylabs_i18n::{I18nError, LANGUAGES, Language, Texts, Translator};

fn english() -> Translator<'static> {
    Translator::builtin(Language::En).unwrap()
}

fn german() -> Translator<'static> {
    Translator::builtin(Language::De).unwrap()
}

#[test]
fn english_steps() {
    let english = english();
    assert_eq!(english.plural("steps", 0, &[]), "0 steps");
    assert_eq!(english.plural("steps", 1, &[]), "1 step");
    assert_eq!(english.plural("steps", 2, &[]), "2 steps");
    assert_eq!(english.plural("steps", 100, &[]), "100 steps");
}

#[test]
fn german_steps() {
    let german = german();
    assert_eq!(german.plural("steps", 0, &[]), "0 Schritte");
    assert_eq!(german.plural("steps", 1, &[]), "1 Schritt");
    assert_eq!(german.plural("steps", 2, &[]), "2 Schritte");
    assert_eq!(german.plural("steps", 21, &[]), "21 Schritte");
}

#[test]
fn german_nouns_that_change_their_stem() {
    let german = german();
    assert_eq!(german.plural("runs", 1, &[]), "1 Lauf");
    assert_eq!(german.plural("runs", 3, &[]), "3 Läufe");
    assert_eq!(german.plural("datasets", 1, &[]), "1 Datensatz");
    assert_eq!(german.plural("datasets", 2, &[]), "2 Datensätze");
}

#[test]
fn the_largest_count_is_written_in_full() {
    assert_eq!(
        english().plural("steps", u64::MAX, &[]),
        format!("{} steps", u64::MAX)
    );
}

#[test]
fn every_plural_key_has_both_forms_in_both_languages() {
    // What some of them name besides the count.
    let further = [("step", "7"), ("kind", "not a number")];
    for language in LANGUAGES {
        let translator = Translator::builtin(language).unwrap();
        let keys: Vec<&str> = translator.plural_keys().collect();
        assert!(keys.len() >= 8, "{language:?}: only {keys:?}");
        for key in keys {
            let one = translator.plural(key, 1, &further);
            let other = translator.plural(key, 2, &further);
            assert!(
                one.starts_with("1 ") && other.starts_with("2 "),
                "{language:?}: {key}"
            );
            assert!(
                !one.contains("[missing") && !other.contains("[missing"),
                "{language:?}: {key}"
            );
        }
    }
}

#[test]
fn further_placeholders_work_next_to_the_count() {
    let texts = Texts::from_sources(
        "[plural.layers]\none = \"{count} layer in {model}\"\nother = \"{count} layers in {model}\"\n\
         [error_unknown]\nwhat = \"{code}\"\nwhy = \"w\"\nfix = \"f\"\n",
        "[plural.layers]\none = \"{count} Schicht in {model}\"\nother = \"{count} Schichten in {model}\"\n\
         [error_unknown]\nwhat = \"{code}\"\nwhy = \"w\"\nfix = \"f\"\n",
    )
    .unwrap();
    let german = texts.translator(Language::De);
    assert_eq!(
        german.plural("layers", 1, &[("model", "tiny-mlp")]),
        "1 Schicht in tiny-mlp"
    );
    assert_eq!(
        german.plural("layers", 4, &[("model", "tiny-mlp")]),
        "4 Schichten in tiny-mlp"
    );
    assert_eq!(
        german.placeholders("layers"),
        Some(vec!["model".to_owned()])
    );
}

#[test]
fn a_missing_placeholder_next_to_the_count_is_marked_or_refused() {
    let texts = Texts::from_sources(
        "[plural.layers]\none = \"{count} layer in {model}\"\nother = \"{count} layers in {model}\"\n\
         [error_unknown]\nwhat = \"{code}\"\nwhy = \"w\"\nfix = \"f\"\n",
        "[plural.layers]\none = \"{count} Schicht in {model}\"\nother = \"{count} Schichten in {model}\"\n\
         [error_unknown]\nwhat = \"{code}\"\nwhy = \"w\"\nfix = \"f\"\n",
    )
    .unwrap();
    let english = texts.translator(Language::En);
    assert_eq!(
        english.plural("layers", 2, &[]),
        "2 layers in [missing: model]"
    );
    let error = english.try_plural("layers", 2, &[]).unwrap_err();
    assert_eq!(error.code(), "EL-I18N-007");
}

#[test]
fn the_count_is_given_by_the_call_and_may_not_be_passed_as_an_argument() {
    let english = english();
    let error = english
        .try_plural("steps", 2, &[("count", "9")])
        .unwrap_err();
    assert_eq!(
        error,
        I18nError::UnexpectedPlaceholder {
            key: "steps".to_owned(),
            name: "count".to_owned(),
        }
    );
    assert_eq!(english.plural("steps", 2, &[("count", "9")]), "2 steps");
    assert_eq!(english.try_plural("steps", 2, &[]).unwrap(), "2 steps");
}
