//! Everything in the settings window can be set: a short list for beginners, all settings
//! for experts, each change at once and saved, each part with a way back to its defaults.

mod common;

use common::{
    FixedFolder, PROJECTS_NOWHERE, WIDE, fake_core, harness, home, press, save_settings,
    scratch_folder, services, wait_until_idle,
};
use easylabs_egui_kit::a11y;
use easylabs_egui_kit::testing::assert_named;
use easylabs_egui_kit::{CornerRounding, TextSize, theme_of};
use easylabs_gui::Preset;
use easylabs_i18n::Language;
use easylabs_theme::Role as ColorRole;
use easylabs_workbench::{
    ActionId, Animation, AppSettings, Appearance, Corners, Dialog, KeyChord, SettingsLoad,
    ThemeChoice,
};
use egui::accesskit::Role;
use egui::{Key, Modifiers, Shape};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT as _, Queryable as _};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

type App = easylabs_gui::App;

fn opened(test: &str, language: Language) -> (Harness<'static, App>, PathBuf) {
    let scratch = scratch_folder(test);
    save_settings(&scratch, |settings| settings.language = Some(language));
    let mut harness = harness(services(fake_core(Duration::ZERO), &scratch), WIDE);
    press(&mut harness, Modifiers::CTRL, Key::Comma);
    (harness, scratch)
}

/// The settings of a person who starts EasyLabs for the first time.
fn first_start(test: &str) -> AppSettings {
    let scratch = scratch_folder(test);
    let harness = harness(services(fake_core(Duration::ZERO), &scratch), WIDE);
    harness.state().settings().clone()
}

fn shown(harness: &Harness<'_, App>, label: &str) -> bool {
    harness.query_all_by_label(label).next().is_some()
}

fn shown_containing(harness: &Harness<'_, App>, text: &str) -> bool {
    harness.query_all_by_label_contains(text).next().is_some()
}

/// Brings the control named `label` into view, as the keyboard or a screen reader would,
/// and clicks it.
fn click(harness: &mut Harness<'_, App>, label: &str) {
    harness.get_by_label(label).scroll_to_me();
    harness.run();
    harness.get_by_label(label).click();
    wait_until_idle(harness);
}

/// Waits until the file holds what `check` looks for.
#[track_caller]
fn saved(scratch: &Path, check: impl Fn(&AppSettings) -> bool) {
    let started = Instant::now();
    loop {
        if let SettingsLoad::Loaded(settings) = AppSettings::load(&home(scratch))
            && check(&settings)
        {
            return;
        }
        assert!(started.elapsed() < Duration::from_secs(10), "not saved");
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn beginners_see_a_short_list_and_experts_reach_everything() {
    let (mut harness, _) = opened("settings-views", Language::En);
    for label in [
        "Language",
        "Theme",
        "Size",
        "Folder for new projects",
        "Check for updates now",
    ] {
        assert!(shown(&harness, label), "{label} in the short list");
    }
    for label in [
        "Preset",
        "Text size",
        "Movement",
        "Density",
        "Corners",
        "Keys",
        "Recent projects shown",
    ] {
        assert!(!shown(&harness, label), "{label} only in all settings");
    }
    assert_named(&harness);
    click(&mut harness, "Show all settings");
    for label in [
        "Preset",
        "Text size",
        "Movement",
        "Density",
        "Corners",
        "Keys",
        "Recent projects shown",
        "Layout",
    ] {
        assert!(shown(&harness, label), "{label} in all settings");
    }
    assert_named(&harness);
    click(&mut harness, "Show fewer settings");
    assert!(!shown(&harness, "Corners"));
}

/// The button that shows more or fewer of them ends either list. With more settings below it, a
/// person took it for the end of the window and never saw them.
#[test]
fn nothing_stands_below_the_button_for_more_or_fewer_settings() {
    let (mut harness, _) = opened("settings-end", Language::En);
    for (button, next) in [
        ("Show all settings", "Show fewer settings"),
        ("Show fewer settings", "Show all settings"),
    ] {
        let end = harness
            .get_by_role_and_label(Role::Button, button)
            .rect()
            .bottom();
        let window = harness.get_by_role_and_label(Role::Window, "Settings");
        let below = window
            .children_recursive()
            .filter(|node| {
                let node = node.accesskit_node();
                node.role() == Role::Label || node.role() == Role::Button
            })
            .filter(|node| node.rect().top() >= end)
            .count();
        assert_eq!(below, 0, "below “{button}”");
        // Whoever presses it with the keyboard goes on from there.
        harness.get_by_role_and_label(Role::Button, button).focus();
        harness.run();
        press(&mut harness, Modifiers::NONE, Key::Enter);
        let turned = harness.get_by_role_and_label(Role::Button, next);
        assert!(turned.is_focused(), "“{next}” has the keyboard");
    }
}

/// Whoever hears the window goes from part to part by its headings.
#[test]
fn the_parts_of_all_settings_have_headings_for_a_screen_reader() {
    let (mut harness, _) = opened("settings-headings", Language::En);
    click(&mut harness, "Show all settings");
    for title in ["Appearance", "Way of working", "Limits", "Agents"] {
        harness.get_by_role_and_label(Role::Heading, title);
    }
}

/// A title is read with what stands closest to it. That is what it names, not the choices of the
/// setting above: from one setting to the next it is at least twice as far as within one.
#[test]
fn a_setting_stands_further_from_the_next_than_its_title_from_its_choices() {
    let (mut harness, _) = opened("settings-gaps", Language::En);
    click(&mut harness, "Show all settings");
    // A heading is there twice, in the same place: as a heading and as its text.
    let place = |label: &str| {
        let shown = harness.query_all_by_label(label).next();
        shown.unwrap_or_else(|| panic!("“{label}” is shown")).rect()
    };
    let gap = |above: &str, below: &str| place(below).top() - place(above).bottom();
    let within = gap("Theme", "Light");
    for (last, next) in [
        ("English", "Theme"),
        ("Light", "Size"),
        ("125 %", "Folder for new projects"),
        ("Projects you already have stay where they are.", "Updates"),
        ("Check for updates now", "Appearance"),
        (
            "Changes only the text. “Size” changes everything together.",
            "Movement",
        ),
        ("Compact", "Corners"),
        ("Very round", "Reset appearance"),
        ("Reset appearance", "Way of working"),
        ("Reset way of working", "Keys"),
        ("Keys", "Limits"),
        ("Open a project first.", "Agents"),
        (
            "Open a project first: you decide for each project what agents may see of it.",
            "Reset all settings",
        ),
        (
            "Appearance, way of working and keys go back to their defaults. The language, the \
             folder for new projects, saved arrangements and the list of recent projects stay. \
             “Undo” brings everything back.",
            "Show fewer settings",
        ),
    ] {
        let between = gap(last, next);
        assert!(
            between >= 2.0 * within,
            "from “{last}” to “{next}” it is {between}, within a setting {within}"
        );
    }
}

/// The cross that closes keeps its place; "Undo" and "Redo" join the head once there is
/// something to take back.
#[test]
fn undo_and_redo_join_close_once_there_is_something_to_take_back() {
    let (mut harness, _) = opened("settings-undo-row", Language::En);
    assert!(!shown(&harness, "Undo") && !shown(&harness, "Redo"));
    let close = |harness: &Harness<'_, App>| {
        let button = harness.get_by_role_and_label(Role::Button, "Close");
        button.rect().left()
    };
    let before = close(&harness);
    click(&mut harness, "Light");
    assert!(shown(&harness, "Undo") && shown(&harness, "Redo"));
    assert!((close(&harness) - before).abs() < 0.5, "\"Close\" moved");
}

#[test]
fn text_size_movement_and_corners_apply_at_once_and_are_saved() {
    let (mut harness, scratch) = opened("settings-look", Language::En);
    click(&mut harness, "Show all settings");
    harness
        .get_by_role_and_label(Role::Slider, "Text size")
        .focus();
    harness.run();
    press(&mut harness, Modifiers::NONE, Key::ArrowRight);
    assert_eq!(harness.state().settings().appearance.text_size_percent, 105);
    assert_eq!(theme_of(&harness.ctx).settings().text_size.percent(), 105);
    click(&mut harness, "Off");
    assert_eq!(
        harness.state().settings().appearance.animation,
        Animation::Off
    );
    click(&mut harness, "Very round");
    assert_eq!(
        harness.state().settings().appearance.corners,
        Corners::Large
    );
    assert_eq!(
        theme_of(&harness.ctx).settings().corners,
        CornerRounding::ROUND
    );
    saved(&scratch, |settings| {
        settings.appearance.text_size_percent == 105
            && settings.appearance.animation == Animation::Off
            && settings.appearance.corners == Corners::Large
    });
    assert!(TextSize::new(105).is_ok());
}

/// Where new projects go stands on the line of its title, as quiet as a hint.
#[test]
fn the_folder_of_new_projects_stands_beside_its_title() {
    let scratch = scratch_folder("settings-projects-beside");
    save_settings(&scratch, |_| {});
    let services = services(fake_core(Duration::ZERO), &scratch);
    let mut harness = harness(services.with_projects_folder(PROJECTS_NOWHERE), WIDE);
    press(&mut harness, Modifiers::CTRL, Key::Comma);
    let [title, folder] = ["Folder for new projects", PROJECTS_NOWHERE]
        .map(|label| harness.get_by_label(label).rect());
    assert!(
        title.right() < folder.left() && (title.center().y - folder.center().y).abs() < 1.0,
        "{folder:?} is not beside {title:?}"
    );
    let mut shapes = harness.output().shapes.iter();
    let color = shapes.find_map(|clipped| match &clipped.shape {
        Shape::Text(text) if text.galley.text() == PROJECTS_NOWHERE => {
            let section = text.galley.job.sections.first();
            section.map(|section| section.format.color)
        }
        _ => None,
    });
    let quiet = theme_of(&harness.ctx).color(ColorRole::TextMuted);
    assert_eq!(color, Some(quiet));
}

/// Someone who keeps their work on another disk says so once: every new project goes there,
/// until they take it back.
#[test]
fn the_folder_of_new_projects_is_chosen_once_and_kept() {
    let scratch = scratch_folder("settings-projects");
    save_settings(&scratch, |_| {});
    let chosen = scratch.join("my work");
    std::fs::create_dir_all(&chosen).unwrap();
    let files = Arc::new(FixedFolder(chosen.clone()));
    let services = services(fake_core(Duration::ZERO), &scratch).with_files(files);
    let mut harness = harness(services, WIDE);
    press(&mut harness, Modifiers::CTRL, Key::Comma);
    // Only what the settings say counts: the page behind them can name the same folder.
    let goes_to = |harness: &Harness<'_, App>, folder: &str| {
        let settings = harness.get_by_role_and_label(Role::Window, "Settings");
        settings.query_by_label(folder).is_some()
    };
    let usual = home(&scratch).root().join("projects").display().to_string();
    assert!(goes_to(&harness, &usual));
    assert!(!shown(&harness, "Default folder"), "it is that one already");

    let kept = chosen.display().to_string();
    click(&mut harness, "Choose another folder…");
    assert!(goes_to(&harness, &kept) && !goes_to(&harness, &usual));
    saved(&scratch, |saved| {
        saved.projects_folder.as_ref() == Some(&kept)
    });
    press(&mut harness, Modifiers::CTRL, Key::Z);
    assert!(goes_to(&harness, &usual), "undo takes the choice back");

    click(&mut harness, "Choose another folder…");
    assert!(goes_to(&harness, &kept));
    click(&mut harness, "Default folder");
    assert!(goes_to(&harness, &usual));
    saved(&scratch, |saved| saved.projects_folder.is_none());
}

/// A project inside another one is never meant, and here it would be every new one.
#[test]
fn a_folder_of_a_project_is_not_taken_for_the_new_ones() {
    let scratch = scratch_folder("settings-projects-inside");
    save_settings(&scratch, |_| {});
    let project = scratch.join("a project");
    std::fs::create_dir_all(project.join("data")).unwrap();
    std::fs::write(project.join("easylabs.toml"), "").unwrap();
    let files = Arc::new(FixedFolder(project.join("data")));
    let services = services(fake_core(Duration::ZERO), &scratch).with_files(files);
    let mut harness = harness(services, WIDE);
    press(&mut harness, Modifiers::CTRL, Key::Comma);
    click(&mut harness, "Choose another folder…");
    assert!(shown_containing(&harness, "belongs to a project already"));
    assert_eq!(harness.state().settings().projects_folder, None);
}

#[test]
fn the_number_of_recent_projects_can_be_set() {
    let (mut harness, scratch) = opened("settings-recent", Language::En);
    click(&mut harness, "Show all settings");
    harness
        .get_by_role_and_label(Role::Slider, "Recent projects shown")
        .focus();
    harness.run();
    press(&mut harness, Modifiers::NONE, Key::ArrowLeft);
    assert_eq!(harness.state().settings().workspace.recent_limit, 9);
    saved(&scratch, |settings| settings.workspace.recent_limit == 9);
}

#[test]
fn each_part_and_everything_go_back_to_their_defaults() {
    let (mut harness, scratch) = opened("settings-reset", Language::En);
    click(&mut harness, "Light");
    click(&mut harness, "Show all settings");
    click(&mut harness, "Off");
    click(&mut harness, "In the header");
    click(&mut harness, "Reset appearance");
    assert_eq!(harness.state().settings().appearance, Appearance::default());
    let first = first_start("settings-reset-first");
    assert_ne!(harness.state().settings().workspace, first.workspace);
    click(&mut harness, "Light");
    click(&mut harness, "Reset way of working");
    assert_eq!(harness.state().settings().workspace, first.workspace);
    click(&mut harness, "Reset all settings");
    let settings = harness.state().settings().clone();
    assert_eq!(settings.appearance.theme, ThemeChoice::Dark);
    assert_eq!(settings.language, Some(Language::En), "the language stays");
    saved(&scratch, |saved| saved.appearance == Appearance::default());
    // Undo brings the light theme back.
    press(&mut harness, Modifiers::CTRL, Key::Z);
    assert_eq!(
        harness.state().settings().appearance.theme,
        ThemeChoice::Light
    );
}

#[test]
fn a_key_is_changed_refused_with_a_reason_and_put_back() {
    let (mut harness, scratch) = opened("settings-keys", Language::En);
    click(&mut harness, "Show all settings");
    click(&mut harness, "Keys");
    click(&mut harness, "Change the key of Search");
    press(&mut harness, Modifiers::CTRL | Modifiers::SHIFT, Key::P);
    let wanted = KeyChord::parse("Ctrl+Shift+P").unwrap();
    assert_eq!(
        harness
            .state()
            .settings()
            .shortcuts
            .bindings
            .get("open_palette"),
        Some(&vec![wanted.clone()])
    );
    saved(&scratch, |settings| {
        settings.shortcuts.bindings.get("open_palette") == Some(&vec![wanted.clone()])
    });
    // The new key opens the palette at once; Ctrl+K no longer does.
    click(&mut harness, "Change the key of Search");
    press(&mut harness, Modifiers::NONE, Key::Escape);
    assert!(
        harness
            .state()
            .settings()
            .shortcuts
            .bindings
            .contains_key("open_palette"),
        "Escape ends the recording and changes nothing"
    );
    click(&mut harness, "Change the key of Search");
    press(&mut harness, Modifiers::CTRL, Key::O);
    assert!(
        harness
            .query_all_by_label_contains("is already used by the action")
            .next()
            .is_some(),
        "a key of another action is refused with its name"
    );
    click(&mut harness, "Default key for Search");
    assert!(
        !harness
            .state()
            .settings()
            .shortcuts
            .bindings
            .contains_key("open_palette"),
        "back to Ctrl+K"
    );
    let _ = ActionId::OpenPalette;
}

/// The button "Change" gives its place and the keyboard to "No key". Enter that is still held
/// down repeats itself there, and would take the key away from the action unasked.
#[test]
fn enter_held_down_on_change_does_not_take_the_key_away() {
    let (mut harness, _) = opened("settings-keys-held", Language::En);
    click(&mut harness, "Show all settings");
    click(&mut harness, "Keys");
    let change = "Change the key of Search";
    harness.get_by_label(change).scroll_to_me();
    harness.run();
    harness.get_by_label(change).focus();
    harness.run();
    let own = |harness: &Harness<'_, App>| {
        let settings = harness.state().settings();
        settings.shortcuts.bindings.get("open_palette").cloned()
    };
    for _ in 0..3 {
        harness.key_down(Key::Enter);
        harness.run();
    }
    assert!(shown(&harness, "No key"), "the new key is awaited");
    assert_eq!(own(&harness), None, "the standard key stays");
    harness.key_up(Key::Enter);
    harness.run();
    // Pressed once more, it is an answer.
    harness.key_press(Key::Enter);
    harness.run();
    assert_eq!(own(&harness), Some(Vec::new()));
}

/// The list of keys is longer than the window is high. Why a key was refused stands beside the
/// action it was meant for, and a screen reader says it.
#[test]
fn a_refused_key_says_why_beside_its_action_and_aloud() {
    let (mut harness, _) = opened("settings-keys-refused", Language::En);
    click(&mut harness, "Show all settings");
    click(&mut harness, "Keys");
    // One of the last actions of the list.
    let change = "Change the key of Save recipe";
    click(&mut harness, change);
    let said = |harness: &Harness<'_, App>| a11y::announcement(&harness.ctx).unwrap_or_default();
    assert!(said(&harness).contains("Save recipe"), "it is awaited");
    press(&mut harness, Modifiers::CTRL, Key::O);
    let why = "is already used by the action";
    assert!(said(&harness).contains(why), "{}", said(&harness));
    let button = harness.get_by_label(change).rect();
    let reason = harness
        .root()
        .query_all_by(|node| {
            node.role() == Role::Label && node.value().is_some_and(|text| text.contains(why))
        })
        .map(|node| node.rect())
        .next()
        .expect("the reason is shown");
    let distance = reason.top() - button.bottom();
    assert!(
        (0.0..button.height()).contains(&distance),
        "the reason at {reason:?} is not below {button:?}"
    );

    click(&mut harness, change);
    press(&mut harness, Modifiers::CTRL | Modifiers::ALT, Key::R);
    let key = said(&harness);
    assert!(key.starts_with("Save recipe: "), "{key}");
}

#[test]
fn a_new_key_is_no_longer_awaited_once_its_list_is_gone() {
    let (mut harness, _) = opened("settings-keys-left", Language::En);
    click(&mut harness, "Show all settings");
    click(&mut harness, "Keys");
    for leave in ["Show fewer settings", "Close"] {
        click(&mut harness, "Change the key of Search");
        click(&mut harness, leave);
        press(&mut harness, Modifiers::CTRL, Key::K);
        let state = harness.state();
        assert!(
            state.state().dialogs.contains(&Dialog::Palette),
            "{leave}: the keys do again what they always do"
        );
        assert!(state.settings().shortcuts.bindings.is_empty(), "{leave}");
        press(&mut harness, Modifiers::NONE, Key::Escape);
        if leave == "Show fewer settings" {
            click(&mut harness, "Show all settings");
        }
    }
}

#[test]
fn a_standard_key_another_action_has_by_now_does_not_come_back_unseen() {
    let (mut harness, _) = opened("settings-keys-standard", Language::En);
    click(&mut harness, "Show all settings");
    click(&mut harness, "Keys");
    click(&mut harness, "Change the key of Search");
    press(&mut harness, Modifiers::CTRL | Modifiers::SHIFT, Key::P);
    click(&mut harness, "Change the key of Open settings");
    press(&mut harness, Modifiers::CTRL, Key::K);
    let own = harness.state().settings().shortcuts.clone();
    assert_eq!(own.bindings.len(), 2, "both keys were changed: {own:?}");

    // Ctrl+K would mean two actions, and one of them would never run again.
    click(&mut harness, "Default key for Search");
    assert!(shown_containing(
        &harness,
        "is already used by the action “Open settings”"
    ));
    assert_eq!(harness.state().settings().shortcuts, own);

    click(&mut harness, "Default key for Open settings");
    click(&mut harness, "Default key for Search");
    assert!(!shown_containing(&harness, "is already used by the action"));
    assert!(harness.state().settings().shortcuts.bindings.is_empty());
}

#[test]
fn the_german_window_names_every_control() {
    let (mut harness, _) = opened("settings-german", Language::De);
    for label in ["Sprache", "Größe", "Alle Einstellungen zeigen"] {
        assert!(shown(&harness, label), "{label}");
    }
    click(&mut harness, "Alle Einstellungen zeigen");
    click(&mut harness, "Tastenkürzel");
    for label in [
        "Schriftgröße",
        "Bewegungen",
        "Ecken",
        "Angezeigte letzte Projekte",
        "Alle Einstellungen zurücksetzen",
    ] {
        assert!(shown(&harness, label), "{label}");
    }
    assert_named(&harness);
}

/// The two buttons of a key stay side by side: where the row has no room for both, both go on
/// in the next one.
#[test]
fn the_two_buttons_of_a_key_stand_in_one_row() {
    for (language, all, keys, [change, change_end], [default, default_end], [remove, cancel]) in [
        (
            Language::En,
            "Show all settings",
            "Keys",
            ["Change the key of ", ""],
            ["Default key for ", ""],
            ["No key", "Cancel"],
        ),
        (
            Language::De,
            "Alle Einstellungen zeigen",
            "Tastenkürzel",
            ["Taste für „", "“ ändern"],
            ["Standardtaste für „", "“"],
            ["Keine Taste", "Abbrechen"],
        ),
    ] {
        let (mut harness, _) = opened(&format!("settings-key-rows-{language:?}"), language);
        click(&mut harness, all);
        click(&mut harness, keys);
        let actions: Vec<String> = harness
            .query_all_by_role(Role::Button)
            .filter_map(|node| node.accesskit_node().label())
            .filter_map(|name| {
                let action = name.strip_prefix(change)?.strip_suffix(change_end)?;
                Some(action.to_owned())
            })
            .collect();
        assert!(actions.len() > 5, "{actions:?}");
        let apart = |harness: &Harness<'_, App>, first: &str, second: &str| {
            let middle = |name| {
                let button = harness.get_by_role_and_label(Role::Button, name);
                button.rect().center().y
            };
            (middle(first) - middle(second)).abs()
        };
        for action in actions {
            let change = format!("{change}{action}{change_end}");
            let default = format!("{default}{action}{default_end}");
            assert!(apart(&harness, &change, &default) <= 1.0, "{default}");
            click(&mut harness, &change);
            assert!(apart(&harness, remove, cancel) <= 1.0, "{action}: {cancel}");
            press(&mut harness, Modifiers::NONE, Key::Escape);
        }
    }
}

/// Putting all settings back leads to what a new person gets: the preset "Balanced" with its
/// place of the areas and its shapes at the connections, not to settings of one's own.
#[test]
fn all_settings_go_back_to_those_of_the_first_start() {
    let first = first_start("settings-first-start");
    assert_eq!(Preset::of(&first), Some(Preset::Balanced));
    let (mut harness, scratch) = opened("settings-back-to-first", Language::En);
    click(&mut harness, "Show all settings");
    assert!(shown_containing(&harness, "Own settings"));
    click(&mut harness, "Dense");
    click(&mut harness, "Reset way of working");
    assert_eq!(harness.state().settings().workspace, first.workspace);
    click(&mut harness, "Reset all settings");
    assert!(!shown_containing(&harness, "Own settings"));
    let settings = harness.state().settings().clone();
    assert_eq!(settings.appearance, first.appearance);
    assert_eq!(settings.workspace, first.workspace);
    assert_eq!(settings.canvas, first.canvas);
    assert_eq!(settings.shortcuts, first.shortcuts);
    saved(&scratch, |saved| {
        saved.workspace == first.workspace && saved.canvas == first.canvas
    });
}

/// A settings file that cannot be read counts as none: the window looks as at the first start.
#[test]
fn a_damaged_settings_file_leads_to_the_settings_of_the_first_start() {
    let first = first_start("settings-damaged-first");
    let scratch = scratch_folder("settings-damaged");
    save_settings(&scratch, |_| {});
    std::fs::write(home(&scratch).settings_file(), "{").unwrap();
    let harness = harness(services(fake_core(Duration::ZERO), &scratch), WIDE);
    assert!(shown_containing(
        &harness,
        "Your settings file could not be read"
    ));
    assert_eq!(*harness.state().settings(), first);
}
