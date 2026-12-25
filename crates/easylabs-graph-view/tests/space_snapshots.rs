//! Comparison pictures of the view in space.
//!
//! Pictures are rewritten only after looking at the `.diff.png` (`UPDATE_SNAPSHOTS=true`).

mod common;
mod space_support;

use easylabs_egui_kit::testing::Pictures;
use easylabs_graph_model::Focus;
use easylabs_graph_model::testing::GraphShape;
use easylabs_ir::{Language, NodeId};
use easylabs_theme::ThemeKind;
use egui_kittest::SnapshotResults;
use space_support::{SpaceApp, space_harness};

/// The stored pictures of this test program, compared in the temporary folder of the build.
fn pictures() -> Pictures {
    Pictures::new(
        concat!(env!("CARGO_MANIFEST_DIR"), "/tests/snapshots"),
        env!("CARGO_TARGET_TMPDIR"),
    )
}

fn choose(app: &mut SpaceApp, node: &str) {
    let node = NodeId::new(node);
    app.state.selection.set([node.clone()]);
    app.state.focus = Focus::Node(node);
}

#[test]
fn a_small_network_with_a_chosen_block() {
    let mut app = SpaceApp::small(Language::En);
    choose(&mut app, "embedding_1");
    let mut harness = space_harness(ThemeKind::Light, app);
    pictures().assert_same(&mut harness, "space_small_light_en");
}

#[test]
fn a_transformer_with_groups_in_both_themes_and_languages() {
    let mut results = SnapshotResults::new();
    let mut app = SpaceApp::transformer(Language::De);
    choose(&mut app, "attn1");
    let mut harness = space_harness(ThemeKind::Dark, app);
    results.add(pictures().compare(&mut harness, "space_transformer_dark_de"));

    let app = SpaceApp::transformer(Language::En);
    let mut harness = space_harness(ThemeKind::Light, app);
    results.add(pictures().compare(&mut harness, "space_transformer_light_en"));
}

#[test]
fn a_large_graph_with_the_note_about_left_out_blocks() {
    let mut app = SpaceApp::large(GraphShape::Wide, 10_000, Language::De);
    choose(&mut app, "node_5000");
    let mut harness = space_harness(ThemeKind::Light, app);
    assert!(harness.state().last().capped);
    pictures().assert_same(&mut harness, "space_large_light_de");
}
