//! The window and the command line keep their settings in one folder.

use easylabs_core::settings_folder_with;
use easylabs_workbench::EasyLabsHome;
use std::{ffi::OsString, path::Path};

fn environment(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<OsString> + use<> {
    let base = Path::new(env!("CARGO_TARGET_TMPDIR"));
    let pairs: Vec<(String, OsString)> = pairs
        .iter()
        .map(|(name, value)| ((*name).to_owned(), base.join(value).into_os_string()))
        .collect();
    move |name| {
        pairs
            .iter()
            .find(|(known, _)| known == name)
            .map(|(_, value)| value.clone())
    }
}

#[test]
fn the_window_and_the_core_find_the_same_settings_folder() {
    let cases: [&[(&str, &str)]; 4] = [
        &[("EASYLABS_HOME", "home")],
        &[("LOCALAPPDATA", "local"), ("APPDATA", "roaming")],
        &[("XDG_DATA_HOME", "xdg"), ("HOME", "someone")],
        &[("HOME", "someone")],
    ];
    for case in cases {
        let variables = environment(case);
        let window = EasyLabsHome::resolve_with(&variables);
        let core = settings_folder_with(&variables);
        match (window, core) {
            (Ok(window), Ok(core)) => assert_eq!(window.root(), core, "{case:?}"),
            (Err(_), Err(_)) => {}
            (window, core) => panic!("{case:?}: the window found {window:?}, the core {core:?}"),
        }
    }
    let nothing = environment(&[]);
    assert!(EasyLabsHome::resolve_with(&nothing).is_err());
    assert!(settings_folder_with(&nothing).is_err());
}

#[test]
fn a_relative_easylabs_home_names_the_same_folder_for_the_window_the_core_and_the_command_line() {
    let variables = |name: &str| (name == "EASYLABS_HOME").then(|| OsString::from("relative-home"));
    // The command line has always taken it from the current folder.
    let expected = std::path::absolute("relative-home").unwrap();
    let window = EasyLabsHome::resolve_with(&variables).unwrap();
    let core = settings_folder_with(&variables).unwrap();
    assert_eq!(window.root(), expected);
    assert_eq!(core, expected);
}
