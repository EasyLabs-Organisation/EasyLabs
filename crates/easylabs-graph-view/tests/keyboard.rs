//! The keyboard on the canvas: one stop in the Tab order, the key table inside it, and the
//! announcements it makes.

mod common;

use common::{App, click, harness, id, none, port};
use easylabs_graph_model::{CanvasRequest, Focus, PortAddr, WireEnd};
use egui::accesskit::Role;
use egui::{Key, Modifiers};
use egui_kittest::kittest::{NodeT as _, Queryable as _};

fn walking_app() -> App {
    let mut app = App::new();
    app.with_neighbours = true;
    app
}

/// The canvas widget in the accessibility tree.
const CANVAS: &str = "Model graph \u{201c}sample\u{201d}";

/// Whether the canvas holds the keyboard focus. With an element in focus inside it, the
/// canvas names that element as its active descendant, and a screen reader treats the
/// element as focused.
fn canvas_has_focus(harness: &egui_kittest::Harness<'_, App>) -> bool {
    harness
        .get_by_label(CANVAS)
        .accesskit_node()
        .is_focused_in_tree()
}

#[test]
fn tab_walks_in_arrows_enter_connect_escape_and_tab_walks_out() {
    let mut harness = harness(walking_app());

    harness.key_press(Key::Tab);
    harness.run();
    assert!(harness.get_by_label("Before").is_focused());

    harness.key_press(Key::Tab);
    harness.run();
    assert!(canvas_has_focus(&harness), "Tab reaches the canvas");
    let focus = harness.state().state.focus.clone();
    assert!(
        matches!(focus, Focus::Node(_)),
        "entering focuses a node: {focus:?}"
    );
    assert!(
        harness
            .state()
            .announced()
            .iter()
            .any(|key| key == "graph.canvas.name"),
        "entering says where the focus is"
    );

    // From the node nearest the middle, left until the first node.
    for _ in 0..3 {
        harness.key_press(Key::ArrowLeft);
    }
    harness.run();
    assert_eq!(harness.state().state.focus, Focus::Node(id("input_ids_1")));
    assert!(canvas_has_focus(&harness), "arrows stay inside the canvas");

    harness.key_press(Key::ArrowRight);
    harness.run();
    assert_eq!(harness.state().state.focus, Focus::Node(id("embedding_1")));

    // Enter goes into the ports: input x first, then the output.
    harness.key_press(Key::Enter);
    harness.run();
    let input = PortAddr::Input {
        node: id("embedding_1"),
        input: "x".to_owned(),
    };
    assert_eq!(harness.state().state.focus, Focus::Port(input));
    harness.key_press(Key::ArrowDown);
    harness.run();
    let output = PortAddr::Output {
        node: id("embedding_1"),
        port: "out".to_owned(),
    };
    assert_eq!(harness.state().state.focus, Focus::Port(output.clone()));

    // Enter on an output starts connecting; the arrows choose, Enter connects.
    harness.key_press(Key::Enter);
    harness.run();
    assert!(harness.state().state.connect.is_some());
    let relu_x = WireEnd::Input {
        node: id("relu_1"),
        input: "x".to_owned(),
    };
    for _ in 0..4 {
        let chosen = harness
            .state()
            .state
            .connect
            .as_ref()
            .and_then(|session| session.current().map(|candidate| candidate.to.clone()));
        if chosen.as_ref() == Some(&relu_x) {
            break;
        }
        harness.key_press(Key::ArrowDown);
        harness.run();
    }
    harness.key_press(Key::Enter);
    harness.run();
    let app = harness.state();
    assert_eq!(
        app.doc.source_of(&relu_x),
        Some(&port("embedding_1", "out"))
    );
    assert!(
        app.announced()
            .iter()
            .any(|key| key == "graph.connect.done")
    );

    // Esc leaves the ports for the node and keeps the focus in the canvas.
    harness.key_press(Key::Escape);
    harness.run();
    assert_eq!(harness.state().state.focus, Focus::Node(id("embedding_1")));
    assert!(canvas_has_focus(&harness));

    harness.key_press(Key::Tab);
    harness.run();
    assert!(
        harness.get_by_label("After").is_focused(),
        "Tab leaves the canvas"
    );
}

#[test]
fn delete_removes_the_selected_node() {
    let mut harness = harness(App::new());
    let at = harness.state().node_header("relu_1");
    click(&mut harness, at, none());
    harness.key_press(Key::Delete);
    harness.run();
    let app = harness.state();
    assert!(!app.doc.contains(&id("relu_1")));
    assert_eq!(app.history.undo_len(), 1);
    assert!(
        app.announced()
            .iter()
            .any(|key| key == "graph.nodes.deleted")
    );
}

#[test]
fn the_announcement_reaches_the_status_node() {
    let mut harness = harness(App::new());
    let at = harness.state().node_header("relu_1");
    click(&mut harness, at, none());
    harness.key_press(Key::Delete);
    harness.run();
    let status = harness.get_by_role(Role::Status);
    assert_eq!(
        status.accesskit_node().label().as_deref(),
        Some("1 block deleted. You can undo this.")
    );
}

#[test]
fn zoom_keys_zoom_the_canvas_and_not_the_window() {
    let mut harness = harness(App::new());
    let at = harness.state().node_header("relu_1");
    click(&mut harness, at, none());
    harness.key_press_modifiers(Modifiers::COMMAND, Key::Equals);
    harness.run();
    let zoom = harness.state().state.view.zoom;
    assert!((zoom - 1.25).abs() < 1e-4, "zoom {zoom}");
    assert_eq!(harness.ctx.zoom_factor(), 1.0);
    harness.key_press_modifiers(Modifiers::COMMAND, Key::Num0);
    harness.run();
    assert!((harness.state().state.view.zoom - 1.0).abs() < 1e-4);
}

#[test]
fn keys_do_nothing_while_the_canvas_has_no_focus() {
    let mut harness = harness(walking_app());
    let at = harness.state().node_header("relu_1");
    click(&mut harness, at, none());
    harness.get_by_label("After").focus();
    harness.run();
    harness.key_press(Key::Delete);
    harness.run();
    assert!(harness.state().doc.contains(&id("relu_1")));
}

#[test]
fn f2_asks_to_rename_the_node_in_focus() {
    let mut harness = harness(App::new());
    let at = harness.state().node_header("linear_1");
    click(&mut harness, at, none());
    harness.key_press(Key::F2);
    harness.run();
    assert!(
        harness
            .state()
            .requests()
            .contains(&CanvasRequest::Rename(id("linear_1")))
    );
}

#[test]
fn ctrl_arrow_nudges_the_selection_by_a_grid_step() {
    let mut harness = harness(App::new());
    let at = harness.state().node_header("relu_1");
    click(&mut harness, at, none());
    let before = harness.state().doc.position(&id("relu_1")).expect("placed");
    harness.key_press_modifiers(Modifiers::COMMAND, Key::ArrowRight);
    harness.run();
    let after = harness.state().doc.position(&id("relu_1")).expect("placed");
    assert_eq!(after.x - before.x, harness.state().config.grid_step);
    assert_eq!(after.y, before.y);
}

#[test]
fn copy_puts_the_selection_on_the_clipboard_request() {
    let mut harness = harness(App::new());
    let at = harness.state().node_header("relu_1");
    click(&mut harness, at, none());
    harness.event(egui::Event::Copy);
    harness.run();
    assert!(harness.state().requests().iter().any(
        |request| matches!(request, CanvasRequest::CopyText(text) if text.contains("relu_1"))
    ));
}

/// What the canvas copies, cuts or pastes is no business of anything else: egui would put a
/// marked text beside the canvas on the clipboard, in place of the nodes.
#[test]
fn the_clipboard_events_the_canvas_takes_reach_nothing_else() {
    use egui::Event;
    let mut harness = harness(App::new());
    let at = harness.state().node_header("relu_1");
    click(&mut harness, at, none());
    for event in [Event::Copy, Event::Cut, Event::Paste(String::new())] {
        harness.event(event.clone());
        harness.step();
        let is_left = harness.ctx.input(|input| input.events.contains(&event));
        assert!(!is_left, "{event:?} is still there for others");
    }
}
