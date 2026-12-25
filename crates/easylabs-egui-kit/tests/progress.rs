//! A row of progress with an optional cancel button.

mod common;

use common::{SMALL, tab_to, texts};
use easylabs_egui_kit::progress_row;
use easylabs_egui_kit::testing::{assert_idle, assert_named, harness_with_theme};
use easylabs_i18n::Language;
use easylabs_theme::{Scale, ThemeKind};
use egui::accesskit::Role;
use egui_kittest::kittest::{NodeT as _, Queryable as _};

#[test]
fn the_cancel_button_reports_its_click() {
    let cancel = texts(Language::En).cancel;
    let mut harness = harness_with_theme(
        ThemeKind::Dark,
        Scale::default(),
        SMALL,
        0_u32,
        |ui, clicks| {
            if progress_row(ui, "Downloading CUDA", Some(0.5), true) {
                *clicks += 1;
            }
        },
    );
    let bar = harness.get_by_role_and_label(Role::ProgressIndicator, "Downloading CUDA");
    assert_eq!(bar.accesskit_node().numeric_value(), Some(50.0));
    // The name is also shown as text, not only given to the bar.
    harness.get_by_role_and_label(Role::Label, "Downloading CUDA");
    assert_eq!(*harness.state(), 0);
    harness.get_by_role_and_label(Role::Button, &cancel).click();
    harness.run();
    assert_eq!(*harness.state(), 1);

    tab_to(&mut harness, Role::Button, &cancel, 4);
    harness.key_press(egui::Key::Enter);
    harness.run();
    assert_eq!(*harness.state(), 2);
    assert_named(&harness);
    assert_idle(&mut harness);
}

#[test]
fn a_task_that_cannot_be_cancelled_has_no_button() {
    let harness = harness_with_theme(ThemeKind::Light, Scale::default(), SMALL, (), |ui, ()| {
        assert!(!progress_row(ui, "Checking", Some(1.0), false));
    });
    let bar = harness.get_by_role_and_label(Role::ProgressIndicator, "Checking");
    assert_eq!(bar.accesskit_node().numeric_value(), Some(100.0));
    assert!(harness.query_by_role(Role::Button).is_none());
}

#[test]
fn progress_outside_zero_to_one_is_held_at_the_ends() {
    let harness = harness_with_theme(ThemeKind::Dark, Scale::default(), SMALL, (), |ui, ()| {
        progress_row(ui, "Below", Some(-0.5), false);
        progress_row(ui, "Above", Some(3.0), false);
        progress_row(ui, "Not a number", Some(f32::NAN), false);
    });
    let value = |label: &str| {
        harness
            .get_by_role_and_label(Role::ProgressIndicator, label)
            .accesskit_node()
            .numeric_value()
    };
    assert_eq!(value("Below"), Some(0.0));
    assert_eq!(value("Above"), Some(100.0));
    assert_eq!(value("Not a number"), None);
}
