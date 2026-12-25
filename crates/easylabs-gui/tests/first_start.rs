//! The page of the first start: every row has an answer already, the language and the look show
//! at once, and the first project gets the name and the folder that were chosen there.

mod common;
mod start_support;

use common::{
    FixedFolder, PATIENCE, WIDE, fake_core, home, press, save_settings, scratch_folder, services,
};
use easylabs_egui_kit::theme_of;
use easylabs_gui::{
    App, CoreTemplates, FileDialogs, PromptFileDialogs, Services, StandardProjects, TemplateSource,
    UiTexts,
};
use easylabs_i18n::Language;
use easylabs_workbench::{AppSettings, Arrangement, Dialog, SettingsLoad, ThemeChoice};
use egui::accesskit::{Role, Toggled};
use egui::{Key, Modifiers, Rect, Vec2, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT as _, Queryable as _};
use start_support::{click, idle, pointer, shown, shown_containing, start_with, tab_to};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

type Window = Harness<'static, App>;

/// The least size the program allows.
const SMALL: Vec2 = vec2(480.0, 360.0);

/// A window on `scratch`, with a template to make a project from, changed by `change`.
fn window(scratch: &Path, size: Vec2, change: impl FnOnce(Services) -> Services) -> Window {
    let core = fake_core(Duration::ZERO);
    let source: Arc<dyn TemplateSource> = Arc::new(CoreTemplates::new(core.clone()));
    start_with(change(services(core, scratch)), Some(source), size)
}

/// The folders in the own folder of a person, whose name follows the language.
fn by_language(scratch: &Path) -> StandardProjects {
    StandardProjects {
        folder: scratch.join("EasyLabs Projects"),
        german: Some(scratch.join("EasyLabs-Projekte")),
    }
}

fn is_open(harness: &Window) -> bool {
    let dialogs = &harness.state().state().dialogs;
    dialogs.contains(&Dialog::FirstStart)
}

/// Whether the choice `label` is the one of its row that is chosen.
fn chosen(harness: &Window, label: &str) -> bool {
    let choice = harness.get_by_role_and_label(Role::RadioButton, label);
    choice.accesskit_node().toggled() == Some(Toggled::True)
}

fn choose(harness: &mut Window, label: &str) {
    pointer(harness, Role::RadioButton, label);
    assert!(chosen(harness, label), "{label}");
}

/// The settings on the disk.
fn saved(scratch: &Path) -> AppSettings {
    match AppSettings::load(&home(scratch)) {
        SettingsLoad::Loaded(saved) => saved,
        other => panic!("nothing was saved: {other:?}"),
    }
}

/// The folder and the name of the open project.
fn made(harness: &Window) -> Option<(PathBuf, String)> {
    let project = harness.state().state().project.as_ref()?;
    Some((project.info.folder.clone(), project.info.file.name.clone()))
}

/// What of the page has the keyboard: its role, its name and its place.
fn at_keyboard(harness: &Window) -> Option<(Role, String, Rect)> {
    let controls = [Role::Button, Role::RadioButton, Role::CheckBox];
    let node = harness
        .query_all_by(|node| controls.contains(&node.role()) && node.is_focused())
        .next()?;
    let known = node.accesskit_node();
    Some((known.role(), known.label().unwrap_or_default(), node.rect()))
}

/// Everything Tab stops at, from the button that starts around to it again.
fn stops(harness: &mut Window, start: &str) -> Vec<(Role, String, Rect)> {
    tab_to(harness, Role::Button, start);
    let mut stops = Vec::new();
    for _ in 0..30 {
        harness.key_press(Key::Tab);
        harness.run();
        if let Some(stop) = at_keyboard(harness) {
            let last = stop.1 == start;
            stops.push(stop);
            if last {
                return stops;
            }
        }
    }
    panic!("Tab does not come back to “{start}”: {stops:?}");
}

#[test]
fn every_row_has_an_answer_and_one_press_is_enough() {
    let scratch = scratch_folder("first-start-answers");
    let mut harness = window(&scratch, WIDE, |services| services);
    for (label, first) in [
        ("English", true),
        ("Deutsch", false),
        ("Light", false),
        ("Dark", true),
        ("High contrast", false),
        ("Simple (recommended)", true),
        ("Free (expert)", false),
    ] {
        assert_eq!(chosen(&harness, label), first, "{label}");
    }
    let folder = start_support::projects_folder(&scratch);
    assert!(shown(&harness, &folder.display().to_string()));
    assert!(!folder.exists(), "the first project makes the folder");

    click(&mut harness, "Start EasyLabs");
    assert!(!is_open(&harness));
    let saved = saved(&scratch);
    assert_eq!(saved.language, Some(Language::En));
    assert_eq!(saved.appearance.theme, ThemeChoice::Dark);
    assert_eq!(saved.workspace.arrangement, Arrangement::Simple);
    assert!(!saved.updates.check_at_start);
    // This folder lies with everything else of EasyLabs, wherever that is moved to.
    assert_eq!(saved.projects_folder, None);
    assert!(!folder.exists(), "the first project makes the folder");
}

#[test]
fn the_language_and_the_look_show_at_once() {
    let scratch = scratch_folder("first-start-at-once");
    let mut harness = window(&scratch, WIDE, |services| services);
    choose(&mut harness, "Deutsch");
    harness.get_by_role_and_label(Role::Dialog, "Bevor du loslegst");
    assert!(chosen(&harness, "Dunkel") && theme_of(&harness.ctx).is_dark());
    choose(&mut harness, "Hell");
    assert!(!theme_of(&harness.ctx).is_dark());
    choose(&mut harness, "Frei (Experte)");
    assert!(is_open(&harness), "nothing but the button ends it");

    click(&mut harness, "EasyLabs starten");
    let saved = saved(&scratch);
    assert_eq!(saved.language, Some(Language::De));
    assert_eq!(saved.appearance.theme, ThemeChoice::Light);
    assert_eq!(saved.workspace.arrangement, Arrangement::Expert);
}

/// The computer may say how it is set only after the person chose.
#[test]
fn a_look_that_was_chosen_goes_before_the_one_of_the_computer() {
    let scratch = scratch_folder("first-start-own-look");
    let mut harness = window(&scratch, WIDE, |services| services);
    choose(&mut harness, "Light");
    choose(&mut harness, "Dark");
    harness.input_mut().system_theme = Some(egui::Theme::Light);
    harness.run();
    assert!(chosen(&harness, "Dark"));
    assert!(theme_of(&harness.ctx).is_dark());
}

/// The folder and the first project are called as the person speaks, and another language later
/// moves nothing.
#[test]
fn the_folder_and_the_first_project_are_named_in_the_language_chosen() {
    for (system, language, folder, name) in [
        (
            Language::De,
            Language::En,
            "EasyLabs Projects",
            "My first model",
        ),
        (
            Language::En,
            Language::De,
            "EasyLabs-Projekte",
            "Mein erstes Modell",
        ),
    ] {
        let scratch = scratch_folder("first-start-named");
        let mut harness = window(&scratch, WIDE, |services| {
            services
                .with_system_language(system)
                .with_standard_projects(by_language(&scratch))
        });
        let texts = UiTexts::new(language).unwrap();
        choose(&mut harness, &texts.language_name(language));
        let folder = scratch.join(folder);
        let path = folder.display().to_string();
        assert!(shown(&harness, &path), "{path}");
        click(&mut harness, &texts.text("first_start.start"));
        assert_eq!(saved(&scratch).projects_folder.as_ref(), Some(&path));

        // It is the folder of this person: the settings offer no way back to it.
        press(&mut harness, Modifiers::CTRL, Key::Comma);
        assert!(shown(&harness, &texts.text("settings.projects_change")));
        assert!(!shown(&harness, &texts.text("settings.projects_standard")));
        press(&mut harness, Modifiers::NONE, Key::Escape);

        click(&mut harness, &texts.text("templates.train_now"));
        assert_eq!(made(&harness), Some((folder.join(name), name.to_owned())));
    }
}

#[test]
fn the_first_project_goes_to_the_folder_chosen() {
    let scratch = scratch_folder("first-start-folder");
    let work = scratch.join("my work");
    std::fs::create_dir_all(&work).unwrap();
    let mut harness = window(&scratch, WIDE, |services| {
        services
            .with_standard_projects(by_language(&scratch))
            .with_files(Arc::new(FixedFolder(work.clone())))
    });
    click(&mut harness, "Change…");
    let path = work.display().to_string();
    assert!(shown(&harness, &path));
    // A folder that was chosen stays, whatever is chosen after it.
    choose(&mut harness, "Deutsch");
    assert!(shown(&harness, &path));
    choose(&mut harness, "English");

    click(&mut harness, "Start EasyLabs");
    assert_eq!(saved(&scratch).projects_folder, Some(path));
    click(&mut harness, "Train it now");
    let name = "My first model".to_owned();
    assert_eq!(made(&harness), Some((work.join(&name), name)));
}

/// A dialog for a folder that is cancelled every time.
struct Cancels;

impl FileDialogs for Cancels {
    fn pick_folder(&self, _title: &str) -> Option<PathBuf> {
        None
    }

    fn pick_file(&self, _title: &str, _filters: &[(&str, &[&str])]) -> Option<PathBuf> {
        None
    }
}

#[test]
fn a_choice_of_the_folder_that_is_cancelled_changes_nothing() {
    let scratch = scratch_folder("first-start-cancelled");
    let mut harness = window(&scratch, WIDE, |services| {
        services
            .with_standard_projects(by_language(&scratch))
            .with_files(Arc::new(Cancels))
    });
    let usual = scratch.join("EasyLabs Projects").display().to_string();
    assert!(shown(&harness, &usual));
    click(&mut harness, "Change…");
    assert!(is_open(&harness) && shown(&harness, &usual));
    assert_eq!(harness.state().settings().projects_folder, None);
    // The keyboard is where it was before the dialog.
    let at = at_keyboard(&harness).map(|(_, name, _)| name);
    assert_eq!(at.as_deref(), Some("Change…"));
}

/// A project inside another one is never meant, and here it would be every new one.
#[test]
fn a_folder_in_a_project_is_not_taken() {
    let scratch = scratch_folder("first-start-in-project");
    let project = scratch.join("a project");
    std::fs::create_dir_all(&project).unwrap();
    std::fs::write(project.join("easylabs.toml"), "").unwrap();
    let mut harness = window(&scratch, WIDE, |services| {
        services.with_files(Arc::new(FixedFolder(project.clone())))
    });
    click(&mut harness, "Change…");
    assert!(shown_containing(&harness, "belongs to a project already"));
    assert_eq!(harness.state().settings().projects_folder, None);
}

/// Without dialogs of the system the window asks for the path itself, over the page.
#[test]
fn the_folder_can_be_typed_where_the_system_has_no_dialogs() {
    let scratch = scratch_folder("first-start-typed");
    let work = scratch.join("my work");
    std::fs::create_dir_all(&work).unwrap();
    let mut harness = window(&scratch, WIDE, |services| {
        services.with_files(Arc::new(PromptFileDialogs::default()))
    });
    // The task waits for the answer, so the window has work until then.
    harness
        .get_by_role_and_label(Role::Button, "Change…")
        .click();
    let started = Instant::now();
    let asked = |harness: &Window| {
        harness
            .query_by(|node| node.role() == Role::TextInput && node.is_focused())
            .is_some()
    };
    while !asked(&harness) {
        assert!(started.elapsed() < PATIENCE, "the window asks for no path");
        harness.step();
        std::thread::sleep(Duration::from_millis(1));
    }
    let path = work.display().to_string();
    harness
        .get_by(|node| node.role() == Role::TextInput && node.is_focused())
        .type_text(&path);
    harness.run();
    harness.key_press(Key::Enter);
    harness.run();
    idle(&mut harness);
    assert!(is_open(&harness) && shown(&harness, &path));
    assert_eq!(harness.state().settings().projects_folder, Some(path));
}

/// Tab stops once in each row, from the top to the button, and the arrow keys choose.
#[test]
fn the_keyboard_alone_is_enough() {
    let scratch = scratch_folder("first-start-keyboard");
    let mut harness = window(&scratch, WIDE, |services| services);
    let names: Vec<String> = stops(&mut harness, "Start EasyLabs")
        .into_iter()
        .map(|(_, name, _)| name)
        .collect();
    assert_eq!(
        names,
        [
            "English",
            "Dark",
            "Simple (recommended)",
            "Change…",
            "Check for updates when EasyLabs starts",
            "Start EasyLabs",
        ]
    );
    tab_to(&mut harness, Role::RadioButton, "Dark");
    harness.key_press(Key::ArrowLeft);
    idle(&mut harness);
    assert!(chosen(&harness, "Light") && !theme_of(&harness.ctx).is_dark());
    tab_to(&mut harness, Role::RadioButton, "English");
    harness.key_press(Key::ArrowRight);
    idle(&mut harness);
    assert!(chosen(&harness, "Deutsch"));
    tab_to(&mut harness, Role::Button, "EasyLabs starten");
    harness.key_press(Key::Enter);
    harness.run();
    idle(&mut harness);
    assert!(!is_open(&harness));
    let saved = saved(&scratch);
    assert_eq!(saved.language, Some(Language::De));
    assert_eq!(saved.appearance.theme, ThemeChoice::Light);
}

/// Whoever starts with the keyboard goes on at the first thing there is to do, and not at the top
/// of the window. The key that started does not press that as well, however long it is held.
#[test]
fn after_the_first_start_the_keyboard_is_at_the_first_step() {
    let scratch = scratch_folder("first-start-goes-on");
    let mut harness = window(&scratch, WIDE, |services| services);
    for _ in 0..4 {
        harness.key_down(Key::Enter);
        harness.run();
    }
    assert!(!is_open(&harness));
    harness.key_up(Key::Enter);
    idle(&mut harness);
    let at = at_keyboard(&harness).map(|(_, name, _)| name);
    assert_eq!(at.as_deref(), Some("Train it now"));
    assert_eq!(made(&harness), None);

    harness.key_press(Key::Enter);
    idle(&mut harness);
    let name = made(&harness).map(|(_, name)| name);
    assert_eq!(name.as_deref(), Some("My first model"));
}

/// Whoever uses the pointer sees no mark of the keyboard on the page.
#[test]
fn after_the_first_start_with_the_pointer_nothing_has_the_keyboard() {
    let scratch = scratch_folder("first-start-pointer");
    let mut harness = window(&scratch, WIDE, |services| services);
    pointer(&mut harness, Role::Button, "Start EasyLabs");
    idle(&mut harness);
    assert!(!is_open(&harness));
    assert_eq!(at_keyboard(&harness), None);
}

/// In the smallest window and with the largest text the page scrolls: whatever the keyboard
/// comes to is in view as a whole, and the button that starts always is.
#[test]
fn every_row_can_be_reached_in_a_small_window() {
    for (size, percent) in [(SMALL, 100), (SMALL, 200), (WIDE, 200)] {
        for language in [Language::En, Language::De] {
            let case = format!("{language:?} in {size:?} at {percent} %");
            let scratch = scratch_folder("first-start-small");
            save_settings(&scratch, |settings| {
                settings.language = None;
                settings.appearance.text_size_percent = percent;
            });
            let mut harness = window(&scratch, size, |services| {
                services.with_system_language(language)
            });
            let texts = UiTexts::new(language).unwrap();
            let start = texts.text("first_start.start");
            let room = Rect::from_min_size(egui::Pos2::ZERO, size).expand(0.5);
            let found = stops(&mut harness, &start);
            assert_eq!(found.len(), 6, "{case}: {found:?}");
            for (_, name, rect) in found {
                assert!(room.contains_rect(rect), "{case}: {name} at {rect:?}");
            }
            let button = harness.get_by_role_and_label(Role::Button, &start).rect();
            assert!(room.contains_rect(button), "{case}: {button:?}");
        }
    }
}
