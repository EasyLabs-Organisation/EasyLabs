//! Names, places and announcements for assistive technology, and the visible focus.

mod common;

use common::SMALL;
use easylabs_egui_kit::testing::{assert_idle, assert_named, harness_with_theme};
use easylabs_egui_kit::{a11y, focus, primary_button, theme_of};
use easylabs_theme::{Role, Scale, ThemeKind};
use egui::accesskit::{Live, Role as A11yRole};
use egui::epaint::{RectShape, Shape};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT as _, Queryable as _};

#[derive(Default)]
struct Clicks {
    saved: u32,
}

#[test]
fn an_announcement_reaches_a_polite_status_node_and_stays() {
    let mut harness = harness_with_theme(
        ThemeKind::Dark,
        Scale::default(),
        SMALL,
        Clicks::default(),
        |ui, clicks| {
            if primary_button(ui, "Save").clicked() {
                clicks.saved += 1;
                a11y::announce(ui.ctx(), format!("Saved {} times", clicks.saved));
            }
        },
    );
    assert!(harness.query_by_role(A11yRole::Status).is_none());
    assert_eq!(a11y::announcement(&harness.ctx), None);

    harness
        .get_by_role_and_label(A11yRole::Button, "Save")
        .click();
    harness.run();
    let status = harness.get_by_role(A11yRole::Status);
    assert_eq!(
        status.accesskit_node().label().as_deref(),
        Some("Saved 1 times")
    );
    assert_eq!(status.accesskit_node().live(), Live::Polite);
    let window = egui::Rect::from_min_size(egui::Pos2::ZERO, SMALL.into());
    assert!(window.contains_rect(status.rect()), "{:?}", status.rect());

    // The node outlives the frame of the announcement, and a new one replaces it.
    harness.run_steps(3);
    harness.get_by_role_and_label(A11yRole::Status, "Saved 1 times");
    harness
        .get_by_role_and_label(A11yRole::Button, "Save")
        .click();
    harness.run();
    harness.get_by_role_and_label(A11yRole::Status, "Saved 2 times");
    assert_eq!(
        a11y::announcement(&harness.ctx).as_deref(),
        Some("Saved 2 times")
    );
    assert_idle(&mut harness);
}

#[test]
fn name_and_bounds_can_be_set_for_any_node() {
    let harness = harness_with_theme(ThemeKind::Dark, Scale::default(), SMALL, (), |ui, ()| {
        let builder = egui::UiBuilder::new()
            .id_salt("drawn_by_hand")
            .accessibility_role(A11yRole::Group);
        let scope = ui.scope_builder(builder, |ui| {
            ui.allocate_exact_size(egui::vec2(120.0, 60.0), egui::Sense::hover());
        });
        let id = scope.response.id;
        a11y::name(ui.ctx(), id, "Model graph", Some("3 nodes, 2 wires"));
        a11y::set_bounds(ui.ctx(), id, scope.response.rect);
    });
    let node = harness.get_by_role_and_label(A11yRole::Group, "Model graph");
    assert_eq!(
        node.accesskit_node().description().as_deref(),
        Some("3 nodes, 2 wires")
    );
    let rect = node.rect();
    assert!(
        (rect.width() - 120.0).abs() < 0.5 && (rect.height() - 60.0).abs() < 0.5,
        "{rect:?}"
    );
}

#[test]
fn a_label_that_shows_a_short_form_is_read_whole() {
    const WHOLE: &str = "Offline: nothing is downloaded without your click.";
    let harness = harness_with_theme(ThemeKind::Dark, Scale::default(), SMALL, (), |ui, ()| {
        let shown = ui.label("Offline");
        a11y::whole_text(ui.ctx(), shown.id, WHOLE);
    });
    let label = harness.get_by_role(A11yRole::Label);
    assert_eq!(label.accesskit_node().value().as_deref(), Some(WHOLE));
}

/// Rect strokes in the colour of the focus ring that were drawn in the last frame.
fn focus_rings<S>(harness: &Harness<'_, S>) -> Vec<RectShape> {
    let ring = theme_of(&harness.ctx).color(Role::FocusRing);
    harness
        .output()
        .shapes
        .iter()
        .filter_map(|clipped| match &clipped.shape {
            Shape::Rect(rect) if rect.stroke.color == ring && rect.stroke.width > 0.0 => {
                Some(rect.clone())
            }
            _ => None,
        })
        .collect()
}

#[test]
fn the_widget_with_the_keyboard_focus_has_a_visible_ring() {
    let mut harness = harness_with_theme(ThemeKind::Dark, Scale::default(), SMALL, (), |ui, ()| {
        primary_button(ui, "First");
        let _ = ui.button("Second");
    });
    assert!(focus_rings(&harness).is_empty(), "a ring without focus");

    harness.key_press(egui::Key::Tab);
    harness.run();
    assert!(
        harness
            .get_by_role_and_label(A11yRole::Button, "First")
            .is_focused()
    );
    let rings = focus_rings(&harness);
    assert_eq!(rings.len(), 1, "{rings:?}");
    let button = harness
        .get_by_role_and_label(A11yRole::Button, "First")
        .rect();
    let metrics = *theme_of(&harness.ctx).metrics();
    assert_eq!(rings[0].stroke.width, metrics.focus_width);
    assert!(
        rings[0].rect.contains_rect(button) && rings[0].rect != button,
        "the ring {:?} does not surround the button {button:?}",
        rings[0].rect
    );

    // It moves with the focus, also to egui's own widgets.
    harness.key_press(egui::Key::Tab);
    harness.run();
    let second = harness
        .get_by_role_and_label(A11yRole::Button, "Second")
        .rect();
    let rings = focus_rings(&harness);
    assert_eq!(rings.len(), 1);
    assert!(rings[0].rect.contains_rect(second));
    assert_named(&harness);
    assert_idle(&mut harness);
}

/// A question that a click opens puts the focus on its safe answer in the frame of the click.
/// egui takes the focus from a widget whose response is read in a frame with a click elsewhere,
/// so the ring has to be drawn without reading it.
#[test]
fn a_widget_that_gets_the_focus_in_the_frame_of_a_click_keeps_it() {
    let mut harness = harness_with_theme(
        ThemeKind::Dark,
        Scale::default(),
        SMALL,
        false,
        |ui, asked| {
            let clicked = ui.button("Delete").clicked();
            *asked |= clicked;
            if *asked {
                let keep = primary_button(ui, "Keep it");
                if clicked {
                    keep.request_focus();
                }
            }
        },
    );
    harness
        .get_by_role_and_label(A11yRole::Button, "Delete")
        .click();
    harness.run();
    let keep = harness.get_by_role_and_label(A11yRole::Button, "Keep it");
    assert!(keep.is_focused(), "the click took the focus away again");
    let rings = focus_rings(&harness);
    assert_eq!(rings.len(), 1, "{rings:?}");
    assert!(rings[0].rect.contains_rect(keep.rect()));
}

#[test]
fn a_widget_that_draws_its_own_focus_gets_no_second_ring() {
    let mut harness = harness_with_theme(ThemeKind::Dark, Scale::default(), SMALL, (), |ui, ()| {
        let response = ui.button("Canvas");
        focus::draws_own_focus(ui.ctx(), response.id);
        if response.has_focus() {
            let theme = theme_of(ui.ctx());
            focus::paint_ring(ui.painter(), &theme, response.rect.shrink(4.0));
        }
    });
    harness.key_press(egui::Key::Tab);
    harness.run();
    let canvas = harness.get_by_role_and_label(A11yRole::Button, "Canvas");
    assert!(canvas.is_focused());
    let rings = focus_rings(&harness);
    assert_eq!(rings.len(), 1, "only the widget's own ring: {rings:?}");
    assert!(canvas.rect().contains_rect(rings[0].rect));
}

/// A canvas takes the focus from a click as well. It draws its ring only for someone who uses
/// the keyboard: after a click everybody sees what was clicked.
#[test]
fn what_was_used_last_says_whether_someone_uses_the_keyboard() {
    let mut harness = harness_with_theme(ThemeKind::Dark, Scale::default(), SMALL, (), |ui, ()| {
        let _ = ui.button("Canvas");
    });
    harness.key_press(egui::Key::Tab);
    harness.run();
    assert!(focus::by_keyboard(&harness.ctx), "Tab");
    let canvas = harness.get_by_role_and_label(A11yRole::Button, "Canvas");
    let at = canvas.rect().center();
    harness.hover_at(at);
    harness.run();
    assert!(focus::by_keyboard(&harness.ctx), "pointing alone is no use");
    for pressed in [true, false] {
        harness.event(egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        });
        harness.run();
        assert!(!focus::by_keyboard(&harness.ctx), "a click");
    }
    harness.run_steps(3);
    assert!(!focus::by_keyboard(&harness.ctx), "it stays that way");
    harness.key_press(egui::Key::ArrowDown);
    harness.run();
    assert!(focus::by_keyboard(&harness.ctx), "a key");
}
