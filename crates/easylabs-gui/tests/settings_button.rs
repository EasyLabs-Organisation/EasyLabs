//! The button "Settings" stands last at the right end of the header, whatever the window looks
//! like: the areas on the left or in the header, the fixed or the free arrangement, with and
//! without a project, in small and large windows and with large text. It is always whole, lies on
//! nothing and opens the settings.

mod common;

use common::{
    click_at, create_project, fake_core, harness, open_project, press, save_settings,
    scratch_folder, services, wait_until_idle,
};
use easylabs_egui_kit::testing::region_rect;
use easylabs_egui_kit::theme_of;
use easylabs_gui::App;
use easylabs_i18n::Language;
use easylabs_workbench::{Arrangement, Dialog, Navigation};
use egui::accesskit::Role;
use egui::{Key, Modifiers, Pos2, Rect, Vec2, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT as _, Queryable as _};
use std::time::Duration;

/// From the least size the program allows to a large screen.
const SIZES: [Vec2; 7] = [
    vec2(480.0, 360.0),
    vec2(640.0, 480.0),
    vec2(800.0, 600.0),
    vec2(1024.0, 768.0),
    vec2(1180.0, 760.0),
    vec2(1366.0, 768.0),
    vec2(1920.0, 1080.0),
];

fn text(harness: &Harness<'_, App>, key: &str) -> String {
    harness.state().texts().text(key)
}

fn settings_open(harness: &Harness<'_, App>) -> bool {
    let dialogs = &harness.state().state().dialogs;
    dialogs
        .iter()
        .any(|dialog| matches!(dialog, Dialog::Settings(_)))
}

/// Every button of the header with its name.
fn buttons_of_the_header(harness: &Harness<'_, App>) -> Vec<(String, Rect)> {
    let header = text(harness, "shell.header");
    harness
        .get_by_role_and_label(Role::Region, &header)
        .children_recursive()
        .filter(|node| node.accesskit_node().role() == Role::Button)
        .map(|node| {
            let name = node.accesskit_node().label().unwrap_or_default();
            (name, node.rect())
        })
        .collect()
}

/// Checks the place of the button in the last frame of a window of `size`, and returns it.
#[track_caller]
fn the_last_button(harness: &Harness<'_, App>, size: Vec2, case: &str) -> Rect {
    let name = text(harness, "settings.title");
    // There is one in the whole window.
    let place = harness.get_by_role_and_label(Role::Button, &name).rect();
    let window = Rect::from_min_size(Pos2::ZERO, size);
    assert!(window.contains_rect(place), "{case}: {place:?}");
    let margin = theme_of(&harness.ctx).metrics().gap_m;
    assert!(
        window.right() - place.right() <= margin + 1.0,
        "{case}: {place:?} is not at the right end"
    );
    let header = region_rect(harness, &text(harness, "shell.header")).unwrap();
    assert!(
        header.expand(0.5).contains_rect(place),
        "{case}: {place:?} in {header:?}"
    );
    let buttons = buttons_of_the_header(harness);
    assert!(
        buttons.iter().any(|(button, _)| *button == name),
        "{case}: not in the header: {buttons:?}"
    );
    for (at, (button, rect)) in buttons.iter().enumerate() {
        if *button != name {
            // Areas without room beside the project have rows of their own below.
            assert!(
                rect.right() <= place.left() + 0.5 || rect.top() >= place.bottom() - 0.5,
                "{case}: {button} at {rect:?} beside {place:?}"
            );
        }
        for (other, beside) in &buttons[at + 1..] {
            assert!(
                !rect.shrink(0.5).intersects(beside.shrink(0.5)),
                "{case}: {button} at {rect:?} lies on {other} at {beside:?}"
            );
        }
    }
    place
}

/// Checks the button in every look and size with text at `percent`.
fn in_every_look(language: Language, percent: u16) {
    // Where the right end of the button is in the first look, for each size.
    let mut known: Option<Vec<Pos2>> = None;
    for navigation in [Navigation::Rail, Navigation::TopBar] {
        for arrangement in [Arrangement::Simple, Arrangement::Expert] {
            for project in [false, true] {
                let look = format!(
                    "{language:?}, {percent} %, {navigation:?}, {arrangement:?}, project: {project}"
                );
                let scratch = scratch_folder(&format!("settings-button-{language:?}-{percent}"));
                save_settings(&scratch, |settings| {
                    settings.language = Some(language);
                    settings.appearance.text_size_percent = percent;
                    settings.workspace.navigation = navigation;
                    settings.workspace.arrangement = arrangement;
                });
                let core = fake_core(Duration::ZERO);
                create_project(&core, &scratch);
                let mut harness = harness(services(core, &scratch), SIZES[0]);
                if project {
                    open_project(&mut harness);
                }
                let ends = SIZES.map(|size| {
                    let case = format!("{look}, {size:?}");
                    harness.set_size(size);
                    wait_until_idle(&mut harness);
                    let place = the_last_button(&harness, size, &case);
                    if size == SIZES[6] && percent == 100 {
                        let named = place.width() > 2.0 * place.height();
                        assert!(named, "{case}: its name has room: {place:?}");
                    }
                    click_at(&mut harness, place.center());
                    assert!(settings_open(&harness), "{case}: a click opens them");
                    press(&mut harness, Modifiers::NONE, Key::Escape);
                    assert!(!settings_open(&harness), "{case}: Escape closes them");
                    place.right_center()
                });
                let known = known.get_or_insert_with(|| ends.to_vec());
                for ((end, first), size) in ends.iter().zip(known.iter()).zip(SIZES) {
                    assert!(
                        (*end - *first).length() < 1.0,
                        "{look}, {size:?}: at {end:?}, in the first look at {first:?}"
                    );
                }
            }
        }
    }
}

#[test]
fn the_settings_are_last_at_the_top_right_in_every_look() {
    in_every_look(Language::En, 100);
}

#[test]
fn the_settings_are_last_at_the_top_right_in_german() {
    in_every_look(Language::De, 100);
}

#[test]
fn the_settings_are_last_at_the_top_right_with_the_largest_text() {
    in_every_look(Language::En, 200);
}

#[test]
fn the_settings_are_last_at_the_top_right_with_the_largest_text_in_german() {
    in_every_look(Language::De, 200);
}

/// The smallest window with everything in it twice as large has half the room: the header still
/// holds all of its buttons beside each other.
#[test]
fn the_header_has_room_for_every_button_in_half_the_smallest_window() {
    let size = vec2(240.0, 360.0);
    for project in [false, true] {
        let scratch = scratch_folder("settings-button-half");
        save_settings(&scratch, |_| {});
        let core = fake_core(Duration::ZERO);
        create_project(&core, &scratch);
        let mut harness = harness(services(core, &scratch), size);
        if project {
            open_project(&mut harness);
        }
        the_last_button(&harness, size, &format!("project: {project}"));
    }
}

/// The menu "View" stands beside the button and does not offer the settings a second time.
#[test]
fn the_menu_view_does_not_lead_to_the_settings_again() {
    let scratch = scratch_folder("settings-button-view");
    save_settings(&scratch, |_| {});
    let services = services(fake_core(Duration::ZERO), &scratch);
    let mut harness = harness(services, common::WIDE);
    harness.get_by_role_and_label(Role::Button, "View").click();
    wait_until_idle(&mut harness);
    harness.get_by_role_and_label(Role::Button, "About EasyLabs");
    let again = harness.query_by_role_and_label(Role::Button, "Open settings");
    assert!(again.is_none());
    harness.get_by_role_and_label(Role::Button, "Settings");
}
