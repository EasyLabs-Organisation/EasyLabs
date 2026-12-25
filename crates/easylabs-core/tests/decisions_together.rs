//! Two cores, in one program or in two, that record decisions of the user at the same
//! moment keep every decision of both.

mod common;

use common::{Scratch, config, no_worker};
use easylabs_core::Core;
use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
    process::Command,
    sync::{Arc, Barrier},
    thread,
};

/// Set in a copy of this test program that records decisions for the test that started it:
/// the tag of its projects.
const ROLE: &str = "EASYLABS_TEST_DECIDER";
/// The settings folder and the folder of projects of such a copy.
const SETTINGS: &str = "EASYLABS_TEST_DECIDER_SETTINGS";
const PROJECTS: &str = "EASYLABS_TEST_DECIDER_PROJECTS";
/// How many projects each core makes, and so approves.
const EACH: usize = 12;

/// Makes [`EACH`] projects `{tag}0`, `{tag}1`, … in `projects`, each approved in `settings`.
fn decide(settings: &Path, projects: &Path, tag: &str) {
    let core = Core::new(config(settings, no_worker()));
    for index in 0..EACH {
        let name = format!("{tag}{index}");
        core.create_project(&projects.join(&name), &name, "tiny-bytes")
            .unwrap();
    }
}

/// The folders approved in `settings`, by their last part.
fn approved(settings: &Path) -> BTreeSet<String> {
    let text = fs::read_to_string(settings.join("trust.json")).unwrap();
    let value: serde_json::Value = serde_json::from_str(&text).unwrap();
    value["projects"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| {
            let folder = PathBuf::from(entry["folder"].as_str().unwrap());
            folder.file_name().unwrap().to_string_lossy().into_owned()
        })
        .collect()
}

/// Every project `{tag}{index}` of `tags`.
fn every_project(tags: &[&str]) -> BTreeSet<String> {
    tags.iter()
        .flat_map(|tag| (0..EACH).map(move |index| format!("{tag}{index}")))
        .collect()
}

#[test]
fn two_cores_in_one_program_keep_every_decision_of_both() {
    let scratch = Scratch::new("decisions-threads");
    let settings = scratch.path("settings");
    let projects = scratch.path("projects");
    let start = Arc::new(Barrier::new(2));
    let deciders: Vec<_> = ["a", "b"]
        .into_iter()
        .map(|tag| {
            let (settings, projects, start) = (settings.clone(), projects.clone(), start.clone());
            thread::spawn(move || {
                start.wait();
                decide(&settings, &projects, tag);
            })
        })
        .collect();
    for decider in deciders {
        decider.join().unwrap();
    }
    assert_eq!(approved(&settings), every_project(&["a", "b"]));
}

#[test]
fn two_programs_keep_every_decision_of_both() {
    if let Ok(tag) = std::env::var(ROLE) {
        let settings = PathBuf::from(std::env::var_os(SETTINGS).unwrap());
        let projects = PathBuf::from(std::env::var_os(PROJECTS).unwrap());
        decide(&settings, &projects, &tag);
        return;
    }
    let scratch = Scratch::new("decisions-programs");
    let settings = scratch.path("settings");
    let projects = scratch.path("projects");
    let program = std::env::current_exe().unwrap();
    let deciders: Vec<_> = ["a", "b"]
        .into_iter()
        .map(|tag| {
            Command::new(&program)
                .args([
                    "--exact",
                    "two_programs_keep_every_decision_of_both",
                    "--test-threads=1",
                ])
                .env(ROLE, tag)
                .env(SETTINGS, &settings)
                .env(PROJECTS, &projects)
                .spawn()
                .unwrap()
        })
        .collect();
    for mut decider in deciders {
        assert!(decider.wait().unwrap().success(), "a decider failed");
    }
    assert_eq!(approved(&settings), every_project(&["a", "b"]));
}
