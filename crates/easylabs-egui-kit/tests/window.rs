//! The head of a window without egui's title bar, and the frame of a question: the title at
//! the left, a cross at the right that the keyboard reaches first, and a frame with more room
//! than a popup.

mod common;

use common::SMALL;
use easylabs_egui_kit::testing::{assert_named, harness_with_theme};
use easylabs_egui_kit::{Icon, dialog_frame, icon_button, theme_of, window_head, window_head_with};
use easylabs_theme::{Scale, ThemeKind};
use egui::accesskit::Role;
use egui::{Key, Rect};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable as _;

#[track_caller]
fn place<S>(harness: &Harness<'_, S>, role: Role, label: &str) -> Rect {
    harness.get_by_role_and_label(role, label).rect()
}

#[test]
fn the_head_shows_the_title_at_the_left_and_the_cross_at_the_right() {
    let mut harness = harness_with_theme(
        ThemeKind::Light,
        Scale::default(),
        SMALL,
        0,
        |ui, closed| {
            if window_head(ui, "Settings", "Close").clicked() {
                *closed += 1;
            }
            let _ = ui.button("Below");
        },
    );
    let title = place(&harness, Role::Heading, "Settings");
    let cross = place(&harness, Role::Button, "Close");
    let below = place(&harness, Role::Button, "Below");
    assert!(title.right() <= cross.left(), "{title:?} {cross:?}");
    assert!(cross.center().x > SMALL[0] / 2.0, "at the right: {cross:?}");
    assert!(cross.bottom() <= below.top(), "{cross:?} {below:?}");
    assert_named(&harness);
    harness.get_by_role_and_label(Role::Button, "Close").click();
    harness.run();
    assert_eq!(*harness.state(), 1);
}

#[test]
fn the_keyboard_reaches_the_cross_first_then_what_stands_beside_the_title() {
    let mut harness =
        harness_with_theme(ThemeKind::Light, Scale::default(), SMALL, (), |ui, ()| {
            let _ = window_head_with(ui, "Settings", "Close", 2, |ui| {
                let _ = icon_button(ui, Icon::Undo, "Undo");
                let _ = icon_button(ui, Icon::Redo, "Redo");
            });
            let _ = ui.button("Below");
        });
    let title = place(&harness, Role::Heading, "Settings");
    let undo = place(&harness, Role::Button, "Undo");
    let redo = place(&harness, Role::Button, "Redo");
    let cross = place(&harness, Role::Button, "Close");
    assert!(title.right() <= undo.left(), "{title:?} {undo:?}");
    assert!(undo.right() <= redo.left() && redo.right() <= cross.left());
    for label in ["Close", "Undo", "Redo", "Below"] {
        harness.key_press(Key::Tab);
        harness.run();
        let node = harness.get_by_role_and_label(Role::Button, label);
        assert!(node.is_focused(), "{label}");
    }
}

#[test]
fn a_long_title_takes_more_lines_and_leaves_the_cross_in_view() {
    let title = "A very long title of a window that does not fit into one line of a narrow window";
    let harness = harness_with_theme(
        ThemeKind::Light,
        Scale::default(),
        [240.0, 320.0],
        (),
        |ui, ()| {
            let _ = window_head(ui, title, "Close");
        },
    );
    let heading = place(&harness, Role::Heading, title);
    let cross = place(&harness, Role::Button, "Close");
    assert!(cross.right() <= 240.0, "{cross:?}");
    assert!(heading.right() <= cross.left(), "{heading:?} {cross:?}");
    assert!(heading.height() > cross.height(), "it wraps: {heading:?}");
}

#[test]
fn a_question_has_more_room_than_a_popup_and_the_corners_of_a_window() {
    let harness = harness_with_theme(ThemeKind::Dark, Scale::default(), SMALL, (), |_, ()| {});
    let frame = dialog_frame(&harness.ctx);
    let theme = theme_of(&harness.ctx);
    let visuals = harness.ctx.global_style().visuals.clone();
    assert_eq!(frame.inner_margin, theme.margin(theme.metrics().gap_l));
    assert_eq!(frame.corner_radius, visuals.window_corner_radius);
    assert_eq!(frame.fill, visuals.window_fill);
}
