//! The canvas for assistive technology: names, roles, states, and places in the window.

mod common;

use common::{App, annotated, click, harness, id, none};
use easylabs_graph_model::{Focus, PortAddr, ScreenVec, WireEnd, WireId};
use easylabs_graph_view::FlowDirection;
use easylabs_ir::Dim;
use egui::Rect;
use egui::accesskit::Role;
use egui_kittest::kittest::{NodeT as _, Queryable as _};

const NODES: [(&str, &str); 4] = [
    ("input_ids_1", "input_ids_1 \u{2013} Input ids"),
    ("embedding_1", "embedding_1 \u{2013} Embedding"),
    ("linear_1", "linear_1 \u{2013} Linear"),
    ("relu_1", "relu_1 \u{2013} ReLU"),
];

fn assert_same_rect(found: Rect, drawn: Rect, what: &str) {
    let off = (found.min - drawn.min).length() + (found.max - drawn.max).length();
    assert!(off < 0.01, "{what}: tree {found:?}, drawn {drawn:?}");
}

/// The place of every node in the tree is the rectangle it is drawn in, in window
/// coordinates, as far as the canvas shows it.
fn every_node_is_where_it_is_drawn(app: App) {
    let harness = harness(app);
    let canvas = harness.state().last().rect;
    for (node, name) in NODES {
        let found = harness.get_by_label(name).rect();
        let drawn = harness.state().node_rect(node).intersect(canvas);
        assert_same_rect(found, drawn, node);
    }
}

#[test]
fn every_node_is_where_it_is_drawn_at_the_start() {
    every_node_is_where_it_is_drawn(App::new());
}

#[test]
fn every_node_is_where_it_is_drawn_after_zoom_and_pan() {
    let mut app = App::new();
    app.state.view.zoom = 1.5;
    app.state.view.pan = ScreenVec::new(-140.0, 30.0);
    every_node_is_where_it_is_drawn(app);
}

#[test]
fn every_node_is_where_it_is_drawn_from_top_to_bottom() {
    let mut app = App::new();
    app.settings.flow = FlowDirection::TopToBottom;
    every_node_is_where_it_is_drawn(app);
}

/// The sample moved so far to the left that nothing of it is in sight.
fn out_of_sight() -> App {
    let mut app = App::new();
    app.state.view.pan = ScreenVec::new(-2000.0, 80.0);
    app
}

/// Where such an element would be drawn, something else stands in a window: a program that
/// clicks there for a person would hit that.
#[test]
fn an_element_out_of_sight_has_no_place() {
    let harness = harness(out_of_sight());
    for name in [
        "embedding_1 \u{2013} Embedding",
        "Input x of linear_1",
        "Wire embedding_1.out \u{2192} linear_1.x",
        "Model output 1",
    ] {
        let found = harness.get_by_label(name).accesskit_node();
        assert_eq!(found.bounding_box(), None, "{name}");
    }
}

#[test]
fn a_click_on_an_element_out_of_sight_chooses_it_and_brings_it_into_sight() {
    let mut harness = harness(out_of_sight());
    let embedding = "embedding_1 \u{2013} Embedding";
    harness.get_by_label(embedding).click_accesskit();
    harness.run();
    let app = harness.state();
    assert_eq!(app.state.focus, Focus::Node(id("embedding_1")));
    assert!(app.state.selection.contains(&id("embedding_1")));
    assert!(app.last().rect.contains_rect(app.node_rect("embedding_1")));
    let canvas = app.last().id;
    assert!(harness.ctx.memory(|memory| memory.has_focus(canvas)));

    // A port, a wire and a place of the model output node only take the focus.
    let (node, input) = (id("linear_1"), "x".to_owned());
    let wire = WireId(WireEnd::Input {
        node: node.clone(),
        input: input.clone(),
    });
    for (name, focus) in [
        (
            "Input x of linear_1",
            Focus::Port(PortAddr::Input { node, input }),
        ),
        (
            "Wire embedding_1.out \u{2192} linear_1.x",
            Focus::Wire(wire),
        ),
        ("Model output 1", Focus::OutputSlot(0)),
    ] {
        harness.get_by_label(name).click_accesskit();
        harness.run();
        let app = harness.state();
        assert_eq!(app.state.focus, focus, "{name}");
        assert!(app.state.selection.contains(&id("embedding_1")), "{name}");
        assert_eq!(app.doc.revision(), 0, "{name} changes nothing");
    }
}

#[test]
fn nodes_ports_and_wires_have_names_and_roles() {
    let harness = harness(App::new());
    for (_, name) in NODES {
        let node = harness.get_by_label(name);
        assert_eq!(node.accesskit_node().role(), Role::Group, "{name}");
    }
    for name in [
        "Input x of linear_1",
        "Output out of embedding_1",
        "Input ids of input_ids_1",
        "Wire embedding_1.out \u{2192} linear_1.x",
        "Wire linear_1.out \u{2192} model output 1",
        "Model output 1",
        "Free place for a new model output",
    ] {
        let found = harness.get_by_label(name);
        assert_eq!(found.accesskit_node().role(), Role::Button, "{name}");
    }
    let canvas = harness.get_by_label("Model graph \u{201c}sample\u{201d}");
    assert_eq!(canvas.accesskit_node().role(), Role::Group);
    let description = canvas.accesskit_node().description().unwrap_or_default();
    assert!(description.contains("4 blocks"), "{description}");
}

#[test]
fn a_port_tells_where_it_is_wired_from() {
    let harness = harness(App::new());
    let port = harness.get_by_label("Input x of linear_1");
    let description = port.accesskit_node().description().unwrap_or_default();
    assert!(
        description.contains("connected to embedding_1.out"),
        "{description}"
    );
}

#[test]
fn no_element_is_without_a_name() {
    let mut app = App::new();
    app.settings.minimap = true;
    let harness = harness(app);
    easylabs_egui_kit::testing::assert_named(&harness);
}

#[test]
fn a_selected_node_is_marked_selected() {
    let mut harness = harness(App::new());
    let at = harness.state().node_header("linear_1");
    click(&mut harness, at, none());
    let linear = harness.get_by_label("linear_1 \u{2013} Linear");
    assert_eq!(linear.accesskit_node().is_selected(), Some(true));
    let relu = harness.get_by_label("relu_1 \u{2013} ReLU");
    assert_eq!(relu.accesskit_node().is_selected(), Some(false));
    assert!(harness.state().state.selection.contains(&id("linear_1")));
}

#[test]
fn the_canvas_points_at_the_element_in_focus() {
    let mut harness = harness(App::new());
    let at = harness.state().node_header("linear_1");
    click(&mut harness, at, none());
    let canvas = harness.get_by_label("Model graph \u{201c}sample\u{201d}");
    assert!(canvas.accesskit_node().is_focused_in_tree());
    let active = canvas
        .accesskit_node()
        .active_descendant()
        .expect("the canvas names the element in focus");
    let linear = harness.get_by_label("linear_1 \u{2013} Linear");
    assert_eq!(active.id(), linear.accesskit_node().id());
    assert!(
        linear.is_focused(),
        "a screen reader treats the active element as focused"
    );
}

/// The same graph is checked again, for example after a file of the project changed, and the
/// answer names another problem at the same node.
#[test]
fn another_problem_of_a_graph_that_did_not_change_is_read_out() {
    let mut app = App::new();
    app.annotations = Some(annotated(app.doc.stamp()));
    let mut harness = harness(app);
    let described = |harness: &egui_kittest::Harness<'_, App>| {
        let linear = harness.get_by_label("linear_1 \u{2013} Linear");
        linear.accesskit_node().description().unwrap_or_default()
    };
    let before = described(&harness);
    assert!(before.contains("Code EL-API-232"), "{before}");

    let mut again = annotated(harness.state().doc.stamp());
    let found = again.node_problems.values_mut();
    for problem in found.chain(again.port_problems.values_mut()).flatten() {
        problem.code = "EL-API-231".to_owned();
    }
    harness.state_mut().annotations = Some(again);
    harness.run();
    let after = described(&harness);
    assert!(after.contains("Code EL-API-231"), "{after}");
    assert!(!after.contains("Code EL-API-232"), "{after}");
}

/// The answer to a second check of the same graph may also give an output another shape, for
/// example after a block of the project changed.
#[test]
fn another_shape_in_a_graph_that_did_not_change_is_read_out() {
    let mut app = App::new();
    app.annotations = Some(annotated(app.doc.stamp()));
    let mut harness = harness(app);
    let described = |harness: &egui_kittest::Harness<'_, App>| {
        let linear = harness.get_by_label("linear_1 \u{2013} Linear");
        linear.accesskit_node().description().unwrap_or_default()
    };
    let before = described(&harness);
    assert!(!before.contains("48"), "{before}");

    let mut again = annotated(harness.state().doc.stamp());
    for found in again.port_types.values_mut() {
        for length in &mut found.shape {
            if *length == Dim::Fixed(32) {
                *length = Dim::Fixed(48);
            }
        }
    }
    harness.state_mut().annotations = Some(again);
    harness.run();
    let after = described(&harness);
    assert!(after.contains("48"), "{after}");
}
