//! One frame around a node says its state: that it has a problem, or else that it is chosen. The
//! ring of the keyboard focus comes on top of it only while someone uses the keyboard.

mod common;

use common::{App, annotated, click, drawn_shapes, harness, id, none};
use easylabs_egui_kit::theme_of;
use easylabs_graph_model::{Edit, Focus, NodeGroup};
use easylabs_theme::Role;
use egui::{Color32, Key, Pos2, Rect, Shape};
use egui_kittest::Harness;

/// The colours of the frames around `place`, heavier than the thin edge every box has, from
/// the back to the front.
fn frames(harness: &Harness<'_, App>, place: Rect) -> Vec<Color32> {
    let thin = theme_of(&harness.ctx).metrics().hairline;
    let near = place.expand(12.0);
    drawn_shapes(harness)
        .iter()
        .filter_map(|shape| match shape {
            Shape::Rect(rect)
                if rect.stroke.width > thin
                    && near.contains_rect(rect.rect)
                    && rect.rect.expand(1.0).contains_rect(place) =>
            {
                Some(rect.stroke.color)
            }
            _ => None,
        })
        .collect()
}

/// The frames around the node `node`.
fn around(harness: &Harness<'_, App>, node: &str) -> Vec<Color32> {
    frames(harness, harness.state().node_rect(node))
}

/// The colours of `roles` in the theme in force.
fn colors<const N: usize>(harness: &Harness<'_, App>, roles: [Role; N]) -> [Color32; N] {
    roles.map(|role| theme_of(&harness.ctx).color(role))
}

/// The sample with a problem at `linear_1`.
fn with_problem() -> App {
    let mut app = App::new();
    app.annotations = Some(annotated(app.doc.stamp()));
    app
}

#[test]
fn a_node_has_one_frame_whatever_is_clicked() {
    let mut harness = harness(with_problem());
    let [danger, chosen] = colors(&harness, [Role::Danger, Role::NodeSelected]);
    assert_eq!(around(&harness, "embedding_1"), []);
    assert_eq!(around(&harness, "linear_1"), [danger]);

    let plain = harness.state().node_header("embedding_1");
    click(&mut harness, plain, none());
    assert_eq!(around(&harness, "embedding_1"), [chosen]);
    assert_eq!(around(&harness, "linear_1"), [danger]);

    let broken = harness.state().node_header("linear_1");
    click(&mut harness, broken, none());
    assert_eq!(around(&harness, "embedding_1"), []);
    assert_eq!(around(&harness, "linear_1"), [danger], "the problem counts");
}

/// The frame of a node with a problem does not say that it is chosen. Its title bar does.
#[test]
fn the_title_bar_of_a_chosen_node_has_the_colour_of_a_choice() {
    let mut harness = harness(with_problem());
    let [tint] = colors(&harness, [Role::SelectionBg]);
    let tinted = |harness: &Harness<'_, App>| {
        let title = harness.state().node_header("linear_1");
        drawn_shapes(harness).iter().any(
            |shape| matches!(shape, Shape::Rect(rect) if rect.fill == tint && rect.rect.contains(title)),
        )
    };
    assert!(!tinted(&harness));
    let title = harness.state().node_header("linear_1");
    click(&mut harness, title, none());
    assert!(tinted(&harness));
}

#[test]
fn the_ring_of_the_focus_comes_and_goes_with_the_keyboard() {
    let mut harness = harness(App::new());
    let [chosen, ring] = colors(&harness, [Role::NodeSelected, Role::FocusRing]);
    let node = harness.state().node_header("embedding_1");
    click(&mut harness, node, none());
    assert_eq!(around(&harness, "embedding_1"), [chosen], "a click");

    harness.key_press(Key::ArrowRight);
    harness.run();
    assert_eq!(harness.state().state.focus, Focus::Node(id("linear_1")));
    assert_eq!(around(&harness, "linear_1"), [ring], "the arrows");

    click(&mut harness, node, none());
    assert_eq!(around(&harness, "embedding_1"), [chosen], "a click again");
    assert_eq!(around(&harness, "linear_1"), []);
}

/// Whoever clicks beside every node has nothing chosen, and no ring runs around the whole canvas.
#[test]
fn the_canvas_has_a_ring_only_for_the_keyboard() {
    let mut harness = harness(App::new());
    let [ring] = colors(&harness, [Role::FocusRing]);
    let canvas = harness.state().last().rect;
    let ringed = |harness: &Harness<'_, App>| {
        drawn_shapes(harness).iter().any(
            |shape| matches!(shape, Shape::Rect(rect) if rect.stroke.color == ring && canvas.contains_rect(rect.rect)),
        )
    };
    click(&mut harness, Pos2::new(120.0, 520.0), none());
    assert_eq!(harness.state().state.focus, Focus::None);
    assert!(!ringed(&harness));
    // Escape clears what is chosen and stays on the canvas.
    harness.key_press(Key::Escape);
    harness.run();
    assert_eq!(harness.state().state.focus, Focus::None);
    assert!(ringed(&harness));
}

#[test]
fn a_collapsed_group_has_one_frame_too() {
    let mut app = App::new();
    let mut group = NodeGroup::new("head", "Head", [id("linear_1"), id("relu_1")]);
    group.collapsed = true;
    app.doc
        .apply(&Edit::SetGroups {
            before: Vec::new(),
            after: vec![group],
        })
        .expect("the group fits");
    let mut harness = harness(app);
    let place = |harness: &Harness<'_, App>| {
        let drawn = harness.state().last().group_rect("head");
        drawn.expect("the box is drawn")
    };
    let [chosen] = colors(&harness, [Role::NodeSelected]);
    assert_eq!(frames(&harness, place(&harness)), []);
    let middle = place(&harness).center();
    click(&mut harness, middle, none());
    assert_eq!(frames(&harness, place(&harness)), [chosen]);
}
