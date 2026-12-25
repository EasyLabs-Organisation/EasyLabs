//! The texts of the presentation: both languages complete, in the style of the others.

use crate::common::{BOTH, assert_whole, render};
use easylabs_graph_model::PortAddr;
use easylabs_i18n::Language;
use easylabs_ir::FileKind;
use easylabs_workbench::{DIAGNOSTICS_DE, DIAGNOSTICS_EN, Msg, Place, diagnostic_texts};

#[test]
fn the_texts_of_both_languages_load_together_with_those_of_i18n() {
    let texts = diagnostic_texts().expect("the texts load");
    let english = texts.translator(Language::En);
    let german = texts.translator(Language::De);
    assert!(english.explained_codes().any(|code| code == "EL-IR-108"));
    assert!(english.explained_codes().any(|code| code == "EL-GRAPH-001"));
    assert_eq!(
        english.explained_codes().count(),
        german.explained_codes().count()
    );
}

#[test]
fn german_texts_keep_to_the_style_of_the_others() {
    for banned in ["Sie können", "Sie müssen", "C:\\", "/home/", "Users"] {
        assert!(!DIAGNOSTICS_DE.contains(banned), "{banned}");
        assert!(!DIAGNOSTICS_EN.contains(banned), "{banned}");
    }
}

#[test]
fn every_place_has_a_label_in_both_languages() {
    let node = || "linear_1".into();
    let places = [
        Place::Node(node()),
        Place::Param {
            node: node(),
            param: "dim".to_owned(),
        },
        Place::Port(PortAddr::Input {
            node: node(),
            input: "x".to_owned(),
        }),
        Place::Port(PortAddr::Output {
            node: node(),
            port: "out".to_owned(),
        }),
        Place::GraphOutput(0),
        Place::Graph,
        Place::Recipe("loss".to_owned()),
        Place::Recipe(String::new()),
        Place::File(FileKind::Project),
        Place::Dataset,
        Place::Job,
        Place::Settings,
        Place::Components,
        Place::General,
    ];
    for place in &places {
        for language in BOTH {
            assert_whole(&render(&place.label(), language), &format!("{place:?}"));
        }
        assert!(!place.to_string().is_empty());
    }
    let first = render(&Place::GraphOutput(0).label(), Language::En);
    assert!(
        first.contains('1'),
        "graph outputs are counted from 1: {first}"
    );
}

#[test]
fn a_msg_for_an_explanation_part_is_drawn_through_the_explanation() {
    let msg = Msg::new("error.EL-IR-108.what")
        .with("node", easylabs_workbench::Arg::Text("hidden_1".to_owned()));
    let en = render(&msg, Language::En);
    assert!(en.contains("hidden_1"), "{en}");
    let unknown = Msg::new("error.EL-NOPE-999.what");
    assert!(render(&unknown, Language::En).contains("EL-NOPE-999"));
    let not_a_part = Msg::new("error.EL-IR-108.other");
    assert!(render(&not_a_part, Language::En).contains("[missing text"));
}
