//! The windows over the areas show no title bar of egui: their head is one row with the title
//! at the left and a cross named "Close" at the right. The head stays while the window scrolls,
//! and the cross closes the window.

mod common;
mod library_support;
mod update_support;

use common::{
    WIDE, create_project, fake_core, harness, open_project, press, save_settings, scratch_folder,
    services, wait_until_idle,
};
use easylabs_gui::App;
use egui::accesskit::Role;
use egui::{Key, Modifiers, Rect};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable as _;
use library_support::{calm, wait_for_text};
use std::time::Duration;
use update_support::{Releases, ask_for_updates, network, release};

/// A window of the program with a project open.
fn with_project(test: &str) -> Harness<'static, App> {
    let scratch = scratch_folder(test);
    save_settings(&scratch, |_| {});
    let core = fake_core(Duration::ZERO);
    create_project(&core, &scratch);
    let mut harness = harness(services(core, &scratch), WIDE);
    open_project(&mut harness);
    harness
}

/// Where the cross of the window `title` lies, after checking that the head is one row with
/// the title at the left and the cross at the right, at the top.
#[track_caller]
fn cross_of(harness: &Harness<'_, App>, title: &str) -> Rect {
    let window = harness.get_by_role_and_label(Role::Window, title);
    let heading = window.get_by_role_and_label(Role::Heading, title).rect();
    let cross = window.get_by_role_and_label(Role::Button, "Close").rect();
    let window = window.rect();
    assert!(
        heading.right() <= cross.left(),
        "{title}: {heading:?} {cross:?}"
    );
    assert!(
        cross.right() > window.right() - 40.0 && cross.top() < window.top() + 40.0,
        "{title}: the cross {cross:?} is not at the top right of {window:?}"
    );
    cross
}

/// Presses the cross of the window `title`; the window is gone then.
#[track_caller]
fn close(harness: &mut Harness<'static, App>, title: &str) {
    harness
        .get_by_role_and_label(Role::Window, title)
        .get_by_role_and_label(Role::Button, "Close")
        .click_accesskit();
    calm(harness);
    wait_until_idle(harness);
    assert!(
        harness
            .query_by_role_and_label(Role::Window, title)
            .is_none(),
        "{title} stays open"
    );
}

/// Presses the button `label`, scrolled into view first.
#[track_caller]
fn click(harness: &mut Harness<'static, App>, label: &str) {
    harness
        .get_by_role_and_label(Role::Button, label)
        .scroll_to_me();
    calm(harness);
    harness.get_by_role_and_label(Role::Button, label).click();
    calm(harness);
    wait_until_idle(harness);
}

#[test]
fn the_head_of_the_settings_stays_while_they_scroll() {
    let mut harness = with_project("head-settings");
    press(&mut harness, Modifiers::CTRL, Key::Comma);
    click(&mut harness, "Show all settings");
    let before = cross_of(&harness, "Settings");
    harness
        .get_by_role_and_label(Role::Button, "Reset all settings")
        .scroll_to_me();
    calm(&mut harness);
    assert_eq!(cross_of(&harness, "Settings"), before);
    close(&mut harness, "Settings");
}

#[test]
fn the_window_about_easylabs_has_the_head() {
    let mut harness = with_project("head-about");
    press(&mut harness, Modifiers::CTRL, Key::K);
    harness
        .get_by_role(Role::TextInput)
        .type_text("about easylabs");
    calm(&mut harness);
    press(&mut harness, Modifiers::NONE, Key::Enter);
    cross_of(&harness, "About EasyLabs");
    close(&mut harness, "About EasyLabs");
}

#[test]
fn the_window_try_it_has_the_head() {
    let mut harness = with_project("head-try-out");
    press(&mut harness, Modifiers::CTRL, Key::T);
    cross_of(&harness, "Try it");
    close(&mut harness, "Try it");
    assert!(!harness.state().state().try_out_open);
}

#[test]
fn the_window_agents_has_the_head() {
    let mut harness = with_project("head-agents");
    press(&mut harness, Modifiers::CTRL, Key::Comma);
    click(&mut harness, "Show all settings");
    click(&mut harness, "Agents of this project…");
    cross_of(&harness, "Agents");
    close(&mut harness, "Agents");
}

#[test]
fn the_window_updates_has_the_head() {
    let releases = Releases::answering(&[release("v99.0.0", "A release", "- one")]);
    let mut lab = update_support::open("head-updates", network(&releases), |_| {});
    ask_for_updates(&mut lab.harness);
    wait_for_text(&mut lab.harness, "Version 99.0.0 is available");
    cross_of(&lab.harness, "Updates");
    close(&mut lab.harness, "Updates");
}
