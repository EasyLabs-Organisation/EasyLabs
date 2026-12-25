//! At 100, 150 and 200 % text, and in a small window, everything of the header, the status
//! bar and the dialogs of the window stays inside the window: measured at the edge of the
//! window, not at a surface that grows with its content.

mod common;

use common::{
    WIDE, create_project, fake_core, harness, open_project, press, project_folder, reach_the_menu,
    save_settings, scratch_folder, services, told_with_the_status_bar, wait_until_idle,
};
use easylabs_egui_kit::theme_of;
use easylabs_gui::theme_settings;
use easylabs_i18n::Language;
use easylabs_workbench::{AppSettings, Appearance, Navigation};
use egui::accesskit::Role;
use egui::{Key, Modifiers, Rect, Vec2, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT as _, Queryable as _};
use std::time::Duration;

/// A small window: the least size the program allows.
const SMALL: Vec2 = vec2(480.0, 360.0);

fn window(size: Vec2) -> Rect {
    Rect::from_min_size(egui::Pos2::ZERO, size).expand(0.5)
}

/// Every element inside the region `name` with a place on the screen.
fn parts_of(harness: &Harness<'_, easylabs_gui::App>, name: &str) -> Vec<(String, Rect)> {
    let region = harness.get_by_role_and_label(Role::Region, name);
    let mut found = Vec::new();
    let mut stack = vec![region];
    while let Some(node) = stack.pop() {
        let label = node.accesskit_node().label().unwrap_or_default().to_owned();
        if node.accesskit_node().bounding_box().is_some() {
            found.push((
                format!("{:?} {label}", node.accesskit_node().role()),
                node.rect(),
            ));
        }
        stack.extend(node.children());
    }
    found
}

#[track_caller]
fn assert_inside(harness: &Harness<'_, easylabs_gui::App>, name: &str, size: Vec2, case: &str) {
    let window = window(size);
    for (what, rect) in parts_of(harness, name) {
        assert!(
            window.contains_rect(rect),
            "{case}: {what} at {rect:?} leaves the window {window:?}; all: {:#?}",
            parts_of(harness, name)
        );
    }
}

fn cases() -> Vec<(Vec2, u16)> {
    vec![
        (WIDE, 100),
        (WIDE, 150),
        (WIDE, 200),
        (SMALL, 100),
        (SMALL, 150),
        (SMALL, 200),
    ]
}

#[test]
fn header_and_status_bar_stay_in_the_window() {
    for (size, percent) in cases() {
        let scratch = scratch_folder("fit-shell");
        save_settings(&scratch, |settings: &mut AppSettings| {
            settings.appearance.text_size_percent = percent;
            settings.workspace.navigation = Navigation::TopBar;
        });
        let harness = harness(services(fake_core(Duration::ZERO), &scratch), size);
        let case = format!("{size:?} at {percent} %");
        assert_inside(&harness, "Header", size, &case);
        assert_inside(&harness, "Status bar", size, &case);
        // What is left between the two is for the area.
        let region = |name: &str| harness.get_by_role_and_label(Role::Region, name).rect();
        let room = region("Status bar").top() - region("Header").bottom();
        assert!(room >= size.y / 4.0, "{case}: {room} points for the area");
        for button in ["Search", "View", "Settings", "Start", "Library"] {
            let rect = harness.get_by_role_and_label(Role::Button, button).rect();
            assert!(
                window(size).contains_rect(rect),
                "{case}: {button} {rect:?}"
            );
        }
    }
}

/// The status bar says what goes on and nothing that stays the same, whatever the size of the
/// text: when EasyLabs uses the network it tells on demand, and the settings hold the rest.
#[test]
fn the_status_bar_shows_only_what_changes() {
    const OFFLINE: &str = "Offline: nothing is downloaded without your click.";
    for percent in [100, 200] {
        let scratch = scratch_folder("fit-low");
        save_settings(&scratch, |settings: &mut AppSettings| {
            settings.appearance.text_size_percent = percent;
        });
        let mut harness = harness(services(fake_core(Duration::ZERO), &scratch), SMALL);
        harness.get_by_label("Ready");
        assert_eq!(told_with_the_status_bar(&harness), OFFLINE);
        let check = harness.query_by_role_and_label(Role::Button, "Check for updates");
        assert!(check.is_none(), "at {percent} %");
        press(&mut harness, Modifiers::CTRL, Key::Comma);
        harness.get_by_role_and_label(Role::Button, "Check for updates now");
        harness.get_by_label_contains("When this is off, EasyLabs asks only after a click.");
    }
}

/// With a project open the header has one button more, and in German its names are longer.
#[test]
fn the_header_of_an_open_project_stays_in_the_window() {
    for (size, percent) in cases() {
        for (language, header, buttons) in [
            (
                Language::En,
                "Header",
                ["Try it", "Search", "View", "Settings"],
            ),
            (
                Language::De,
                "Kopfzeile",
                ["Ausprobieren", "Suchen", "Ansicht", "Einstellungen"],
            ),
        ] {
            for navigation in [Navigation::TopBar, Navigation::Rail] {
                let scratch = scratch_folder("fit-project");
                save_settings(&scratch, |settings: &mut AppSettings| {
                    settings.language = Some(language);
                    settings.appearance.text_size_percent = percent;
                    settings.workspace.navigation = navigation;
                });
                let core = fake_core(Duration::ZERO);
                create_project(&core, &scratch);
                let mut harness = harness(services(core, &scratch), size);
                let case = format!("{size:?} at {percent} %, {language:?}, {navigation:?}");
                // Without a project there is nothing to try out.
                let button = harness.query_by_role_and_label(Role::Button, buttons[0]);
                assert!(button.is_none(), "{case}");
                open_project(&mut harness);
                assert_inside(&harness, header, size, &case);
                for button in buttons {
                    let rect = harness.get_by_role_and_label(Role::Button, button).rect();
                    assert!(
                        window(size).contains_rect(rect),
                        "{case}: {button} {rect:?}"
                    );
                }
            }
        }
    }
}

/// However small the window and however large its text, the header is one row: its buttons show
/// their pictures alone before one of them would need a second one. The folder of the project
/// takes no room in it; it is told with the name of the project.
#[test]
fn the_header_of_an_open_project_is_one_row_in_every_window() {
    for (size, percent) in cases() {
        let scratch = scratch_folder("fit-one-row");
        save_settings(&scratch, |settings: &mut AppSettings| {
            settings.appearance.text_size_percent = percent;
            settings.workspace.navigation = Navigation::Rail;
        });
        let core = fake_core(Duration::ZERO);
        create_project(&core, &scratch);
        let mut harness = harness(services(core, &scratch), size);
        open_project(&mut harness);
        let case = format!("{size:?} at {percent} %");
        let header = harness.get_by_role_and_label(Role::Region, "Header").rect();
        let control = theme_of(&harness.ctx).metrics().min_interactive;
        assert!(header.height() < 1.5 * control, "{case}: {header:?}");
        for name in ["Try it", "Search", "View", "Settings"] {
            let button = harness.get_by_role_and_label(Role::Button, name).rect();
            assert!(
                (button.center().y - header.center().y).abs() < 2.0,
                "{case}: {name} at {button:?} in {header:?}"
            );
        }
        let project = harness.get_by_role_and_label(Role::Button, "Project Demo");
        assert!(project.rect().width() > control, "{case}: the name is seen");
        assert_eq!(
            project.accesskit_node().description(),
            Some(project_folder(&scratch).display().to_string()),
            "{case}"
        );
    }
}

/// What every label in the window says, also one in a tip.
fn labels(harness: &Harness<'_, easylabs_gui::App>) -> Vec<String> {
    harness
        .query_all_by_role(Role::Label)
        .filter_map(|label| label.value())
        .collect()
}

/// Where the buttons of the header show their pictures alone, the pointer finds what they do
/// and their keys, as it does on their names in a wide window: in one tip, not in two. A screen
/// reader hears the same.
#[test]
fn a_button_of_the_header_tells_its_key_with_its_name_and_as_a_picture() {
    let scratch = scratch_folder("fit-keys");
    save_settings(&scratch, |settings: &mut AppSettings| {
        settings.language = Some(Language::De);
        settings.appearance.text_size_percent = 150;
    });
    let core = fake_core(Duration::ZERO);
    create_project(&core, &scratch);
    let mut harness = harness(services(core, &scratch), WIDE);
    open_project(&mut harness);
    for size in [WIDE, SMALL] {
        harness.set_size(size);
        wait_until_idle(&mut harness);
        for (name, tip) in [
            (
                "Suchen",
                "Aktionen, Einstellungen und Bausteine suchen (Strg+K)",
            ),
            ("Ausprobieren", "„Ausprobieren“ öffnen (Strg+T)"),
            ("Einstellungen", "Einstellungen öffnen (Strg+,)"),
        ] {
            let case = format!("{name}, {size:?}");
            harness.remove_cursor();
            harness.run_steps(4);
            let button = harness.get_by_role_and_label(Role::Button, name);
            let place = button.rect();
            let picture = place.width() < 1.5 * place.height();
            assert_eq!(picture, size == SMALL, "{case}: {place:?}");
            let told = button.accesskit_node().description();
            assert_eq!(told.as_deref(), Some(tip), "{case}");

            let before = labels(&harness);
            harness.hover_at(place.center());
            // A hint shows after the pointer has rested for a moment.
            harness.run_steps(60);
            let mut shown = labels(&harness);
            for known in &before {
                if let Some(at) = shown.iter().position(|label| label == known) {
                    shown.remove(at);
                }
            }
            assert_eq!(shown, [tip], "{case}");
        }
    }
}

/// Who has the areas in the header of a laptop window finds them beside the name of the
/// project, not in a row of their own.
#[test]
fn the_areas_in_the_header_of_a_laptop_window_stand_beside_the_project() {
    let scratch = scratch_folder("fit-areas-beside");
    save_settings(&scratch, |settings: &mut AppSettings| {
        settings.language = Some(Language::De);
        settings.workspace.navigation = Navigation::TopBar;
    });
    let core = fake_core(Duration::ZERO);
    create_project(&core, &scratch);
    let mut harness = harness(services(core, &scratch), vec2(1180.0, 760.0));
    open_project(&mut harness);
    let project = harness
        .get_by_role_and_label(Role::Button, "Projekt Demo")
        .rect();
    let mut end = project.right();
    for name in [
        "Start",
        "Entwerfen",
        "Daten",
        "Trainieren",
        "Vergleichen",
        "Bibliothek",
    ] {
        let area = harness.get_by_role_and_label(Role::Button, name).rect();
        assert!(
            (area.center().y - project.center().y).abs() < 2.0 && area.left() >= end,
            "{name} at {area:?} beside {project:?}"
        );
        end = area.right();
    }
}

#[test]
fn the_first_start_can_be_finished_in_any_window() {
    for (size, percent) in cases() {
        let scratch = scratch_folder("fit-first-start");
        // No language chosen yet: the first start is asked, with the text size given.
        save_settings(&scratch, |settings: &mut AppSettings| {
            settings.language = None;
            settings.appearance.text_size_percent = percent;
        });
        let harness = harness(services(fake_core(Duration::ZERO), &scratch), size);
        let case = format!("{size:?} at {percent} %");
        let start = harness
            .get_by_role_and_label(Role::Button, "Start EasyLabs")
            .rect();
        assert!(window(size).contains_rect(start), "{case}: {start:?}");
        let title = harness
            .get_by_role_and_label(Role::Label, "Before you start")
            .rect();
        assert!(window(size).contains_rect(title), "{case}: {title:?}");
    }
}

#[test]
fn the_text_size_reaches_the_kit_within_one_range() {
    for percent in [85, 90, 100, 200] {
        let appearance = Appearance {
            text_size_percent: percent,
            ..Appearance::default()
        };
        assert_eq!(
            theme_settings(&appearance, true).text_size.percent(),
            percent
        );
    }
    let mut settings = AppSettings::default();
    settings.appearance.text_size_percent = 80;
    assert!(settings.check().is_err(), "80 % is below the range");
    settings.appearance.text_size_percent = 85;
    assert!(settings.check().is_ok());
}

/// Like a question, the settings stand in the middle over everything else, which is dimmed. All
/// of the window is in view, whatever the size of the text, and it is as wide as that needs.
#[test]
fn the_settings_window_stands_in_the_middle() {
    let mut widths = Vec::new();
    for percent in [100, 150, 200] {
        let scratch = scratch_folder("fit-settings");
        save_settings(&scratch, |settings: &mut AppSettings| {
            settings.appearance.text_size_percent = percent;
        });
        let mut harness = harness(services(fake_core(Duration::ZERO), &scratch), WIDE);
        press(&mut harness, Modifiers::CTRL, Key::Comma);
        let case = format!("{WIDE:?} at {percent} %");
        let settings = harness
            .get_by_role_and_label(Role::Window, "Settings")
            .rect();
        let whole = window(WIDE);
        assert!(whole.contains_rect(settings), "{case}: {settings:?}");
        let beside = (settings.center() - whole.center()).abs();
        assert!(beside.max_elem() <= 1.0, "{case}: {settings:?}");
        widths.push(settings.width());
    }
    assert!(widths.is_sorted_by(|a, b| a < b), "{widths:?}");
}

/// The edge of a window beside which the person goes on working does not cut through the names in
/// the header and the rail, nor through the titles of the panes or what the status bar says.
#[test]
fn a_window_over_the_areas_opens_between_the_two_bars() {
    for (size, percent) in [(WIDE, 100), (WIDE, 150), (vec2(800.0, 600.0), 100)] {
        let scratch = scratch_folder("fit-between");
        save_settings(&scratch, |settings: &mut AppSettings| {
            settings.appearance.text_size_percent = percent;
            settings.workspace.navigation = Navigation::Rail;
        });
        let core = fake_core(Duration::ZERO);
        create_project(&core, &scratch);
        let mut harness = harness(services(core, &scratch), size);
        open_project(&mut harness);
        press(&mut harness, Modifiers::CTRL, Key::Num1);
        press(&mut harness, Modifiers::CTRL, Key::T);
        let case = format!("{size:?} at {percent} %");
        let opened = harness.get_by_role_and_label(Role::Window, "Try it").rect();
        let region = |name: &str| harness.get_by_role_and_label(Role::Region, name).rect();
        let (header, status_bar) = (region("Header"), region("Status bar"));
        assert!(
            opened.top() >= header.bottom(),
            "{case}: {opened:?} lies over the header {header:?}"
        );
        assert!(
            opened.bottom() <= status_bar.top(),
            "{case}: {opened:?} lies over the status bar {status_bar:?}"
        );
        let title = harness
            .get_by_role_and_label(Role::Label, "Recent projects")
            .rect();
        assert!(
            opened.top() >= title.bottom(),
            "{case}: {opened:?} lies over the title {title:?}"
        );
        // A narrow window has no room for the widest of them beside the rail.
        if size == WIDE {
            let rail = region("Areas");
            assert!(
                opened.left() >= rail.right(),
                "{case}: {opened:?} lies over the rail {rail:?}"
            );
        }
    }
}

/// The popup "View" holds the settings of the view and the ways on from there; with large text
/// in a small window, none of it reaches past a side of the window. Downwards it scrolls.
#[test]
fn the_view_popup_stays_within_the_sides_of_the_window() {
    for percent in [100, 150, 200] {
        let scratch = scratch_folder("fit-view-popup");
        save_settings(&scratch, |settings: &mut AppSettings| {
            settings.language = Some(Language::De);
            settings.appearance.text_size_percent = percent;
        });
        let mut harness = harness(services(fake_core(Duration::ZERO), &scratch), SMALL);
        harness
            .get_by_role_and_label(Role::Button, "Ansicht")
            .click_accesskit();
        wait_until_idle(&mut harness);
        let case = format!("{SMALL:?} at {percent} %");
        let check = harness.get_by_role_and_label(Role::Button, "Nach Updates suchen");
        let version = harness.get_by_label("Version 0.1.0-dev.0");
        let about = harness.get_by_role_and_label(Role::Button, "Über EasyLabs");
        for node in [check, version, about] {
            let rect = node.rect();
            assert!(
                rect.left() >= 0.0 && rect.right() <= SMALL.x,
                "{case}: {:?} at {rect:?}",
                node.accesskit_node().label()
            );
        }
    }
}

/// The sizes of window and text the menu of the project is looked at in.
const MENU_SIZES: [(Vec2, u16); 4] = [
    (vec2(800.0, 600.0), 100),
    (vec2(800.0, 600.0), 200),
    (vec2(640.0, 480.0), 100),
    (vec2(640.0, 480.0), 200),
];

/// The projects opened before, one with a long name; the menu offers them all.
const OPENED_BEFORE: [&str; 4] = [
    "a-very-long-name-of-an-experiment-with-many-words-in-it",
    "flowers",
    "digits-and-letters",
    "poems",
];

#[test]
fn every_entry_of_the_menu_of_the_project_can_be_reached() {
    let mut found = Vec::new();
    for (language, button) in [
        (Language::En, "Project Demo"),
        (Language::De, "Projekt Demo"),
    ] {
        for (size, percent) in MENU_SIZES {
            let scratch = scratch_folder("fit-project-menu");
            save_settings(&scratch, |settings: &mut AppSettings| {
                settings.language = Some(language);
                settings.appearance.text_size_percent = percent;
                settings.recent_projects = OPENED_BEFORE
                    .iter()
                    .map(|name| format!("Q:/nowhere/{name}"))
                    .collect();
            });
            let core = fake_core(Duration::ZERO);
            create_project(&core, &scratch);
            let mut harness = harness(services(core, &scratch), size);
            open_project(&mut harness);
            harness.get_by_role_and_label(Role::Button, button).focus();
            harness.run();
            press(&mut harness, Modifiers::NONE, Key::Enter);
            let (names, outside) = reach_the_menu(&mut harness, button);
            let case = format!("{language:?} {size:?} at {percent} %");
            // The projects opened before, a new one, another one, the limits of this one and
            // closing it.
            assert_eq!(names.len(), OPENED_BEFORE.len() + 4, "{case}: {names:?}");
            found.extend(outside.into_iter().map(|entry| format!("{case}: {entry}")));
        }
    }
    assert!(found.is_empty(), "{}", found.join("\n"));
}
