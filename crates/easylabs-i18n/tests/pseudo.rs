//! Pseudo texts: every text marked, longer and with letters that are not plain ASCII, so
//! that a text cut off, a text written into the code and a missing translation all show
//! on screen.

use easylabs_i18n::{Language, Texts, pseudo};

#[test]
fn a_pseudo_text_is_marked_longer_and_still_readable() {
    let text = pseudo("Save the project");
    assert!(text.starts_with('[') && text.ends_with(']'), "{text}");
    assert_ne!(text, "[Save the project]");
    assert!(!text.is_ascii(), "{text}");
    let plain = "Save the project".chars().count() as f64;
    assert!(text.chars().count() as f64 >= plain * 1.35, "{text}");
    // The letters stay recognisable: the same number of words.
    assert_eq!(
        text.split_whitespace().count(),
        "Save the project".split_whitespace().count()
    );
}

#[test]
fn the_pseudo_texts_keep_every_entry_and_every_value() {
    let pseudo_texts = Texts::builtin().unwrap().pseudo();
    for language in [Language::En, Language::De] {
        let real = Texts::builtin().unwrap().translator(language);
        let pseudo = pseudo_texts.translator(language);
        assert_eq!(
            real.keys().collect::<Vec<_>>(),
            pseudo.keys().collect::<Vec<_>>()
        );
        for key in real.keys() {
            let shown = pseudo.text(key);
            assert!(
                shown.starts_with('[') && shown.ends_with(']'),
                "{key}: {shown}"
            );
            assert_eq!(real.placeholders(key), pseudo.placeholders(key), "{key}");
        }
        for key in real.plural_keys() {
            let shown = pseudo.plural(key, 3, &[]);
            assert!(shown.contains('3'), "{key}: {shown}");
        }
        let explained = pseudo.explain("EL-IR-108", &[("node", "hidden_1")]);
        assert!(explained.what.contains("hidden_1"), "{}", explained.what);
        assert!(explained.what.starts_with('['), "{}", explained.what);
    }
}

#[test]
fn values_and_braces_are_not_changed() {
    let texts = Texts::from_sources(
        "[error_unknown]\nwhat = \"a {code}\"\nwhy = \"w\"\nfix = \"f\"\n[m]\nt = \"Node {node} and {{x}}\"\n",
        "[error_unknown]\nwhat = \"a {code}\"\nwhy = \"w\"\nfix = \"f\"\n[m]\nt = \"Knoten {node} und {{x}}\"\n",
    )
    .unwrap()
    .pseudo();
    let shown = texts
        .translator(Language::En)
        .format("m.t", &[("node", "relu_1")]);
    assert!(shown.contains("relu_1"), "{shown}");
    assert!(shown.contains("{x}"), "{shown}");
}
