//! Working with the keyboard alone: Enter runs the entry of the palette that has the
//! focus, the list of the palette stays where it was scrolled to, Escape closes the window
//! with the focus, the keys that edit text stay with a text field, Tab goes through the
//! header in reading order, and what a window or a menu takes of the keyboard goes back.

mod common;

use common::{
    WIDE, create_project, fake_core, gated::GatedCore, harness, open_project, press, save_settings,
    scratch_folder, services, services_of, wait_until_idle,
};
use easylabs_workbench::{Area, Arrangement, Dialog, KeyChord, Navigation};
use egui::accesskit::Role;
use egui::{Event, Key, Modifiers, MouseWheelUnit, TouchPhase, Vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT as _, Queryable as _};
use std::time::Duration;

type App = easylabs_gui::App;

fn window(
    test: &str,
    change: impl FnOnce(&mut easylabs_workbench::AppSettings),
) -> Harness<'static, App> {
    let scratch = scratch_folder(test);
    save_settings(&scratch, change);
    harness(services(fake_core(Duration::ZERO), &scratch), WIDE)
}

fn open(harness: &Harness<'_, App>, dialog: &Dialog) -> bool {
    harness.state().state().dialogs.contains(dialog)
}

fn settings_open(harness: &Harness<'_, App>) -> bool {
    harness
        .state()
        .state()
        .dialogs
        .iter()
        .any(|dialog| matches!(dialog, Dialog::Settings(_)))
}

#[test]
fn enter_runs_the_entry_of_the_palette_that_has_the_focus() {
    let mut harness = window("palette-focus", |_| {});
    press(&mut harness, Modifiers::CTRL, Key::K);
    harness.get_by_role(Role::TextInput).type_text("go to");
    harness.run();
    harness
        .get_by_role_and_label(Role::Button, "Go to Library Ctrl+6")
        .focus();
    harness.run();
    press(&mut harness, Modifiers::NONE, Key::Enter);
    assert!(!open(&harness, &Dialog::Palette));
    assert_eq!(harness.state().state().area, Area::Library);
}

#[test]
fn the_list_of_the_palette_stays_where_it_was_scrolled_to() {
    let mut harness = window("palette-scroll", |_| {});
    press(&mut harness, Modifiers::CTRL, Key::K);
    // A letter most entries have makes the list longer than its room.
    harness.get_by_role(Role::TextInput).type_text("e");
    harness.run();
    let palette = harness.get_by_role_and_label(Role::Label, "Search").rect();
    // The chosen entry of the list: the toggled button right of the left edge of the palette
    // (the button of the area shown is toggled too, further left in the header).
    let chosen = |harness: &Harness<'_, App>| {
        harness
            .root()
            .query_all_by(|node| {
                node.role() == Role::Button
                    && node.toggled() == Some(egui::accesskit::Toggled::True)
            })
            .map(|node| node.rect())
            .find(|rect| rect.left() >= palette.left() - 1.0)
    };
    let before = chosen(&harness).expect("the first entry is chosen");
    harness.hover_at(before.center());
    for _ in 0..4 {
        harness.event(Event::MouseWheel {
            unit: MouseWheelUnit::Point,
            delta: Vec2::new(0.0, -120.0),
            phase: TouchPhase::Move,
            source: egui::MouseWheelSource::Unknown,
            modifiers: Modifiers::NONE,
        });
        harness.step();
    }
    wait_until_idle(&mut harness);
    let after = chosen(&harness).map_or(f32::NEG_INFINITY, |rect| rect.top());
    assert!(
        after < before.top() - 100.0,
        "the list went back to the chosen entry: {} then {after}",
        before.top()
    );
}

#[test]
fn escape_closes_the_settings_window_that_has_the_focus() {
    let mut harness = window("escape-settings", |_| {});
    press(&mut harness, Modifiers::CTRL, Key::Comma);
    assert!(settings_open(&harness));
    harness.get_by_role_and_label(Role::Button, "Light").focus();
    harness.run();
    press(&mut harness, Modifiers::NONE, Key::Escape);
    assert!(!settings_open(&harness));
}

#[test]
fn escape_closes_the_window_opened_last_when_nothing_has_the_focus() {
    let mut harness = window("escape-last-window", |_| {});
    press(&mut harness, Modifiers::CTRL, Key::K);
    harness
        .get_by_role(Role::TextInput)
        .type_text("open settings");
    harness.run();
    press(&mut harness, Modifiers::NONE, Key::Enter);
    assert!(settings_open(&harness));
    press(&mut harness, Modifiers::NONE, Key::Escape);
    assert!(!settings_open(&harness));
}

#[test]
fn escape_in_the_palette_closes_only_the_palette() {
    let mut harness = window("escape-palette", |_| {});
    press(&mut harness, Modifiers::CTRL, Key::Comma);
    press(&mut harness, Modifiers::CTRL, Key::K);
    press(&mut harness, Modifiers::NONE, Key::Escape);
    assert!(!open(&harness, &Dialog::Palette));
    assert!(settings_open(&harness), "the settings stay open");
}

/// The palette takes the keyboard and gives it back: who closes it goes on where they were.
#[test]
fn after_the_palette_the_control_from_before_has_the_keyboard() {
    let mut harness = window("palette-gives-back", |_| {});
    press(&mut harness, Modifiers::CTRL, Key::Comma);
    let light = |harness: &Harness<'_, App>| {
        harness
            .get_by_role_and_label(Role::Button, "Light")
            .is_focused()
    };
    harness.get_by_role_and_label(Role::Button, "Light").focus();
    harness.run();
    press(&mut harness, Modifiers::CTRL, Key::K);
    assert!(open(&harness, &Dialog::Palette));
    assert!(!light(&harness), "the palette has the keyboard");
    press(&mut harness, Modifiers::NONE, Key::Escape);
    assert!(!open(&harness, &Dialog::Palette));
    assert!(light(&harness), "the button has it again");
}

#[test]
fn the_keys_that_edit_text_stay_with_the_text_field() {
    let mut harness = window("typing-keys", |settings| {
        for (action, key) in [
            ("open_settings", "Ctrl+A"),
            ("open_components", "Ctrl+X"),
            ("go_to_library", "Ctrl+ArrowRight"),
        ] {
            settings
                .shortcuts
                .bindings
                .insert(action.to_owned(), vec![KeyChord::parse(key).unwrap()]);
        }
    });
    press(&mut harness, Modifiers::CTRL, Key::K);
    harness.get_by_role(Role::TextInput).type_text("abc");
    harness.run();
    for key in [Key::A, Key::X, Key::ArrowRight] {
        press(&mut harness, Modifiers::CTRL, key);
    }
    assert!(!settings_open(&harness), "Ctrl+A selected the text");
    assert_eq!(harness.state().state().area, Area::Start);
    assert!(open(&harness, &Dialog::Palette));
}

/// A menu takes the keyboard along when it closes; whoever leaves the one of the project goes on
/// where they opened it.
#[test]
fn escape_in_the_menu_of_the_project_gives_its_button_the_keyboard() {
    const BUTTON: &str = "Choose a project";
    const ENTRY: &str = "New project from a template…";
    let mut harness = window("escape-project-menu", |_| {});
    let focused = |harness: &Harness<'_, App>, label: &str| {
        harness
            .query_by_role_and_label(Role::Button, label)
            .is_some_and(|button| button.is_focused())
    };
    harness.get_by_role_and_label(Role::Button, BUTTON).focus();
    harness.run();
    press(&mut harness, Modifiers::NONE, Key::Enter);
    press(&mut harness, Modifiers::NONE, Key::ArrowDown);
    assert!(focused(&harness, ENTRY), "the first entry");
    press(&mut harness, Modifiers::NONE, Key::Escape);
    let entry = harness.query_by_role_and_label(Role::Button, ENTRY);
    assert!(entry.is_none(), "the menu is closed");
    assert!(focused(&harness, BUTTON));
}

/// The name of the node that has the keyboard focus.
fn focused_name(harness: &Harness<'_, App>) -> Option<String> {
    harness
        .root()
        .children_recursive()
        .find(|node| node.accesskit_node().is_focused())
        .and_then(|node| node.accesskit_node().label())
}

/// Tab goes through the header as a person reads it: from the project over the areas, where
/// they are chosen there, to the buttons at its right end.
#[test]
fn tab_goes_through_the_header_in_reading_order() {
    let areas = ["Start", "Design", "Data", "Train", "Compare", "Library"];
    for (navigation, between) in [
        (Navigation::Rail, &[][..]),
        (Navigation::TopBar, &areas[..]),
    ] {
        let scratch = scratch_folder("header-order");
        save_settings(&scratch, |settings| {
            settings.workspace.navigation = navigation;
        });
        let core = fake_core(Duration::ZERO);
        create_project(&core, &scratch);
        let mut harness = harness(services(core, &scratch), WIDE);
        open_project(&mut harness);
        harness
            .get_by_role_and_label(Role::Button, "Project Demo")
            .focus();
        harness.run();
        let wanted: Vec<&str> = between
            .iter()
            .copied()
            .chain(["Try it", "Search", "View", "Settings"])
            .collect();
        let reached: Vec<String> = wanted
            .iter()
            .map(|_| {
                press(&mut harness, Modifiers::NONE, Key::Tab);
                focused_name(&harness).unwrap_or_default()
            })
            .collect();
        assert_eq!(reached, wanted, "{navigation:?}");
    }
}

/// Gives the button `label` the keyboard.
#[track_caller]
fn focus(harness: &mut Harness<'_, App>, label: &str) {
    harness.get_by_role_and_label(Role::Button, label).focus();
    harness.run();
}

/// "Cancel" in the status bar goes as soon as it is pressed. Whoever pressed it with the keyboard
/// goes on at the control after it, and not at the top of the window.
#[test]
fn after_a_cancel_in_the_status_bar_the_next_control_has_the_keyboard() {
    let scratch = scratch_folder("cancel-hands-on");
    save_settings(&scratch, |_| {});
    let core = fake_core(Duration::ZERO);
    create_project(&core, &scratch);
    let (core, gate) = GatedCore::new(core);
    let mut harness = harness(services_of(core, &scratch), WIDE);
    harness.key_press_modifiers(Modifiers::CTRL, Key::O);
    harness.run();
    gate.wait_for_arrival();
    harness.run_steps(3);
    focus(&mut harness, "Cancel");
    harness.key_press(Key::Enter);
    harness.run();
    let cancel = harness.query_by_role_and_label(Role::Button, "Cancel");
    assert!(cancel.is_none(), "it is gone");
    assert_eq!(focused_name(&harness).as_deref(), Some("Start"));

    gate.open();
    wait_until_idle(&mut harness);
    assert_eq!(focused_name(&harness).as_deref(), Some("Start"));
}

/// A window takes the keyboard while it is open; whoever closes it goes on at the control
/// they opened it from.
#[test]
fn after_the_settings_the_control_from_before_has_the_keyboard() {
    let mut harness = window("settings-give-back", |_| {});
    focus(&mut harness, "Search");
    press(&mut harness, Modifiers::CTRL, Key::Comma);
    focus(&mut harness, "Light");
    press(&mut harness, Modifiers::NONE, Key::Escape);
    assert!(!settings_open(&harness));
    assert_eq!(focused_name(&harness).as_deref(), Some("Search"));
}

#[test]
fn after_the_settings_their_button_has_the_keyboard() {
    let mut harness = window("settings-button-gives-back", |_| {});
    focus(&mut harness, "Settings");
    press(&mut harness, Modifiers::NONE, Key::Enter);
    assert!(settings_open(&harness));
    press(&mut harness, Modifiers::NONE, Key::Escape);
    assert!(!settings_open(&harness));
    assert_eq!(focused_name(&harness).as_deref(), Some("Settings"));
}

#[test]
fn after_try_it_its_button_has_the_keyboard() {
    let scratch = scratch_folder("try-it-gives-back");
    save_settings(&scratch, |_| {});
    let core = fake_core(Duration::ZERO);
    create_project(&core, &scratch);
    let mut harness = harness(services(core, &scratch), WIDE);
    open_project(&mut harness);
    focus(&mut harness, "Try it");
    press(&mut harness, Modifiers::NONE, Key::Enter);
    assert!(harness.state().state().try_out_open);
    press(&mut harness, Modifiers::NONE, Key::Escape);
    assert!(!harness.state().state().try_out_open);
    assert_eq!(focused_name(&harness).as_deref(), Some("Try it"));
}

/// The entry of the menu is gone once it was chosen, so the button of the menu gets the
/// keyboard.
#[test]
fn after_a_window_from_the_menu_view_its_button_has_the_keyboard() {
    for (entry, title) in [
        ("About EasyLabs", "About EasyLabs"),
        ("Check for updates", "Updates"),
    ] {
        let mut harness = window("view-window-gives-back", |_| {});
        focus(&mut harness, "View");
        press(&mut harness, Modifiers::NONE, Key::Enter);
        focus(&mut harness, entry);
        press(&mut harness, Modifiers::NONE, Key::Enter);
        let shown = harness.query_by_role_and_label(Role::Group, title);
        assert!(shown.is_some(), "{title} is open");
        press(&mut harness, Modifiers::NONE, Key::Escape);
        let shown = harness.query_by_role_and_label(Role::Group, title);
        assert!(shown.is_none(), "{title} is closed");
        assert_eq!(focused_name(&harness).as_deref(), Some("View"), "{title}");
    }
}

/// Whoever chose a window in the palette goes on at the control they were on before.
#[test]
fn after_a_window_from_the_palette_the_control_from_before_has_the_keyboard() {
    let mut harness = window("palette-window-gives-back", |_| {});
    focus(&mut harness, "Search");
    press(&mut harness, Modifiers::CTRL, Key::K);
    harness
        .get_by_role(Role::TextInput)
        .type_text("about easylabs");
    harness.run();
    press(&mut harness, Modifiers::NONE, Key::Enter);
    let about = |harness: &Harness<'_, App>| {
        harness
            .query_by_role_and_label(Role::Group, "About EasyLabs")
            .is_some()
    };
    assert!(about(&harness));
    press(&mut harness, Modifiers::NONE, Key::Escape);
    assert!(!about(&harness));
    assert_eq!(focused_name(&harness).as_deref(), Some("Search"));
}

/// The button of the settings that opens "Agents".
const WAY_TO_AGENTS: &str = "Agents of this project…";

/// The window with a project and all its settings, opened from "Search".
fn all_settings(test: &str) -> Harness<'static, App> {
    let scratch = scratch_folder(test);
    save_settings(&scratch, |settings| {
        settings.workspace.arrangement = Arrangement::Expert;
    });
    let core = fake_core(Duration::ZERO);
    create_project(&core, &scratch);
    let mut harness = harness(services(core, &scratch), WIDE);
    open_project(&mut harness);
    focus(&mut harness, "Search");
    press(&mut harness, Modifiers::CTRL, Key::Comma);
    harness
}

/// Whether the window "Agents" is open.
fn agents_open(harness: &Harness<'_, App>) -> bool {
    harness
        .query_by_role_and_label(Role::Button, "Look again")
        .is_some()
}

/// "Agents" is opened from the settings and takes their place: it gives the keyboard back to what
/// the settings were opened from.
#[test]
fn after_agents_what_opened_the_settings_has_the_keyboard() {
    let mut harness = all_settings("agents-give-back");
    focus(&mut harness, WAY_TO_AGENTS);
    press(&mut harness, Modifiers::NONE, Key::Enter);
    assert!(agents_open(&harness) && !settings_open(&harness));
    press(&mut harness, Modifiers::NONE, Key::Escape);
    assert!(!agents_open(&harness) && !settings_open(&harness));
    assert_eq!(focused_name(&harness).as_deref(), Some("Search"));
}

/// The same for whoever opened "Agents" with the mouse, which leaves the keyboard nowhere.
#[test]
fn after_agents_opened_with_the_mouse_the_keyboard_goes_back_as_well() {
    let mut harness = all_settings("agents-by-mouse");
    harness
        .get_by_role_and_label(Role::Button, WAY_TO_AGENTS)
        .scroll_to_me();
    harness.run();
    harness
        .get_by_role_and_label(Role::Button, WAY_TO_AGENTS)
        .click();
    harness.run();
    assert!(agents_open(&harness) && !settings_open(&harness));
    press(&mut harness, Modifiers::NONE, Key::Escape);
    assert!(!agents_open(&harness) && !settings_open(&harness));
    assert_eq!(focused_name(&harness).as_deref(), Some("Search"));
}

/// Escape in the popup "View" closes it, and its button keeps the keyboard.
#[test]
fn escape_in_the_menu_view_gives_its_button_the_keyboard() {
    const ENTRY: &str = "About EasyLabs";
    let mut harness = window("escape-view-menu", |_| {});
    focus(&mut harness, "View");
    press(&mut harness, Modifiers::NONE, Key::Enter);
    focus(&mut harness, ENTRY);
    assert_eq!(
        focused_name(&harness).as_deref(),
        Some(ENTRY),
        "in the menu"
    );
    press(&mut harness, Modifiers::NONE, Key::Escape);
    let entry = harness.query_by_role_and_label(Role::Button, ENTRY);
    assert!(entry.is_none(), "the menu is closed");
    assert_eq!(focused_name(&harness).as_deref(), Some("View"));
}
