//! The pointer on the canvas: what a click, a drag and the wheel do to the document and the
//! editing session.

mod common;

use common::{App, button, click, drag, harness, id, none, port};
use easylabs_egui_kit::testing::harness_with_theme;
use easylabs_graph_model::{CanvasPoint, CanvasRequest, Focus, HitTarget, WireEnd, WireId};
use easylabs_theme::{Scale, ThemeKind};
use egui::{Event, Modifiers, MouseWheelUnit, Pos2, ScrollArea, TouchPhase, Vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable as _;

/// The sample in a canvas `canvas` points high inside a scroll area at most `area` points
/// high, with room to scroll to and a button below the area: a pane of a low window.
fn in_a_scroll_area(area: f32, canvas: f32) -> Harness<'static, App> {
    let mut harness = harness_with_theme(
        ThemeKind::Dark,
        Scale::default(),
        [600.0, 400.0],
        App::new(),
        move |ui, app: &mut App| {
            ScrollArea::vertical().max_height(area).show(ui, |ui| {
                let size = Vec2::new(ui.available_width(), canvas);
                ui.allocate_ui(size, |ui| app.show(ui));
                ui.add_space(400.0);
            });
            let _ = ui.button("Below");
        },
    );
    harness.run();
    harness
}

/// Turns the wheel at `at` by `points`; less than nothing goes down.
fn wheel(harness: &mut Harness<'_, App>, at: Pos2, points: f32) {
    harness.hover_at(at);
    harness.event(Event::MouseWheel {
        unit: MouseWheelUnit::Point,
        delta: Vec2::new(0.0, points),
        phase: TouchPhase::Move,
        source: egui::MouseWheelSource::Unknown,
        modifiers: Modifiers::NONE,
    });
    harness.run();
}

#[test]
fn a_click_selects_a_node() {
    let mut harness = harness(App::new());
    let at = harness.state().node_header("embedding_1");
    click(&mut harness, at, none());
    let app = harness.state();
    assert!(app.state.selection.contains(&id("embedding_1")));
    assert_eq!(app.state.selection.len(), 1);
    assert_eq!(app.state.focus, Focus::Node(id("embedding_1")));
    assert!(
        app.doc.revision() == 0,
        "a click changes nothing in the document"
    );
}

#[test]
fn dragging_a_node_moves_it_in_one_undo_step() {
    let mut harness = harness(App::new());
    let before = harness.state().doc.position(&id("embedding_1"));
    let from = harness.state().node_header("embedding_1");
    drag(&mut harness, from, from + Vec2::new(120.0, 60.0), 6);
    let app = harness.state_mut();
    let moved = app.doc.position(&id("embedding_1")).expect("placed");
    let start = before.expect("placed");
    assert!(
        (moved.x - start.x - 120.0).abs() < 0.01,
        "moved to {moved:?}"
    );
    assert!(
        (moved.y - start.y - 60.0).abs() < 0.01,
        "moved to {moved:?}"
    );
    assert_eq!(app.history.undo_len(), 1, "the whole drag is one step");
    app.history.undo(&mut app.doc).expect("undo");
    assert_eq!(app.doc.position(&id("embedding_1")), before);
}

#[test]
fn dragging_from_an_output_to_an_input_connects() {
    let mut harness = harness(App::new());
    let from = harness.state().output_at("embedding_1", "out");
    let to = harness.state().input_at("relu_1", "x");
    drag(&mut harness, from, to, 4);
    let app = harness.state();
    let end = WireEnd::Input {
        node: id("relu_1"),
        input: "x".to_owned(),
    };
    assert_eq!(app.doc.source_of(&end), Some(&port("embedding_1", "out")));
    assert_eq!(app.history.undo_len(), 1);
    assert!(
        app.announced()
            .iter()
            .any(|key| key == "graph.connect.done")
    );
}

#[test]
fn a_click_on_a_wire_selects_it() {
    let mut harness = harness(App::new());
    let from = harness.state().output_at("input_ids_1", "out");
    let to = harness.state().input_at("embedding_1", "x");
    // The wire runs level between the two ports: its middle lies on the straight line.
    let middle = Pos2::new((from.x + to.x) / 2.0, (from.y + to.y) / 2.0);
    click(&mut harness, middle, none());
    let wire = WireId(WireEnd::Input {
        node: id("embedding_1"),
        input: "x".to_owned(),
    });
    assert_eq!(harness.state().state.focus, Focus::Wire(wire));
}

#[test]
fn ctrl_and_the_wheel_zoom_about_the_pointer() {
    let mut harness = harness(App::new());
    let at = harness.state().node_header("linear_1") + Vec2::new(10.0, 30.0);
    let under = harness.state().last().projection.to_canvas(at);
    harness.hover_at(at);
    harness.event(Event::MouseWheel {
        unit: MouseWheelUnit::Point,
        delta: Vec2::new(0.0, 100.0),
        phase: TouchPhase::Move,
        source: egui::MouseWheelSource::Unknown,
        modifiers: Modifiers::COMMAND,
    });
    harness.run();
    let app = harness.state();
    assert!(
        app.state.view.zoom > 1.1,
        "zoomed in to {}",
        app.state.view.zoom
    );
    let still = app.last().projection.to_display(under);
    assert!(
        still.distance(at) < 0.01,
        "the point under the pointer stays: {still:?}"
    );
    assert_eq!(
        harness.ctx.zoom_factor(),
        1.0,
        "the window itself does not zoom"
    );
}

#[test]
fn the_wheel_alone_moves_the_view() {
    let mut harness = harness(App::new());
    let at = harness.state().node_header("linear_1");
    let pan = harness.state().state.view.pan;
    wheel(&mut harness, at, -40.0);
    let view = harness.state().state.view;
    assert_eq!(view.zoom, 1.0);
    assert!(
        (view.pan.y - (pan.y - 40.0)).abs() < 0.01,
        "panned to {:?}",
        view.pan
    );
}

#[test]
fn the_wheel_over_the_canvas_scrolls_nothing_around_it() {
    let mut harness = in_a_scroll_area(300.0, 200.0);
    let canvas = harness.state().last().rect;
    let pan = harness.state().state.view.pan;
    wheel(&mut harness, canvas.center(), -40.0);
    let app = harness.state();
    assert!(
        (app.state.view.pan.y - (pan.y - 40.0)).abs() < 0.01,
        "panned to {:?}",
        app.state.view.pan
    );
    assert_eq!(
        app.last().rect,
        canvas,
        "what holds the canvas stays where it is"
    );
    let beside = Pos2::new(canvas.center().x, canvas.max.y + 40.0);
    let pan = app.state.view.pan;
    wheel(&mut harness, beside, -40.0);
    let app = harness.state();
    assert!(
        app.last().rect.min.y < canvas.min.y - 30.0,
        "beside the canvas the wheel scrolls what holds it: {:?}",
        app.last().rect
    );
    assert_eq!(app.state.view.pan, pan, "and leaves the canvas alone");
}

#[test]
fn where_the_canvas_is_scrolled_out_of_sight_the_pointer_is_not_on_it() {
    let mut harness = in_a_scroll_area(100.0, 300.0);
    let below = harness.get_by_label("Below").rect().center();
    let canvas = harness.state().last().rect;
    assert!(
        canvas.contains(below),
        "a hidden part of the canvas lies there"
    );
    let pan = harness.state().state.view.pan;
    click(&mut harness, below, none());
    wheel(&mut harness, below, -40.0);
    let app = harness.state();
    let focused = harness.ctx.memory(|memory| memory.has_focus(app.last().id));
    assert!(!focused, "a click on the button leaves the focus alone");
    assert_eq!(app.state.view.pan, pan, "nor does the wheel move the view");
}

#[test]
fn where_next_to_nothing_is_left_the_canvas_keeps_a_least_height() {
    let harness = in_a_scroll_area(300.0, 0.0);
    let canvas = harness.state().last().rect;
    assert!(
        canvas.height() >= 3.0 * 28.0 - 0.01,
        "room for three controls one above the other: {canvas:?}"
    );
}

#[test]
fn a_frame_selects_the_nodes_it_touches() {
    let mut harness = harness(App::new());
    let first = harness.state().node_rect("embedding_1");
    let second = harness.state().node_rect("relu_1");
    let start = Pos2::new(first.min.x - 20.0, first.min.y - 20.0);
    let end = Pos2::new(second.max.x + 20.0, second.max.y + 10.0);
    drag(&mut harness, start, end, 3);
    let selection = &harness.state().state.selection;
    for node in ["embedding_1", "linear_1", "relu_1"] {
        assert!(selection.contains(&id(node)), "{node} is in the frame");
    }
    assert!(!selection.contains(&id("input_ids_1")));
    assert_eq!(harness.state().doc.revision(), 0);
}

#[test]
fn holding_a_node_without_moving_asks_for_no_frame() {
    let mut harness = harness(App::new());
    let at = harness.state().node_header("embedding_1");
    harness.hover_at(at);
    button(&mut harness, at, true, none());
    harness.run();
    easylabs_egui_kit::testing::assert_idle(&mut harness);
    button(&mut harness, at, false, none());
    harness.run();
    assert_eq!(harness.state().doc.revision(), 0, "no move, no edit");
}

#[test]
fn the_secondary_button_asks_for_a_context_menu() {
    let mut harness = harness(App::new());
    let at = harness.state().node_header("relu_1");
    harness.hover_at(at);
    for pressed in [true, false] {
        harness.event(Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Secondary,
            pressed,
            modifiers: Modifiers::NONE,
        });
    }
    harness.run();
    let asked = harness.state().requests();
    assert!(
        asked.iter().any(|request| matches!(
            request,
            CanvasRequest::ContextMenu { target: HitTarget::NodeHeader(node), .. } if *node == id("relu_1")
        )),
        "asked for {asked:?}"
    );
}

#[test]
fn a_click_beside_the_canvas_is_not_its_business() {
    let mut app = App::new();
    app.with_neighbours = true;
    let mut harness = harness(app);
    let canvas = harness.state().last().rect;
    let before = harness.get_by_label("Before").rect().center();
    assert!(!canvas.contains(before));
    click(&mut harness, before, none());
    let app = harness.state();
    assert!(app.state.selection.is_empty());
    assert_eq!(app.state.gesture, easylabs_graph_model::Gesture::Idle);
    assert_eq!(app.doc.revision(), 0);
}

#[test]
fn a_double_click_on_empty_canvas_asks_for_the_block_search() {
    let mut harness = harness(App::new());
    let rect = harness.state().last().rect;
    let empty = Pos2::new(rect.min.x + 30.0, rect.max.y - 30.0);
    let canvas_point = harness.state().last().projection.to_canvas(empty);
    harness.hover_at(empty);
    harness.run();
    // The harness moves the clock a quarter second per frame, longer than a double click
    // may take: both clicks go into one frame.
    for pressed in [true, false, true, false] {
        harness.input_mut().events.push(Event::PointerButton {
            pos: empty,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        });
    }
    harness.run();
    let asked = harness.state().requests();
    let wanted = CanvasRequest::AddNodeAt(CanvasPoint::new(canvas_point.x, canvas_point.y));
    assert!(asked.contains(&wanted), "asked for {asked:?}");
}
