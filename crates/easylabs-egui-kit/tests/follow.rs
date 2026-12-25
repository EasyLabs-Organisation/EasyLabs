//! What gets the keyboard focus comes into view, in every scroll area around it, and nothing
//! else moves anything.

mod common;

use common::SMALL;
use easylabs_egui_kit::testing::{
    assert_idle, assert_named, harness_with_settings, harness_with_theme, test_settings,
};
use easylabs_egui_kit::{ThemeSettings, fit, focus, page, pane, theme_of};
use easylabs_theme::{Scale, ThemeKind};
use egui::accesskit::Role;
use egui::{
    Align, Button, Event, Key, Modifiers, MouseWheelSource, MouseWheelUnit, Rect, ScrollArea,
    TouchPhase, Ui, vec2,
};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT as _, Queryable as _};

/// More frames than anything needs to come into view.
const FRAMES: usize = 12;

/// How many rows there are: more than any window of these tests shows at once.
const ROWS: usize = 20;

/// The heights of a window in which a pane with a list and a strip keeps both in view, then its
/// header only, then nothing: the whole pane scrolls, with the list in it.
const HEIGHTS: [f32; 4] = [SMALL[1], 150.0, 110.0, 80.0];

/// The buttons "Row 1" to "Row 20", one below the other.
fn rows(ui: &mut Ui) {
    for number in 1..=ROWS {
        let _ = ui.button(format!("Row {number}"));
    }
}

/// The rows in a scroll area of their own, and the button "Go" in the strip of the pane.
fn rows_with_strip(ui: &mut Ui) {
    page::footer(ui, "go", |ui| ui.button("Go"));
    ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, rows);
}

/// The rows in a low scroll area of their own, and the buttons "Button 1" to "Button 20" below.
fn rows_above_buttons(ui: &mut Ui) {
    ScrollArea::vertical().max_height(100.0).show(ui, rows);
    for number in 1..=ROWS {
        let _ = ui.button(format!("Button {number}"));
    }
}

/// With motion reduced, as tests want it, and with motion, as the program starts: then the
/// scroll areas of egui glide, and their bars fade in.
fn both_motions() -> [ThemeSettings; 2] {
    let settings = test_settings(ThemeKind::Dark, Scale::default());
    [true, false].map(|reduce_motion| ThemeSettings {
        reduce_motion,
        ..settings
    })
}

/// A pane in a window of `size`, its body drawn by `body`.
fn in_pane(size: [f32; 2], body: fn(&mut Ui)) -> Harness<'static, ()> {
    in_pane_with(test_settings(ThemeKind::Dark, Scale::default()), size, body)
}

/// Like [`in_pane`], with every setting given.
fn in_pane_with(
    settings: ThemeSettings,
    size: [f32; 2],
    body: fn(&mut Ui),
) -> Harness<'static, ()> {
    harness_with_settings(settings, size, (), move |ui, ()| {
        pane(ui, "list", "List", "", body);
    })
}

/// The button `label` as it was drawn last: where all of it stands, and the part of it that
/// is in view.
#[track_caller]
fn drawn<S>(harness: &Harness<'_, S>, label: &str) -> (Rect, Rect) {
    let button = harness.get_by_role_and_label(Role::Button, label);
    let (node, _) = button.accesskit_node().locate();
    harness
        .ctx
        .viewport(|viewport| {
            let mut widgets = viewport.prev_pass.widgets.layers();
            widgets.find_map(|(_, layer)| {
                let widget = layer
                    .iter()
                    .find(|widget| widget.id.accesskit_id() == node)?;
                Some((widget.rect, widget.interact_rect))
            })
        })
        .expect("the button was drawn")
}

#[track_caller]
fn assert_in_view<S>(harness: &Harness<'_, S>, label: &str) {
    let (whole, seen) = drawn(harness, label);
    let missing = whole.size() - seen.size();
    assert!(
        seen.is_positive() && missing.max_elem() < 0.5,
        "of {label} at {whole:?} only {seen:?} is in view"
    );
}

#[track_caller]
fn assert_focused<S>(harness: &Harness<'_, S>, label: &str) {
    let button = harness.get_by_role_and_label(Role::Button, label);
    assert!(button.is_focused(), "{label} has not got the focus");
}

#[track_caller]
fn assert_reached<S>(harness: &Harness<'_, S>, label: &str) {
    assert_focused(harness, label);
    assert_in_view(harness, label);
}

/// Gives the button `label` the focus, as a screen reader does.
#[track_caller]
fn give_focus<S>(harness: &mut Harness<'_, S>, label: &str) {
    harness.get_by_role_and_label(Role::Button, label).focus();
    harness.run_steps(FRAMES);
    assert_focused(harness, label);
}

/// Presses `key` with `modifiers` once for each row of `numbers`, which has to be the next one
/// in that direction, and looks whether the row is in view then.
#[track_caller]
fn walk<S>(
    harness: &mut Harness<'_, S>,
    (modifiers, key): (Modifiers, Key),
    numbers: impl IntoIterator<Item = usize>,
) {
    for number in numbers {
        harness.key_press_modifiers(modifiers, key);
        harness.run_steps(FRAMES);
        assert_reached(harness, &format!("Row {number}"));
    }
}

const TAB: (Modifiers, Key) = (Modifiers::NONE, Key::Tab);
const BACK: (Modifiers, Key) = (Modifiers::SHIFT, Key::Tab);
const DOWN: (Modifiers, Key) = (Modifiers::NONE, Key::ArrowDown);
const UP: (Modifiers, Key) = (Modifiers::NONE, Key::ArrowUp);

/// Turns the wheel over the middle of the window until what stands there has moved by `points`.
fn wheel<S>(harness: &mut Harness<'_, S>, points: f32) {
    harness.hover_at(harness.ctx.content_rect().center());
    harness.event(Event::MouseWheel {
        unit: MouseWheelUnit::Point,
        delta: vec2(0.0, points),
        phase: TouchPhase::Move,
        source: MouseWheelSource::Unknown,
        modifiers: Modifiers::NONE,
    });
    harness.run_steps(FRAMES);
}

#[test]
fn the_keyboard_brings_what_it_reaches_into_view() {
    let mut harness = in_pane(SMALL, rows);
    walk(&mut harness, TAB, 1..=ROWS);
    walk(&mut harness, BACK, (1..ROWS).rev());
    walk(&mut harness, DOWN, 2..=ROWS);
    walk(&mut harness, UP, (1..ROWS).rev());
    assert_named(&harness);
    assert_idle(&mut harness);
}

#[test]
fn a_list_in_a_low_pane_and_the_pane_around_it_both_follow() {
    for height in HEIGHTS {
        let mut harness = in_pane([SMALL[0], height], rows_with_strip);
        give_focus(&mut harness, "Go");
        assert_reached(&harness, "Go");
        walk(&mut harness, TAB, 1..=ROWS);
        walk(&mut harness, BACK, (1..ROWS).rev());
        assert_idle(&mut harness);
    }
}

#[test]
fn a_list_in_a_dialog_and_the_dialog_around_it_both_follow() {
    // So low that the body of the dialog does not show all of the list.
    let mut harness = harness_with_theme(
        ThemeKind::Dark,
        Scale::default(),
        [SMALL[0], 180.0],
        (),
        |ui, ()| {
            let body = |ui: &mut Ui| {
                let _ = ui.button("All of them");
                let height = fit::list_height(ui.ctx(), 200.0);
                ScrollArea::vertical().max_height(height).show(ui, rows);
            };
            fit::fitted(ui, "rows", body, |ui| ui.button("Close"));
        },
    );
    give_focus(&mut harness, "All of them");
    walk(&mut harness, TAB, 1..=ROWS);
    walk(&mut harness, BACK, (1..ROWS).rev());
    assert_idle(&mut harness);
}

#[test]
fn it_is_in_view_in_the_frame_in_which_the_focus_comes() {
    // From the end of the pane into the middle of the list and back: both have to move, in
    // opposite directions, and nothing may glide there.
    let labels = [
        "Button 20",
        "Row 20",
        "Button 1",
        "Row 1",
        "Button 10",
        "Row 10",
    ];
    for settings in both_motions() {
        for height in HEIGHTS {
            let mut harness = in_pane_with(settings, [SMALL[0], height], rows_above_buttons);
            for label in labels {
                harness.get_by_role_and_label(Role::Button, label).focus();
                harness.step();
                assert_reached(&harness, label);
            }
            harness.run_steps(FRAMES);
            assert_reached(&harness, "Row 10");
            assert_idle(&mut harness);
        }
    }
}

#[test]
fn an_area_that_scrolls_both_ways_follows_along_both() {
    let mut harness = in_pane(SMALL, |ui| {
        ScrollArea::both().show(ui, |ui| {
            for row in 1..=6 {
                ui.horizontal(|ui| {
                    for column in 1..=6 {
                        let button = Button::new(format!("{row} {column}"));
                        let _ = ui.add_sized(vec2(150.0, 60.0), button);
                    }
                });
            }
        });
    });
    for label in ["6 6", "1 1", "1 6", "6 1", "3 4"] {
        give_focus(&mut harness, label);
        assert_in_view(&harness, label);
    }
    assert_idle(&mut harness);
}

#[test]
fn neither_the_header_nor_the_strip_covers_what_is_reached() {
    let mut harness = harness_with_theme(
        ThemeKind::Dark,
        Scale::default(),
        SMALL,
        Rect::NOTHING,
        |ui, header| {
            *header = pane(ui, "list", "List", "", rows_with_strip).header;
        },
    );
    for row in ["Row 20", "Row 1", "Row 12", "Row 5"] {
        give_focus(&mut harness, row);
        assert_in_view(&harness, row);
        let (row, _) = drawn(&harness, row);
        let (strip, _) = drawn(&harness, "Go");
        let header = *harness.state();
        assert!(
            header.bottom() <= row.top() && row.bottom() <= strip.top(),
            "the row at {row:?} between the header at {header:?} and the strip at {strip:?}"
        );
    }
}

#[test]
fn what_is_reached_stands_clear_of_where_the_content_fades_out() {
    let mut harness = harness_with_theme(
        ThemeKind::Dark,
        Scale::default(),
        SMALL,
        Rect::NOTHING,
        |ui, header| {
            *header = pane(ui, "list", "List", "", rows).header;
        },
    );
    let fade = theme_of(&harness.ctx).scroll_fade();
    assert!(fade > 0.0);
    for (direction, numbers) in [
        (TAB, (1..=ROWS).collect::<Vec<_>>()),
        (BACK, (1..ROWS).rev().collect()),
    ] {
        for number in numbers {
            walk(&mut harness, direction, [number]);
            let (row, _) = drawn(&harness, &format!("Row {number}"));
            let (top, bottom) = (
                harness.state().bottom(),
                harness.ctx.content_rect().bottom(),
            );
            // Beyond the first and the last row there is nothing that could fade out.
            let above = number > 2 && row.top() - top < fade - 0.5;
            let below = number + 2 < ROWS && bottom - row.bottom() < fade - 0.5;
            assert!(
                !above && !below,
                "Row {number} at {row:?}: {top} to {bottom}"
            );
        }
    }
    assert_idle(&mut harness);
}

#[test]
fn a_screen_reader_moves_every_scroll_area_around_what_it_asks_for() {
    let mut harness = in_pane([SMALL[0], 110.0], rows_with_strip);
    for label in ["Row 20", "Row 7", "Go"] {
        harness
            .get_by_role_and_label(Role::Button, label)
            .scroll_to_me();
        harness.run_steps(FRAMES);
        assert_in_view(&harness, label);
    }
    assert_idle(&mut harness);
}

#[test]
fn what_is_in_view_already_stays_where_it_is() {
    let mut harness = in_pane(SMALL, rows);
    let before = drawn(&harness, "Row 1");
    let passes = harness.ctx.cumulative_pass_nr();
    let frames = harness.ctx.cumulative_frame_nr();
    walk(&mut harness, TAB, 1..=3);
    assert_eq!(drawn(&harness, "Row 1"), before);
    let passes = harness.ctx.cumulative_pass_nr() - passes;
    let frames = harness.ctx.cumulative_frame_nr() - frames;
    assert_eq!(passes, frames, "a frame was drawn twice for nothing");
}

#[test]
fn what_is_higher_than_the_pane_fills_it() {
    let tall = |ui: &mut Ui| {
        let _ = ui.button("First");
        let _ = ui.add_sized(vec2(200.0, 600.0), Button::new("Tall"));
        let _ = ui.button("Last");
    };
    let mut harness = in_pane(SMALL, tall);
    // From above its beginning comes into view, from below its end.
    give_focus(&mut harness, "First");
    give_focus(&mut harness, "Tall");
    let (whole, from_above) = drawn(&harness, "Tall");
    assert!(
        (whole.top() - from_above.top()).abs() < 0.5,
        "{from_above:?} of {whole:?}"
    );
    give_focus(&mut harness, "Last");
    assert_in_view(&harness, "Last");
    give_focus(&mut harness, "Tall");
    let (whole, from_below) = drawn(&harness, "Tall");
    assert!(
        (whole.bottom() - from_below.bottom()).abs() < 0.5,
        "{from_below:?} of {whole:?}"
    );
    assert!(
        (from_above.height() - from_below.height()).abs() < 0.5,
        "{from_above:?} then {from_below:?}"
    );

    // Where it fills the pane already, nothing moves.
    let mut harness = in_pane(SMALL, tall);
    wheel(&mut harness, -200.0);
    let before = drawn(&harness, "Tall");
    assert!(
        (before.1.height() - from_above.height()).abs() < 0.5,
        "{before:?}"
    );
    give_focus(&mut harness, "Tall");
    assert_eq!(drawn(&harness, "Tall"), before);
}

#[test]
fn whoever_scrolls_on_is_not_pulled_back_to_the_focus() {
    let mut harness = in_pane(SMALL, rows);
    give_focus(&mut harness, "Row 1");
    let (before, _) = drawn(&harness, "Row 1");
    wheel(&mut harness, -200.0);
    assert_focused(&harness, "Row 1");
    let (after, seen) = drawn(&harness, "Row 1");
    assert!(
        after.bottom() < before.top() && !seen.is_positive(),
        "the row went back: {before:?} then {after:?}"
    );
    // The next step of the keyboard starts from there, and brings back what it reaches.
    walk(&mut harness, TAB, [2]);
}

#[test]
fn nothing_moves_under_the_pointer() {
    // The lower edge of the pane cuts the button off, and a click on what is left of it gives
    // it the focus.
    let mut harness = in_pane(SMALL, |ui| {
        ui.add_space(ui.available_height() - 4.0);
        let edge = ui.button("Edge");
        if edge.clicked() {
            edge.request_focus();
        }
    });
    let (whole, seen) = drawn(&harness, "Edge");
    assert!(
        seen.is_positive() && seen.bottom() < whole.bottom() - 4.0,
        "{seen:?} of {whole:?}"
    );
    harness.hover_at(seen.center());
    harness.drag_at(seen.center());
    harness.drop_at(seen.center());
    harness.run_steps(FRAMES);
    assert_focused(&harness, "Edge");
    // Its edge is thicker with the focus, which can make it a point narrower. It stands where
    // it stood, and as much of it is cut off.
    let (now, still_seen) = drawn(&harness, "Edge");
    assert_eq!(
        (now.min, now.max.y, still_seen.max.y),
        (whole.min, whole.max.y, seen.max.y)
    );
}

#[test]
fn what_a_click_elsewhere_gives_the_focus_comes_into_view() {
    // It may come up with the click: until then the pane has nothing to scroll, and with motion
    // its bar appears a frame late.
    for settings in both_motions() {
        for starts_open in [true, false] {
            let mut harness =
                harness_with_settings(settings, SMALL, starts_open, |ui, open: &mut bool| {
                    pane(ui, "list", "List", "", |ui| {
                        let clicked = ui.button("To the end").clicked();
                        *open |= clicked;
                        if *open {
                            rows(ui);
                            let end = ui.button("End");
                            if clicked {
                                end.request_focus();
                            }
                        }
                    });
                });
            harness
                .get_by_role_and_label(Role::Button, "To the end")
                .click();
            harness.run_steps(FRAMES);
            assert_reached(&harness, "End");
            assert_idle(&mut harness);
        }
    }
}

#[test]
fn what_scrolls_to_its_own_focus_as_well_comes_to_rest_in_view() {
    let mut harness = in_pane(SMALL, |ui| {
        for number in 1..=ROWS {
            let row = ui.button(format!("Row {number}"));
            if row.gained_focus() {
                row.scroll_to_me(Some(Align::TOP));
            }
        }
    });
    for label in ["Row 12", "Row 20", "Row 2"] {
        give_focus(&mut harness, label);
        assert_in_view(&harness, label);
        let there = drawn(&harness, label);
        assert_idle(&mut harness);
        harness.run_steps(FRAMES);
        assert_eq!(drawn(&harness, label), there);
    }
}

#[test]
fn a_widget_hears_once_that_the_focus_has_come_to_it() {
    let mut harness = harness_with_theme(
        ThemeKind::Dark,
        Scale::default(),
        SMALL,
        [0; 3],
        |ui, heard: &mut [usize; 3]| {
            for (number, heard) in heard.iter_mut().enumerate() {
                let row = ui.button(format!("Row {number}"));
                if focus::arrived(ui.ctx(), row.id) {
                    *heard += 1;
                }
            }
        },
    );
    walk(&mut harness, TAB, [0]);
    walk(&mut harness, DOWN, [1, 2]);
    walk(&mut harness, BACK, [1]);
    assert_eq!(*harness.state(), [1, 2, 1]);
}
