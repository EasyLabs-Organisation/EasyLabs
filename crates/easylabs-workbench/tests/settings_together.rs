//! Two windows, in one program or in two, that save the settings at the same moment: what
//! each changed is kept; where both changed the same setting the later save wins and says
//! so.

mod common;

use common::scratch_folder;
use easylabs_i18n::Language;
use easylabs_workbench::{AppSettings, EasyLabsHome, SettingsLoad, ThemeChoice};
use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
    process::Command,
    sync::{Arc, Barrier},
    thread,
};

/// Set in a copy of this test program that saves settings for the test that started it:
/// the tag of its changes.
const ROLE: &str = "EASYLABS_TEST_SETTINGS_WINDOW";
/// The settings folder of such a copy.
const HOME: &str = "EASYLABS_TEST_SETTINGS_HOME";
/// How many changes each window saves.
const EACH: usize = 20;

fn home(test: &str) -> EasyLabsHome {
    EasyLabsHome::at(scratch_folder(test).join("EasyLabs"))
}

fn loaded(home: &EasyLabsHome) -> AppSettings {
    match AppSettings::load(home) {
        SettingsLoad::Loaded(settings) => settings,
        SettingsLoad::Fresh => AppSettings::default(),
        other => panic!("the settings must be readable: {other:?}"),
    }
}

/// A window that reads the settings, changes them as `change` says and saves its changes,
/// [`EACH`] times, each from the copy it read last.
fn window(home: &EasyLabsHome, tag: &str) {
    let mut seen = loaded(home);
    for index in 0..EACH {
        let mut changed = seen.clone();
        changed.overrides_mut(Path::new(&format!("{tag}{index}")));
        let (saved, report) = changed.save_changes(&seen, home).unwrap();
        assert!(report.overridden.is_empty(), "{:?}", report.overridden);
        seen = saved;
    }
}

/// The projects with settings of their own in `home`.
fn projects(home: &EasyLabsHome) -> BTreeSet<String> {
    loaded(home).projects.into_keys().collect()
}

fn every_change(tags: &[&str]) -> BTreeSet<String> {
    tags.iter()
        .flat_map(|tag| (0..EACH).map(move |index| format!("{tag}{index}")))
        .collect()
}

#[test]
fn changes_of_two_windows_to_different_settings_are_both_kept() {
    let home = home("different");
    AppSettings::default().save(&home).unwrap();
    let first = loaded(&home);
    let second = loaded(&home);

    let mut language = first.clone();
    language.language = Some(Language::De);
    let (_, report) = language.save_changes(&first, &home).unwrap();
    assert!(report.overridden.is_empty());

    let mut recent = second.clone();
    recent.remember_project(Path::new("C:\\projects\\lab"));
    recent.appearance.theme = ThemeChoice::HighContrast;
    let (saved, report) = recent.save_changes(&second, &home).unwrap();
    assert!(report.overridden.is_empty());

    let now = loaded(&home);
    assert_eq!(now, saved, "the save returns what it wrote");
    assert_eq!(now.language, Some(Language::De), "the first change is kept");
    assert_eq!(now.recent_projects, ["C:\\projects\\lab"]);
    assert_eq!(now.appearance.theme, ThemeChoice::HighContrast);
}

#[test]
fn on_the_same_setting_the_later_save_wins_and_says_so() {
    let home = home("same");
    AppSettings::default().save(&home).unwrap();
    let first = loaded(&home);
    let second = loaded(&home);

    let mut german = first.clone();
    german.language = Some(Language::De);
    german.save_changes(&first, &home).unwrap();

    let mut english = second.clone();
    english.language = Some(Language::En);
    english.appearance.theme = ThemeChoice::HighContrast;
    let (_, report) = english.save_changes(&second, &home).unwrap();
    assert_eq!(report.overridden, ["language"]);

    let now = loaded(&home);
    assert_eq!(now.language, Some(Language::En));
    assert_eq!(now.appearance.theme, ThemeChoice::HighContrast);

    // A window that changed the same setting to the same value replaced nothing.
    let third = loaded(&home);
    let same = AppSettings {
        language: Some(Language::En),
        ..AppSettings::default()
    };
    let (_, report) = same.save_changes(&AppSettings::default(), &home).unwrap();
    assert!(report.overridden.is_empty(), "{:?}", report.overridden);
    assert_eq!(loaded(&home), third, "nothing else changed");
}

#[test]
fn projects_opened_in_two_windows_are_all_remembered() {
    let home = home("recent");
    AppSettings::default().save(&home).unwrap();
    let first = loaded(&home);
    let second = loaded(&home);

    let mut one = first.clone();
    one.remember_project(Path::new("one"));
    one.save_changes(&first, &home).unwrap();
    let mut two = second.clone();
    two.remember_project(Path::new("two"));
    let (_, report) = two.save_changes(&second, &home).unwrap();
    assert!(report.overridden.is_empty(), "{:?}", report.overridden);
    assert_eq!(loaded(&home).recent_projects, ["two", "one"]);

    // A project one window forgot stays forgotten; the list keeps its limit.
    let first = loaded(&home);
    let second = loaded(&home);
    let mut forget = first.clone();
    forget.forget_project(Path::new("one"));
    forget.save_changes(&first, &home).unwrap();
    let mut many = second.clone();
    for index in 0..40 {
        many.remember_project(Path::new(&format!("p{index}")));
    }
    many.save_changes(&second, &home).unwrap();
    let now = loaded(&home);
    assert!(!now.recent_projects.contains(&"one".to_owned()));
    assert_eq!(now.recent_projects.first().map(String::as_str), Some("p39"));
    assert!(now.check().is_ok());
}

#[test]
fn a_window_that_saves_while_its_save_ran_keeps_both_its_changes_and_the_others() {
    // What the window does after a save that ran in the background: the change made since
    // the save started, on top of what the save brought back.
    let home = home("rebase");
    AppSettings::default().save(&home).unwrap();
    let start = loaded(&home);
    let other = loaded(&home);

    let mut snapshot = start.clone();
    snapshot.language = Some(Language::De);
    let mut in_window = snapshot.clone();
    in_window.appearance.theme = ThemeChoice::HighContrast;

    let mut elsewhere = other.clone();
    elsewhere.remember_project(Path::new("elsewhere"));
    elsewhere.save_changes(&other, &home).unwrap();

    let (saved, _) = snapshot.save_changes(&start, &home).unwrap();
    let (window, overridden) = in_window.rebased(&snapshot, &saved);
    assert!(overridden.is_empty());
    assert_eq!(window.language, Some(Language::De));
    assert_eq!(window.appearance.theme, ThemeChoice::HighContrast);
    assert_eq!(window.recent_projects, ["elsewhere"]);
}

#[test]
fn two_windows_in_one_program_keep_every_change() {
    let home = home("threads");
    let start = Arc::new(Barrier::new(2));
    let windows: Vec<_> = ["a", "b"]
        .into_iter()
        .map(|tag| {
            let (home, start) = (home.clone(), start.clone());
            thread::spawn(move || {
                start.wait();
                window(&home, tag);
            })
        })
        .collect();
    for window in windows {
        window.join().unwrap();
    }
    assert_eq!(projects(&home), every_change(&["a", "b"]));
}

#[test]
fn two_programs_keep_every_change() {
    if let Ok(tag) = std::env::var(ROLE) {
        let home = EasyLabsHome::at(PathBuf::from(std::env::var_os(HOME).unwrap()));
        window(&home, &tag);
        return;
    }
    let home = home("programs");
    let program = std::env::current_exe().unwrap();
    let windows: Vec<_> = ["a", "b"]
        .into_iter()
        .map(|tag| {
            Command::new(&program)
                .args([
                    "--exact",
                    "two_programs_keep_every_change",
                    "--test-threads=1",
                ])
                .env(ROLE, tag)
                .env(HOME, home.root())
                .spawn()
                .unwrap()
        })
        .collect();
    for mut window in windows {
        assert!(window.wait().unwrap().success(), "a window failed");
    }
    assert_eq!(projects(&home), every_change(&["a", "b"]));
}
