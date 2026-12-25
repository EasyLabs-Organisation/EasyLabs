//! The texts of the canvas: both languages complete, plural forms, numbers, notation of
//! tensor shapes.

mod common;

use easylabs_graph_model::{Arg, LOCALE_DE as MODEL_DE, LOCALE_EN as MODEL_EN, Msg};
use easylabs_graph_view::{CanvasTexts, LOCALE_DE, LOCALE_EN, ShapeNotation, shape_text};
use easylabs_ir::{Language, TensorType};
use std::collections::{BTreeMap, BTreeSet};

/// The keys of a locale file with the placeholders of each text.
fn placeholders(source: &str) -> BTreeMap<String, BTreeSet<String>> {
    let table: toml::Table = toml::from_str(source).expect("the locale file is TOML");
    table
        .into_iter()
        .map(|(key, value)| {
            let text = value.as_str().expect("every value is a text").to_owned();
            let names = text
                .split('{')
                .skip(1)
                .filter_map(|part| part.split_once('}').map(|(name, _)| name.to_owned()))
                .collect();
            (key, names)
        })
        .collect()
}

#[test]
fn both_languages_have_the_same_texts_and_placeholders() {
    for (english, german) in [(LOCALE_EN, LOCALE_DE), (MODEL_EN, MODEL_DE)] {
        assert_eq!(placeholders(english), placeholders(german));
    }
}

#[test]
fn every_text_of_the_canvas_is_under_its_own_prefix() {
    for key in placeholders(LOCALE_EN).keys() {
        assert!(key.starts_with("graph_view."), "{key}");
    }
}

#[test]
fn a_count_picks_its_plural_form() {
    let english = CanvasTexts::builtin(Language::En).expect("loads");
    let one = Msg::new("graph.canvas.nodes").with("count", Arg::Count(1));
    let many = Msg::new("graph.canvas.nodes").with("count", Arg::Count(3));
    assert_eq!(english.render(&one), "1 block");
    assert_eq!(english.render(&many), "3 blocks");
    let german = CanvasTexts::builtin(Language::De).expect("loads");
    assert_eq!(german.render(&many), "3 Bausteine");
}

#[test]
fn values_are_written_in_the_style_of_the_language() {
    let english = CanvasTexts::builtin(Language::En).expect("loads");
    let german = CanvasTexts::builtin(Language::De).expect("loads");
    let message = Msg::new("graph.connect.shape").with(
        "shape",
        Arg::Float {
            value: 1.5,
            decimals: 2,
        },
    );
    assert_eq!(english.render(&message), "carries 1.50");
    assert!(german.render(&message).ends_with("1,50"));
    let code = Msg::new("graph.edit.refused").with("code", Arg::Code("EL-GRAPH-003".into()));
    assert_eq!(english.render(&code), "That did not work (EL-GRAPH-003)");
}

#[test]
fn a_missing_text_shows_a_visible_marker() {
    let english = CanvasTexts::builtin(Language::En).expect("loads");
    assert_eq!(
        english.render(&Msg::new("graph_view.nowhere")),
        "[missing: graph_view.nowhere]"
    );
}

#[test]
fn a_broken_text_source_is_refused_with_a_code() {
    let english = CanvasTexts::builtin(Language::En).expect("loads");
    let broken = english.with_source("\"a\" = ").expect_err("not TOML");
    assert_eq!(broken.code(), "EL-GVIEW-001");
    let english = CanvasTexts::builtin(Language::En).expect("loads");
    let not_text = english.with_source("\"a\" = 3").expect_err("not a text");
    assert_eq!(not_text.code(), "EL-GVIEW-002");
}

#[test]
fn shapes_are_written_in_the_chosen_notation() {
    let shape = common::shape();
    assert_eq!(
        shape_text(&shape, ShapeNotation::TypeAndShape),
        "f32[batch, seq, 32]"
    );
    assert_eq!(
        shape_text(&shape, ShapeNotation::ShapeOnly),
        "batch \u{d7} seq \u{d7} 32"
    );
    assert_eq!(
        shape_text(&shape, ShapeNotation::Brackets),
        "[batch,seq,32] f32"
    );
    let single = TensorType {
        shape: Vec::new(),
        ..shape
    };
    assert_eq!(shape_text(&single, ShapeNotation::ShapeOnly), "1");
}
