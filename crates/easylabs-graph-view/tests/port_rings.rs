//! A ring around a port and the hint at the end of a wire being drawn leave the names of the
//! ports readable, and the ring around a node leaves the number of its problems readable.

mod common;

use common::{App, SIZE, annotated, button, click, drawn_shapes, drawn_texts, harness, id, none};
use easylabs_egui_kit::theme_of;
use easylabs_graph_model::{Focus, ScreenVec};
use easylabs_graph_view::{FlowDirection, arrange};
use easylabs_theme::Role;
use egui::{Color32, Key, Pos2, Rect, Shape, Vec2};
use egui_kittest::Harness;

/// Zooms at which the names of the ports are drawn, the smallest one first.
const ZOOMS: [f32; 3] = [0.6, 0.75, 1.0];

/// The names of the ports in the sample.
const NAMES: [&str; 5] = ["from the data: ids", "x", "out", "1", "new"];

/// The rings on the canvas: their middle and how far they reach. Every marker is filled.
fn rings(harness: &Harness<'_, App>) -> Vec<(Pos2, f32)> {
    drawn_shapes(harness)
        .iter()
        .filter_map(|shape| match shape {
            Shape::Circle(circle) if circle.fill == Color32::TRANSPARENT => {
                Some((circle.center, circle.radius + circle.stroke.width / 2.0))
            }
            _ => None,
        })
        .collect()
}

/// Checks that the canvas shows `count` rings and that none of them covers the name of a port.
#[track_caller]
fn assert_names_are_free(harness: &Harness<'_, App>, count: usize, case: &str) {
    let rings = rings(harness);
    assert_eq!(rings.len(), count, "{case}: rings");
    let texts = drawn_texts(harness);
    let names: Vec<_> = texts
        .iter()
        .filter(|(text, _)| NAMES.contains(&text.as_str()))
        .collect();
    assert!(!names.is_empty(), "{case}: the names are drawn");
    for (middle, reach) in rings {
        for (name, place) in &names {
            let away = place.distance_to_pos(middle);
            assert!(
                away > reach,
                "{case}: a ring reaches {reach}, “{name}” begins at {away}"
            );
        }
    }
}

/// Presses on the output of the embedding and pulls the wire to the input of `node`.
fn pull_wire_to(harness: &mut Harness<'_, App>, node: &str) {
    let from = harness.state().output_at("embedding_1", "out");
    let to = harness.state().input_at(node, "x");
    harness.hover_at(from);
    button(harness, from, true, none());
    harness.hover_at(to + Vec2::new(4.0, 2.0));
    harness.run();
}

/// Where the hint stands that a wire may end here.
fn hint(harness: &Harness<'_, App>) -> Rect {
    drawn_texts(harness)
        .into_iter()
        .find_map(|(text, place)| (text == "Release to connect").then_some(place))
        .expect("the hint is drawn")
}

#[test]
fn the_ring_of_a_problem_leaves_the_name_of_its_port_free() {
    for flow in [FlowDirection::LeftToRight, FlowDirection::TopToBottom] {
        for zoom in ZOOMS {
            let mut app = App::new();
            app.settings.flow = flow;
            app.state.view.zoom = zoom;
            if flow == FlowDirection::TopToBottom {
                let edit = arrange(&app.doc, &app.catalog, &app.config, &app.cache, flow)
                    .expect("arranges")
                    .expect("moves");
                app.history.commit(&mut app.doc, edit).expect("fits");
            }
            app.annotations = Some(annotated(app.doc.stamp()));
            assert_names_are_free(&harness(app), 1, &format!("{flow:?} at {zoom}"));
        }
    }
}

#[test]
fn the_rings_of_the_focus_and_of_the_chosen_end_leave_the_names_free() {
    for zoom in ZOOMS {
        let mut app = App::new();
        app.state.view.zoom = zoom;
        let mut harness = harness(app);
        // Onto a node, into its ports, on to its output, and connecting begins there.
        for key in [Key::Tab, Key::Enter, Key::ArrowDown, Key::Enter] {
            harness.key_press(key);
            harness.run();
        }
        assert!(harness.state().state.connect.is_some(), "it connects");
        assert_names_are_free(&harness, 2, &format!("at {zoom}"));
    }
}

#[test]
fn the_ring_where_a_wire_may_end_leaves_the_name_free() {
    for zoom in ZOOMS {
        let mut app = App::new();
        app.state.view.zoom = zoom;
        let mut harness = harness(app);
        pull_wire_to(&mut harness, "relu_1");
        let end = harness.state().input_at("relu_1", "x");
        assert!(
            rings(&harness).iter().any(|(middle, _)| *middle == end),
            "the end has a ring"
        );
        let count = rings(&harness).len();
        assert_names_are_free(&harness, count, &format!("at {zoom}"));
    }
}

#[test]
fn the_names_of_the_inputs_stand_in_line_with_the_title() {
    let mut harness = harness(App::new());
    // They stand there while the node is chosen.
    let header = harness.state().node_header("linear_1");
    click(&mut harness, header, none());
    let node = harness.state().node_rect("linear_1");
    let left_of = |wanted: &str| {
        drawn_texts(&harness)
            .into_iter()
            .find_map(|(text, place)| {
                (text == wanted && node.contains(place.center())).then_some(place.left())
            })
            .expect("the text is in the node")
    };
    assert!((left_of("Linear") - left_of("x")).abs() < 0.01);
}

#[test]
fn the_hint_at_the_end_of_a_wire_stands_below_the_node() {
    let mut harness = harness(App::new());
    pull_wire_to(&mut harness, "relu_1");
    let (hint, node) = (hint(&harness), harness.state().node_rect("relu_1"));
    assert!(hint.top() > node.bottom(), "{hint:?} and {node:?}");
}

#[test]
fn the_hint_at_the_end_of_a_wire_stays_in_sight() {
    let mut app = App::new();
    // The last row of the node is just above the lower edge of the window.
    app.state.view.pan = ScreenVec::new(60.0, 310.0);
    let mut harness = harness(app);
    pull_wire_to(&mut harness, "relu_1");
    let window = Rect::from_min_size(Pos2::ZERO, Vec2::from(SIZE));
    let hint = hint(&harness);
    assert!(window.contains_rect(hint), "{hint:?}");
}

/// The ring around a node with the keyboard focus runs through the corner at which the number
/// of its problems stands: the number is drawn above the ring.
#[test]
fn the_number_of_problems_lies_above_the_focus_ring() {
    let mut app = App::new();
    app.annotations = Some(annotated(app.doc.stamp()));
    let mut harness = harness(app);
    harness.key_press(Key::Tab);
    harness.run();
    harness.state_mut().state.focus = Focus::Node(id("linear_1"));
    harness.run();
    let color = theme_of(&harness.ctx).color(Role::FocusRing);
    let shapes = drawn_shapes(&harness);
    let ring = shapes
        .iter()
        .rposition(|shape| matches!(shape, Shape::Rect(rect) if rect.stroke.color == color))
        .expect("the node has a focus ring");
    let number = shapes
        .iter()
        .rposition(|shape| matches!(shape, Shape::Text(text) if text.galley.text() == "! 1"))
        .expect("the number of problems is drawn");
    assert!(number > ring, "the ring is painted over the number");
}
