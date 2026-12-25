//! Ctrl+Z lands in the document in front: a text field with the focus, the window the user
//! worked in last, otherwise the area shown. Closing with unsaved changes asks first.

mod common;

use common::recording::{RecordingArea, Shared};
use common::{
    WIDE, click_at, create_project, fake_core, harness_with, open_project, press, save_settings,
    scratch_folder, services, wait_until_idle,
};
use easylabs_gui::Areas;
use easylabs_workbench::{Area, Dialog, ThemeChoice};
use egui::accesskit::Role;
use egui::{Key, Modifiers, ViewportCommand, ViewportEvent, ViewportId, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable as _;
use std::time::Duration;

fn with_recording_design(test: &str) -> (Harness<'static, easylabs_gui::App>, Shared) {
    let scratch = scratch_folder(test);
    save_settings(&scratch, |_| {});
    let core = fake_core(Duration::ZERO);
    create_project(&core, &scratch);
    let log = Shared::default();
    let areas = Areas::standard().with(Box::new(RecordingArea::new(Area::Design, &log)));
    let mut harness = harness_with(services(core, &scratch), areas, WIDE);
    open_project(&mut harness);
    press(&mut harness, Modifiers::CTRL, Key::Num2);
    (harness, log)
}

/// Clicks `label` and waits until the window is idle again: a click may change a setting.
fn click(harness: &mut Harness<'_, easylabs_gui::App>, label: &str) {
    harness.get_by_role_and_label(Role::Button, label).click();
    wait_until_idle(harness);
}

#[test]
fn ctrl_z_goes_to_the_area_then_to_the_settings_in_front_then_back_to_the_area() {
    let (mut harness, log) = with_recording_design("undo-route");
    click(&mut harness, "Add one");
    click(&mut harness, "Add one");
    assert_eq!(log.get().value, 2);
    press(&mut harness, Modifiers::CTRL, Key::Z);
    assert_eq!(log.get().value, 1, "undo in the area");

    press(&mut harness, Modifiers::CTRL, Key::Comma);
    click(&mut harness, "Light");
    assert_eq!(
        harness.state().settings().appearance.theme,
        ThemeChoice::Light
    );
    press(&mut harness, Modifiers::CTRL, Key::Z);
    assert_eq!(
        harness.state().settings().appearance.theme,
        ThemeChoice::Dark,
        "undo in the settings window"
    );
    assert_eq!(log.get().value, 1, "the area is left alone");
    press(&mut harness, Modifiers::CTRL, Key::Y);
    assert_eq!(
        harness.state().settings().appearance.theme,
        ThemeChoice::Light
    );

    // A click beside the settings closes them, and the area is in front again.
    let settings = harness.get_by_role_and_label(Role::Window, "Settings");
    let beside = settings.rect().right_center() + vec2(60.0, 0.0);
    click_at(&mut harness, beside);
    assert!(harness.state().state().dialogs.is_empty());
    press(&mut harness, Modifiers::CTRL, Key::Z);
    assert_eq!(log.get().value, 0, "undo in the area again");
    assert_eq!(
        harness.state().settings().appearance.theme,
        ThemeChoice::Light
    );
}

#[test]
fn ctrl_z_in_a_text_field_stays_in_the_text_field() {
    let (mut harness, log) = with_recording_design("undo-text");
    click(&mut harness, "Add one");
    let field = harness.get_by_role(Role::TextInput);
    field.focus();
    harness.run();
    harness.get_by_role(Role::TextInput).type_text("abc");
    harness.run();
    press(&mut harness, Modifiers::CTRL, Key::Z);
    assert_eq!(log.get().value, 1, "the document is left alone");
}

fn request_close(harness: &mut Harness<'_, easylabs_gui::App>) {
    harness
        .input_mut()
        .viewports
        .entry(ViewportId::ROOT)
        .or_default()
        .events
        .push(ViewportEvent::Close);
    harness.step();
}

fn commands(harness: &Harness<'_, easylabs_gui::App>) -> Vec<ViewportCommand> {
    harness
        .output()
        .viewport_output
        .get(&ViewportId::ROOT)
        .map(|viewport| viewport.commands.clone())
        .unwrap_or_default()
}

#[test]
fn closing_with_unsaved_changes_asks_first() {
    let (mut harness, log) = with_recording_design("unsaved");
    log.get().unsaved = true;

    request_close(&mut harness);
    assert!(commands(&harness).contains(&ViewportCommand::CancelClose));
    harness.run();
    harness.get_by_role_and_label(Role::Dialog, "Save your changes?");
    click(&mut harness, "Keep working");
    assert!(
        !harness
            .state()
            .state()
            .dialogs
            .contains(&Dialog::UnsavedChanges)
    );

    request_close(&mut harness);
    assert!(commands(&harness).contains(&ViewportCommand::CancelClose));
    harness.run();
    harness
        .get_by_role_and_label(Role::Button, "Save and close")
        .click();
    // The save ends at once here: the window is told to close in one of the next frames.
    harness.step();
    let mut closes = commands(&harness).contains(&ViewportCommand::Close);
    harness.step();
    closes |= commands(&harness).contains(&ViewportCommand::Close);
    assert_eq!(log.get().saved, 1);
    assert!(closes);
}

#[test]
fn closing_without_changes_closes() {
    let (mut harness, _log) = with_recording_design("no-unsaved");
    request_close(&mut harness);
    assert!(!commands(&harness).contains(&ViewportCommand::CancelClose));
}

/// "Try it" is open beside the area, and the person works in either.
#[test]
fn moving_the_focus_with_the_keyboard_brings_its_window_to_the_front() {
    let (mut harness, log) = with_recording_design("undo-focus");
    click(&mut harness, "Add one");
    assert_eq!(log.get().value, 1);
    press(&mut harness, Modifiers::CTRL, Key::T);
    assert!(harness.state().state().try_out_open);
    press(&mut harness, Modifiers::CTRL, Key::Z);
    assert_eq!(log.get().value, 1, "“Try it” is in front");
    // Back to the area without the pointer: the focus goes to a control of the area.
    harness
        .get_by_role_and_label(Role::Button, "Add one")
        .focus();
    harness.run();
    press(&mut harness, Modifiers::CTRL, Key::Z);
    assert_eq!(log.get().value, 0, "undo in the area that has the focus");
}
