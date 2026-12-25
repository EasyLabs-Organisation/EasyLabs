//! The command palette: opens with Ctrl+K, searches, runs with Enter or a click, closes
//! with Escape; finds and changes settings; says why an action cannot run.

mod common;

use common::{WIDE, fake_core, harness, press, save_settings, scratch_folder, services};
use easylabs_egui_kit::a11y;
use easylabs_egui_kit::theme_of;
use easylabs_workbench::{Dialog, ThemeChoice};
use egui::accesskit::Role;
use egui::{Key, Modifiers};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable as _;
use std::time::Duration;

fn palette_open(harness: &Harness<'_, easylabs_gui::App>) -> bool {
    harness.state().state().dialogs.contains(&Dialog::Palette)
}

fn type_query(harness: &mut Harness<'_, easylabs_gui::App>, query: &str) {
    harness.get_by_role(Role::TextInput).type_text(query);
    harness.run();
}

fn opened() -> Harness<'static, easylabs_gui::App> {
    let scratch = scratch_folder("palette");
    save_settings(&scratch, |_| {});
    let mut harness = harness(services(fake_core(Duration::ZERO), &scratch), WIDE);
    press(&mut harness, Modifiers::CTRL, Key::K);
    assert!(palette_open(&harness));
    harness
}

#[test]
fn ctrl_k_opens_the_palette_and_escape_closes_it() {
    let mut harness = opened();
    harness.get_by_role_and_label(Role::Dialog, "Search");
    press(&mut harness, Modifiers::NONE, Key::Escape);
    assert!(!palette_open(&harness));
    let dialog = harness.query_by_role_and_label(Role::Dialog, "Search");
    assert!(dialog.is_none());
}

/// Whoever opens the palette first sees a few things to do and how to find the rest; what is
/// typed takes the place of both.
#[test]
fn before_anything_is_typed_the_palette_says_how_to_find_the_rest() {
    const MORE: &str = "Type to find everything";
    let mut harness = opened();
    harness.get_by_label_contains(MORE);
    let offered = harness.query_by_label_contains("Open or create a project first");
    assert!(offered.is_none(), "it offers what cannot run");
    type_query(&mut harness, "library");
    assert!(harness.query_by_label_contains(MORE).is_none());
    harness.get_by_role_and_label(Role::Button, "Go to Library Ctrl+6");
}

#[test]
fn a_search_finds_an_action_and_enter_runs_it() {
    let mut harness = opened();
    type_query(&mut harness, "settings");
    press(&mut harness, Modifiers::NONE, Key::Enter);
    assert!(!palette_open(&harness));
    assert!(
        harness
            .state()
            .state()
            .dialogs
            .iter()
            .any(|dialog| matches!(dialog, Dialog::Settings(_)))
    );
}

#[test]
fn a_click_runs_an_entry() {
    let mut harness = opened();
    type_query(&mut harness, "library");
    harness
        .get_by_role_and_label(Role::Button, "Go to Library Ctrl+6")
        .click();
    harness.run();
    assert!(!palette_open(&harness));
    assert_eq!(
        harness.state().state().area,
        easylabs_workbench::Area::Library
    );
}

#[test]
fn a_setting_is_found_and_changed_from_the_palette() {
    let mut harness = opened();
    type_query(&mut harness, "theme light");
    press(&mut harness, Modifiers::NONE, Key::Enter);
    assert!(!palette_open(&harness));
    assert_eq!(
        harness.state().settings().appearance.theme,
        ThemeChoice::Light
    );
    assert!(!theme_of(&harness.ctx).is_dark());
}

#[test]
fn an_action_that_cannot_run_says_why() {
    let mut harness = opened();
    type_query(&mut harness, "close project");
    harness.get_by_label_contains("Open or create a project first");
    press(&mut harness, Modifiers::NONE, Key::Enter);
    assert!(palette_open(&harness), "the palette stays open");
    let said = a11y::announcement(&harness.ctx).unwrap_or_default();
    assert!(said.contains("Close project"), "{said}");
}

/// The keyboard stays in the search field while Up and Down choose, so a screen reader hears
/// which line Enter would run.
#[test]
fn the_chosen_line_is_said_with_every_choice() {
    let mut harness = opened();
    let said = |harness: &Harness<'_, easylabs_gui::App>| {
        a11y::announcement(&harness.ctx).unwrap_or_default()
    };
    type_query(&mut harness, "go to");
    let first = said(&harness);
    assert!(!first.is_empty(), "what is typed chooses the first line");
    press(&mut harness, Modifiers::NONE, Key::ArrowDown);
    let second = said(&harness);
    assert_ne!(second, first);
    press(&mut harness, Modifiers::NONE, Key::ArrowUp);
    assert_eq!(said(&harness), first);

    // What was said is what Enter runs.
    type_query(&mut harness, " library");
    assert_eq!(said(&harness), "Go to Library");
    press(&mut harness, Modifiers::NONE, Key::Enter);
    assert_eq!(
        harness.state().state().area,
        easylabs_workbench::Area::Library
    );
}
