//! Clock, home folder and messages.

mod common;

use easylabs_i18n::{Language, Translator};
use easylabs_workbench::{Arg, Clock, EasyLabsHome, ManualClock, Msg, SystemClock};
use std::{
    ffi::OsString,
    path::{Path, PathBuf},
};

#[test]
fn a_manual_clock_moves_only_when_told() {
    let clock = ManualClock::new(5);
    assert_eq!(clock.now_ms(), 5);
    assert_eq!(clock.now_ms(), 5);
    clock.advance(10);
    assert_eq!(clock.now_ms(), 15);
    clock.set(3);
    assert_eq!(clock.now_ms(), 3);
}

#[test]
fn the_system_clock_never_runs_backwards() {
    let clock = SystemClock::new();
    let first = clock.now_ms();
    let second = clock.now_ms();
    assert!(second >= first);
}

fn vars(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<OsString> {
    let pairs: Vec<(String, OsString)> = pairs
        .iter()
        .map(|(name, value)| ((*name).to_owned(), OsString::from(*value)))
        .collect();
    move |name| {
        pairs
            .iter()
            .find(|(given, _)| given == name)
            .map(|(_, value)| value.clone())
    }
}

#[test]
fn the_home_folder_can_be_set_for_tests_and_portable_use() {
    let root = common::scratch_folder("home-set");
    let given = root.to_string_lossy().into_owned();
    let home = EasyLabsHome::resolve_with(&vars(&[("EASYLABS_HOME", &given)])).unwrap();
    assert_eq!(home.root(), root.as_path());
    assert_eq!(home.settings_file(), root.join("settings.json"));
    assert_eq!(home.components_folder(), root.join("components"));
}

/// An empty home folder is refused. A relative one is taken from the current folder, as the
/// command line and the core take it, so that one setting names one folder in every
/// program.
#[test]
fn a_relative_or_empty_home_folder_is_refused() {
    let error = EasyLabsHome::resolve_with(&vars(&[("EASYLABS_HOME", "")])).unwrap_err();
    assert_eq!(error.code(), "EL-WB-003");
    for value in ["relative\\folder", "relative/folder"] {
        let home = EasyLabsHome::resolve_with(&vars(&[("EASYLABS_HOME", value)])).unwrap();
        assert!(home.root().is_absolute(), "{value:?}");
        assert_eq!(
            home.root(),
            std::path::absolute(value).unwrap(),
            "{value:?}"
        );
    }
}

#[cfg(windows)]
#[test]
fn on_windows_the_home_folder_is_in_local_app_data() {
    let root = common::scratch_folder("home-local");
    let given = root.to_string_lossy().into_owned();
    let home = EasyLabsHome::resolve_with(&vars(&[("LOCALAPPDATA", &given)])).unwrap();
    assert_eq!(home.root(), root.join("EasyLabs").as_path());

    let error =
        EasyLabsHome::resolve_with(&vars(&[("LOCALAPPDATA", "not\\absolute")])).unwrap_err();
    assert_eq!(error.code(), "EL-WB-003");
    let error = EasyLabsHome::resolve_with(&vars(&[])).unwrap_err();
    assert_eq!(error.code(), "EL-WB-003");
}

/// A program started from the Finder gets no variable of the shell: only the home folder counts,
/// so that the window and the command line find one folder.
#[cfg(target_os = "macos")]
#[test]
fn on_macos_the_home_folder_is_in_the_library_of_the_person() {
    let root = common::scratch_folder("home-library");
    let given = root.to_string_lossy().into_owned();
    let resolve = |pairs: &[(&str, &str)]| EasyLabsHome::resolve_with(&vars(pairs));
    let usual = root
        .join("Library")
        .join("Application Support")
        .join("EasyLabs");
    let home = resolve(&[("XDG_DATA_HOME", "/another"), ("HOME", &given)]).unwrap();
    assert_eq!(home.root(), usual.as_path());
    for wrong in [&[("HOME", "not/absolute")][..], &[]] {
        assert_eq!(resolve(wrong).unwrap_err().code(), "EL-WB-003");
    }
}

#[cfg(not(any(windows, target_os = "macos")))]
#[test]
fn elsewhere_the_home_folder_is_in_the_folder_for_the_data_of_the_person() {
    let root = common::scratch_folder("home-data");
    let given = root.to_string_lossy().into_owned();
    let resolve = |pairs: &[(&str, &str)]| EasyLabsHome::resolve_with(&vars(pairs));
    let home = resolve(&[("XDG_DATA_HOME", &given), ("HOME", "/another")]).unwrap();
    assert_eq!(home.root(), root.join("EasyLabs").as_path());

    // An empty variable counts as one that is not set.
    let usual = root.join(".local").join("share").join("EasyLabs");
    let home = resolve(&[("HOME", &given)]).unwrap();
    assert_eq!(home.root(), usual.as_path());
    let home = resolve(&[("XDG_DATA_HOME", ""), ("HOME", &given)]).unwrap();
    assert_eq!(home.root(), usual.as_path());

    let error = resolve(&[("XDG_DATA_HOME", "not/absolute"), ("HOME", &given)]).unwrap_err();
    assert_eq!(error.code(), "EL-WB-003");
    let error = resolve(&[("HOME", "not/absolute")]).unwrap_err();
    assert_eq!(error.code(), "EL-WB-003");
    let error = resolve(&[]).unwrap_err();
    assert_eq!(error.code(), "EL-WB-003");
}

#[test]
fn a_home_folder_can_be_given_directly() {
    let home = EasyLabsHome::at(PathBuf::from("somewhere"));
    assert_eq!(home.root(), Path::new("somewhere"));
}

#[test]
fn a_message_renders_in_both_languages() {
    let english = Translator::builtin(Language::En).unwrap();
    let german = Translator::builtin(Language::De).unwrap();
    let message = Msg::new("area.train");
    assert_eq!(message.render(&english), "Train");
    assert_eq!(message.render(&german), "Trainieren");
}

#[test]
fn a_count_chooses_the_plural_form() {
    let german = Translator::builtin(Language::De).unwrap();
    assert_eq!(
        Msg::new("steps")
            .with("count", Arg::Count(1))
            .render(&german),
        "1 Schritt"
    );
    assert_eq!(
        Msg::new("steps")
            .with("count", Arg::Count(2))
            .render(&german),
        "2 Schritte"
    );
}

#[test]
fn numbers_follow_the_language() {
    let english = Translator::builtin(Language::En).unwrap();
    let german = Translator::builtin(Language::De).unwrap();
    let loss = Msg::new("progress.loss").with(
        "loss",
        Arg::Float {
            value: 0.4123,
            decimals: 3,
        },
    );
    assert_eq!(loss.render(&english), "Loss: 0.412");
    assert_eq!(loss.render(&german), "Verlust: 0,412");

    let step = Msg::new("progress.step_of")
        .with("step", Arg::Int(-3))
        .with("total", Arg::Count(2000));
    assert_eq!(step.render(&english), "Step -3 of 2000");
}

#[test]
fn a_missing_value_stays_visible() {
    let english = Translator::builtin(Language::En).unwrap();
    let message = Msg::new("progress.loss");
    assert_eq!(message.render(&english), "Loss: [missing: loss]");
    let unknown = Msg::new("no.such.key");
    assert_eq!(unknown.render(&english), "[missing text: no.such.key]");
}

#[test]
fn texts_and_codes_are_inserted_as_they_are() {
    let english = Translator::builtin(Language::En).unwrap();
    let message = Msg::new("inspector.unconnected")
        .with("input", Arg::Text("x".to_owned()))
        .with("node", Arg::Code("linear_1".to_owned()));
    assert_eq!(
        message.render(&english),
        "The input “x” of “linear_1” is not connected."
    );
    assert_eq!(message.key(), "inspector.unconnected");
    assert_eq!(message.args().len(), 2);
}
