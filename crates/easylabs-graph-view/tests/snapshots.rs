//! Comparison pictures of the canvas in its main states.
//!
//! Pictures are rewritten only after looking at the `.diff.png` (`UPDATE_SNAPSHOTS=true`).
//! A change of the design values changes every picture.

mod common;

use common::{App, annotated, button, harness_in, id, none};
use easylabs_egui_kit::apply_theme_settings;
use easylabs_egui_kit::testing::Pictures;
use easylabs_graph_model::{CanvasPoint, Edit, EditLabel, Entry, Focus, ScreenVec, ViewTransform};
use easylabs_graph_view::{
    BlockLook, BlockTag, CanvasDecor, FlowDirection, GridStyle, NodeGroup, ShapeNotation,
    WireMetric, WireShape, arrange,
};
use easylabs_ir::BlockId;
use easylabs_theme::{DesignTokens, Scale, ThemeKind};
use egui::Key;
use egui_kittest::SnapshotResults;
use std::collections::BTreeMap;

/// The stored pictures of this test program, compared in the temporary folder of the build.
fn pictures() -> Pictures {
    Pictures::new(
        concat!(env!("CARGO_MANIFEST_DIR"), "/tests/snapshots"),
        env!("CARGO_TARGET_TMPDIR"),
    )
}

/// The sample, its nodes far enough apart for the shapes on the wires, with shapes, block
/// looks and a selected node.
fn example() -> App {
    let mut app = App::new();
    let places = [
        ("input_ids_1", 0.0, 40.0),
        ("embedding_1", 340.0, 40.0),
        ("linear_1", 700.0, 40.0),
        ("relu_1", 700.0, 220.0),
    ];
    let moves: Vec<_> = places
        .iter()
        .map(|(node, x, y)| (id(node), CanvasPoint::new(*x, *y)))
        .collect();
    let edit = app.doc.plan_move(&moves).expect("the sample can be spread");
    let step = Entry {
        edit,
        label: EditLabel::MoveNodes { count: moves.len() },
        merge: None,
    };
    app.history
        .commit(&mut app.doc, step)
        .expect("the move fits");
    app.state.view = ViewTransform {
        pan: ScreenVec::new(40.0, 80.0),
        zoom: 0.8,
    };
    let mut annotations = annotated(app.doc.stamp());
    annotations.node_problems.clear();
    annotations.port_problems.clear();
    app.annotations = Some(annotations);
    app.decor = CanvasDecor {
        looks: BTreeMap::from([
            (
                BlockId::new("std.input_ids"),
                BlockLook {
                    tag: BlockTag::Rust,
                    category: 0,
                },
            ),
            (
                BlockId::new("std.embedding"),
                BlockLook {
                    tag: BlockTag::Rust,
                    category: 1,
                },
            ),
            (
                BlockId::new("std.linear"),
                BlockLook {
                    tag: BlockTag::Formula,
                    category: 1,
                },
            ),
            (
                BlockId::new("std.relu"),
                BlockLook {
                    tag: BlockTag::Script,
                    category: 2,
                },
            ),
        ]),
        ..CanvasDecor::default()
    };
    app.state.selection.insert(id("embedding_1"));
    app
}

#[test]
fn the_example_graph_in_three_themes() {
    let mut results = SnapshotResults::new();
    for kind in ThemeKind::ALL {
        let mut harness = harness_in(kind, example());
        results.add(pictures().compare(&mut harness, &format!("example_{kind}")));
    }
}

#[test]
fn a_node_with_a_problem() {
    let mut results = SnapshotResults::new();
    for kind in [ThemeKind::Dark, ThemeKind::HighContrast] {
        let mut app = example();
        app.annotations = Some(annotated(app.doc.stamp()));
        let mut harness = harness_in(kind, app);
        results.add(pictures().compare(&mut harness, &format!("problem_{kind}")));
    }
}

#[test]
fn a_wire_being_dragged() {
    let mut harness = harness_in(ThemeKind::Dark, example());
    let from = harness.state().output_at("embedding_1", "out");
    let to = harness.state().input_at("relu_1", "x");
    harness.hover_at(from);
    button(&mut harness, from, true, none());
    harness.hover_at(to + egui::Vec2::new(4.0, 2.0));
    harness.run();
    pictures().assert_same(&mut harness, "dragged_wire");
}

#[test]
fn zoomed_out_to_the_blocks_only() {
    let mut app = example();
    app.state.view.zoom = 0.3;
    app.state.view.pan = ScreenVec::new(200.0, 200.0);
    let mut harness = harness_in(ThemeKind::Light, app);
    pictures().assert_same(&mut harness, "zoom_0_3");
}

#[test]
fn top_to_bottom_with_orthogonal_wires_and_lines() {
    let mut app = example();
    app.settings.flow = FlowDirection::TopToBottom;
    app.settings.wire_shape = WireShape::Orthogonal;
    app.settings.grid = GridStyle::Lines;
    app.settings.notation = ShapeNotation::Brackets;
    let edit = arrange(
        &app.doc,
        &app.catalog,
        &app.config,
        &app.cache,
        FlowDirection::TopToBottom,
    )
    .expect("arranges")
    .expect("moves");
    app.history.commit(&mut app.doc, edit).expect("fits");
    app.annotations = Some(annotated(app.doc.stamp()));
    let mut harness = harness_in(ThemeKind::Dark, app);
    pictures().assert_same(&mut harness, "top_to_bottom_orthogonal");
}

#[test]
fn overview_map_group_and_live_values() {
    let mut results = SnapshotResults::new();
    for collapsed in [false, true] {
        let mut app = example();
        app.settings.minimap = true;
        app.settings.live_metrics = true;
        app.settings.node_distribution = true;
        let mut group = NodeGroup::new("head", "Head", [id("linear_1"), id("relu_1")]);
        group.collapsed = collapsed;
        group.note = Some("2 blocks".to_owned());
        let edit = Edit::SetGroups {
            before: Vec::new(),
            after: vec![group],
        };
        app.doc.apply(&edit).expect("the group fits");
        // The groups are no matter of the check: its answer stays current.
        if let Some(annotations) = app.annotations.as_mut() {
            annotations.stamp = app.doc.stamp();
        }
        app.decor.distributions =
            BTreeMap::from([(id("embedding_1"), vec![0.1, 0.3, 0.7, 1.0, 0.6, 0.25, 0.1])]);
        app.decor.wire_metrics = BTreeMap::from([(
            easylabs_graph_model::WireId(easylabs_graph_model::WireEnd::Input {
                node: id("linear_1"),
                input: "x".to_owned(),
            }),
            WireMetric {
                text: "\u{3c3} 3.41 \u{25b2}".to_owned(),
                warning: true,
            },
        )]);
        let name = if collapsed {
            "group_collapsed"
        } else {
            "group_open"
        };
        let mut harness = harness_in(ThemeKind::Light, app);
        results.add(pictures().compare(&mut harness, name));
    }
}

#[test]
fn the_keyboard_focus_and_connecting_by_keyboard_are_visible() {
    let mut results = SnapshotResults::new();
    let mut harness = harness_in(ThemeKind::Dark, example());
    harness.key_press(Key::Tab);
    harness.run();
    assert!(
        harness.state().state.focus != Focus::None,
        "Tab focuses a node"
    );
    results.add(pictures().compare(&mut harness, "keyboard_focus"));
    // Into the ports of the node, on to its output, and start connecting from there.
    for key in [Key::Enter, Key::ArrowDown, Key::Enter] {
        harness.key_press(key);
        harness.run();
    }
    assert!(
        harness.state().state.connect.is_some(),
        "connecting has started"
    );
    results.add(pictures().compare(&mut harness, "keyboard_connect"));
}

#[test]
#[cfg_attr(target_os = "macos", ignore = "macOS has no software renderer")]
fn the_theme_changes_while_the_canvas_runs() {
    let mut harness = harness_in(ThemeKind::Dark, example());
    let tokens = DesignTokens::builtin().expect("the built-in design values load");
    let light = easylabs_egui_kit::testing::test_settings(ThemeKind::Light, Scale::default());
    assert!(apply_theme_settings(&harness.ctx, &tokens, &light));
    harness.run();
    let switched = harness.render().expect("renders");
    let fresh = harness_in(ThemeKind::Light, example())
        .render()
        .expect("renders");
    assert!(
        switched == fresh,
        "after the switch the canvas looks as if it had started in the light theme"
    );
}
