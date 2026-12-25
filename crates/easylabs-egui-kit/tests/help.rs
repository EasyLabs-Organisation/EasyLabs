//! A question mark explains something in place: when it is pointed at, clicked or reached with
//! the keyboard, and the explanation goes away the same ways.

mod common;

use common::{SMALL, tab_to};
use easylabs_egui_kit::testing::{
    assert_idle, assert_named, drawn_rows, harness_with_settings, test_settings,
};
use easylabs_egui_kit::{TextSize, ThemeSettings, help};
use easylabs_theme::{MIN_INTERACTIVE_PX, Scale, ThemeKind};
use egui::accesskit::Role;
use egui::{Key, Pos2, Rect};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT as _, Queryable as _};

const NAME: &str = "Learning rate";
const TEXT: &str = "How large the steps are that the model takes while it learns. Steps too large \
                    make it jump, and steps too small take long.";

/// A word with its question mark, and a button below.
fn word(settings: ThemeSettings, size: [f32; 2]) -> Harness<'static> {
    harness_with_settings(settings, size, (), |ui, ()| {
        ui.horizontal(|ui| {
            ui.label("How fast it learns");
            help(ui, NAME, TEXT);
        });
        let _ = ui.button("Go on");
    })
}

fn usual() -> Harness<'static> {
    word(test_settings(ThemeKind::Light, Scale::default()), SMALL)
}

/// Whether the explanation is to be seen.
fn explained(harness: &Harness<'_>) -> bool {
    drawn_rows(harness, |_| false)
        .iter()
        .any(|row| row.text.starts_with("How large"))
}

#[test]
fn it_is_a_button_named_by_what_it_explains() {
    let mut harness = usual();
    harness.run();
    let mark = harness.get_by_role_and_label(Role::Button, NAME);
    assert_eq!(mark.accesskit_node().description().as_deref(), Some(TEXT));
    assert!(!explained(&harness), "nobody asked yet");
    assert_named(&harness);
    assert_idle(&mut harness);
}

#[test]
fn the_explanation_comes_and_goes_with_the_keyboard_focus() {
    let mut harness = usual();
    tab_to(&mut harness, Role::Button, NAME, 2);
    assert!(explained(&harness));
    assert_named(&harness);
    assert_idle(&mut harness);

    harness.key_press(Key::Enter);
    harness.run();
    assert!(explained(&harness), "Enter puts it away");
    harness.key_press(Key::Escape);
    harness.run();
    assert!(!explained(&harness));

    tab_to(&mut harness, Role::Button, NAME, 2);
    assert!(explained(&harness));
    harness.key_press(Key::Tab);
    harness.run();
    assert!(!explained(&harness));
}

#[test]
fn a_click_shows_the_explanation_and_another_one_puts_it_away() {
    let mut harness = usual();
    let click = |harness: &mut Harness<'_>, name: &str| {
        harness.get_by_role_and_label(Role::Button, name).click();
        harness.run();
    };
    click(&mut harness, NAME);
    assert!(explained(&harness));
    click(&mut harness, NAME);
    assert!(!explained(&harness), "a second click");
    click(&mut harness, NAME);
    assert!(explained(&harness));
    click(&mut harness, "Go on");
    assert!(!explained(&harness), "a click elsewhere");
}

#[test]
fn the_explanation_shows_while_it_is_pointed_at() {
    let mut harness = usual();
    let place = harness.get_by_role_and_label(Role::Button, NAME).rect();
    harness.hover_at(place.center());
    // It waits for the pointer to rest.
    harness.run_steps(8);
    assert!(explained(&harness));
    harness.hover_at(Pos2::new(SMALL[0] - 1.0, SMALL[1] - 1.0));
    harness.run_steps(4);
    assert!(!explained(&harness));
}

#[test]
fn it_is_large_enough_and_its_text_stays_in_the_window_at_every_size() {
    for percent in [85, 100, 150, 200] {
        for width in [300.0, 480.0] {
            let settings = ThemeSettings {
                text_size: TextSize::new(percent).unwrap(),
                ..test_settings(ThemeKind::Dark, Scale::default())
            };
            let mut harness = word(settings, [width, 700.0]);
            tab_to(&mut harness, Role::Button, NAME, 2);
            let place = format!("{percent} % in {width}");
            let mark = harness.get_by_role_and_label(Role::Button, NAME).rect();
            assert!(mark.width() >= MIN_INTERACTIVE_PX, "{place}: {mark:?}");
            assert!(mark.height() >= MIN_INTERACTIVE_PX, "{place}: {mark:?}");
            assert!(explained(&harness), "{place}");
            let window = Rect::from_min_size(Pos2::ZERO, egui::vec2(width, 700.0));
            for row in drawn_rows(&harness, |_| false) {
                assert!(window.contains_rect(row.ink), "{place}: {row:?}");
            }
        }
    }
}
