//! The small button: large enough for a pointer, no higher than the other buttons, and its
//! label clear of its frame, at every text size and density, on one line and on several.

use easylabs_egui_kit::testing::{drawn_rows, harness_with_settings, test_settings};
use easylabs_egui_kit::{Density, SmallButton, TextSize, ThemeSettings, small_button};
use easylabs_theme::{MIN_INTERACTIVE_PX, Scale, ThemeKind};
use egui::accesskit::Role;
use egui_kittest::kittest::{NodeT as _, Queryable as _};

const SIZE: [f32; 2] = [640.0, 400.0];

/// The room between the letters of a label and the edge of its button at least: the line of
/// the frame, and half as much again.
const CLEAR: f32 = 1.5;

/// A label with letters that reach far up and far down.
const SHORT: &str = "Ändern: jpqg";

/// Such a label that takes several lines in a third of the window.
const LONG: &str = "Ändern, kopieren und noch einmal prüfen: jpqg, ÄÖÜ und jpqg";

#[test]
fn a_small_button_is_large_enough_and_its_label_keeps_clear_of_its_frame() {
    for percent in [85, 100, 125, 150, 200] {
        for density in [Density::COMPACT, Density::STANDARD, Density::COMFORTABLE] {
            let settings = ThemeSettings {
                text_size: TextSize::new(percent).unwrap(),
                density,
                ..test_settings(ThemeKind::Light, Scale::default())
            };
            let mut harness = harness_with_settings(settings, SIZE, (), |ui, ()| {
                small_button(ui, SHORT);
                let _ = ui.button("Save");
                ui.set_max_width(SIZE[0] / 3.0);
                small_button(ui, LONG);
            });
            harness.run();
            let rows = drawn_rows(&harness, |_| true);
            let height = |label: &str| {
                let button = harness.get_by_role_and_label(Role::Button, label);
                button.rect().height()
            };
            for (label, lines) in [(SHORT, 1..=1), (LONG, 2..=9)] {
                let place = format!("{percent} % {density:?} “{label}”");
                let button = harness.get_by_role_and_label(Role::Button, label).rect();
                assert!(button.height() >= MIN_INTERACTIVE_PX, "{place}: {button:?}");
                let letters: Vec<_> = rows
                    .iter()
                    .filter(|row| button.contains(row.ink.center()))
                    .collect();
                assert!(lines.contains(&letters.len()), "{place}: {letters:?}");
                for row in letters {
                    assert!(
                        button.shrink(CLEAR).contains_rect(row.ink),
                        "{place}: the letters {:?} reach the frame of {button:?}",
                        row.ink
                    );
                }
            }
            assert!(
                height(SHORT) <= height("Save"),
                "{percent} % {density:?}: {} is higher than {}",
                height(SHORT),
                height("Save")
            );
        }
    }
}

#[test]
fn a_small_button_leaves_the_buttons_after_it_as_they_are() {
    let settings = test_settings(ThemeKind::Dark, Scale::default());
    let mut harness = harness_with_settings(settings, SIZE, 0_u32, |ui, clicks: &mut u32| {
        let _ = ui.button("Before");
        ui.horizontal(|ui| {
            if small_button(ui, "Copy").clicked() {
                *clicks += 1;
            }
            let _ = ui.button("Beside");
        });
        ui.add_enabled(false, SmallButton::new("Not now"));
        let _ = ui.button("After");
    });
    harness.run();
    let height = |label: &str| {
        let button = harness.get_by_role_and_label(Role::Button, label);
        button.rect().height()
    };
    assert_eq!(height("Before"), height("Beside"));
    assert_eq!(height("Before"), height("After"));
    assert!(height("Copy") < height("Before"));
    let off = harness.get_by_role_and_label(Role::Button, "Not now");
    assert!(off.accesskit_node().is_disabled());

    harness.get_by_role_and_label(Role::Button, "Copy").click();
    harness.run();
    assert_eq!(*harness.state(), 1);
}
