//! Lowering the length of the list of recent projects must never stop the settings from
//! being saved: the list is cut to the new length, the oldest entries go.

mod common;

use common::scratch_folder;
use easylabs_workbench::{AppSettings, EasyLabsHome, SettingsLoad};
use std::path::Path;

#[test]
fn lowering_the_recent_limit_cuts_the_list_and_saves() {
    let scratch = scratch_folder("recent-limit");
    let home = EasyLabsHome::at(scratch.join("home"));
    let mut settings = AppSettings::default();
    for name in ["c", "b", "a"] {
        settings.remember_project(&scratch.join(name));
    }
    assert_eq!(settings.recent_projects.len(), 3);
    settings.workspace.recent_limit = 2;

    assert!(settings.check().is_ok(), "{:?}", settings.check());
    settings.save(&home).expect("the settings are saved");

    let SettingsLoad::Loaded(read) = AppSettings::load(&home) else {
        panic!("the saved file reads back");
    };
    assert_eq!(read.workspace.recent_limit, 2);
    let names: Vec<String> = read
        .recent_projects
        .iter()
        .map(|folder| {
            Path::new(folder)
                .file_name()
                .unwrap()
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    assert_eq!(names, ["a", "b"], "the newest stay, in order");
}

#[test]
fn a_file_whose_list_is_longer_than_its_limit_is_read_and_cut() {
    let mut settings = AppSettings {
        recent_projects: vec!["x".to_owned(), "y".to_owned(), "z".to_owned()],
        ..AppSettings::default()
    };
    settings.workspace.recent_limit = 3;
    let mut value: serde_json::Value =
        serde_json::from_slice(&settings.to_json().unwrap()).unwrap();
    value["workspace"]["recent_limit"] = serde_json::json!(1);
    let read = AppSettings::from_json(&serde_json::to_vec(&value).unwrap())
        .expect("a list that is too long is no reason to set the whole file aside");
    assert_eq!(read.recent_projects, ["x"]);
}
