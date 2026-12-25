//! Datasets of text that are there and cannot be used: an import or a split that was stopped,
//! and a description that is damaged. Each holds its name, so each is told, with the reason,
//! and what a stopped step left can be removed. None of it needs a worker.

mod common;
#[path = "common/media_files.rs"]
mod media_files;

use common::{Scratch, config, no_worker};
use easylabs_core::{Core, DatasetFailure, Project};
use media_files::stop_import;
use std::{fs, ops::ControlFlow, path::PathBuf};

struct Lab {
    scratch: Scratch,
    core: Core,
    project: Project,
}

impl Lab {
    fn new(name: &str) -> Self {
        let scratch = Scratch::new(name);
        let core = Core::new(config(&scratch.path("settings"), no_worker()));
        let project = core
            .create_project(&scratch.path("lab"), "lab", "tiny-bytes")
            .unwrap();
        fs::write(scratch.path("story.txt"), "one\ntwo\nthree\nfour\n").unwrap();
        Self {
            scratch,
            core,
            project,
        }
    }

    fn data(&self, name: &str) -> PathBuf {
        self.scratch.path("lab/data").join(name)
    }

    /// What a step on text leaves in `data` when the program ends right after it said which
    /// folder it makes.
    fn stop_text(&self, name: &str) {
        let journal = format!(
            "{{\"journal\":{{\"version\":1,\"dataset\":\"{name}\"}}}}\n\
             {{\"folder\":{{\"path\":\"data/{name}\"}}}}\n"
        );
        fs::write(self.data(&format!(".{name}.journal")), journal).unwrap();
        fs::create_dir(self.data(name)).unwrap();
    }

    /// The names of the damaged ones with their codes, and those that were stopped.
    fn unusable(&self) -> (Vec<(String, String)>, Vec<String>) {
        let found = self.core.unusable_datasets(&self.project).unwrap();
        let damaged = found
            .damaged
            .into_iter()
            .map(|dataset| (dataset.name, dataset.problem.code().to_owned()))
            .collect();
        (damaged, found.unfinished)
    }
}

fn code<T>(result: Result<T, DatasetFailure>) -> String {
    match result {
        Ok(_) => panic!("it was not refused"),
        Err(failure) => failure.code().to_owned(),
    }
}

#[test]
fn a_stopped_step_on_text_is_told_and_removed_before_the_next_one() {
    let lab = Lab::new("unusable-stopped");
    assert_eq!(lab.unusable(), (Vec::new(), Vec::new()));
    lab.stop_text("story");
    // One that was stopped before it said anything.
    fs::write(lab.data(".early.journal"), b"").unwrap();
    // A stopped import of media is told with those of media.
    stop_import(&lab.scratch.path("lab"), "pets");
    assert_eq!(
        lab.unusable(),
        (Vec::new(), vec!["early".to_owned(), "story".to_owned()])
    );

    let import = || {
        lab.core.import_dataset(
            &lab.project,
            &lab.scratch.path("story.txt"),
            "story",
            None,
            &mut |_| ControlFlow::Continue(()),
        )
    };
    assert_eq!(code(import()), "EL-DATA-019");
    for name in ["story", "early"] {
        let removed = lab.core.remove_media_leftovers(&lab.project, name);
        assert_eq!(removed.unwrap(), 1, "{name}");
    }
    assert!(!lab.data("story").exists());
    assert_eq!(lab.unusable(), (Vec::new(), Vec::new()));
    import().unwrap();
}

#[test]
fn a_damaged_description_is_told_with_its_reason() {
    let lab = Lab::new("unusable-damaged");
    fs::write(lab.data("story.json"), b"{\"schema_version\": 1").unwrap();
    // A journal nobody can trust: nothing can be said of the step, and nothing is removed.
    fs::write(lab.data(".words.journal"), b"{\"journal\":7}\n").unwrap();
    let (damaged, unfinished) = lab.unusable();
    assert!(unfinished.is_empty(), "{unfinished:?}");
    let names: Vec<&str> = damaged.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(names, ["story", "words"], "{damaged:?}");
    assert_eq!(damaged[1].1, "EL-DATA-028");
}

#[test]
fn only_a_dataset_whose_description_makes_no_sense_is_called_removable() {
    let lab = Lab::new("unusable-removable");
    fs::write(lab.data("broken.json"), b"{\"schema_version\": 1").unwrap();
    // A newer EasyLabs reads this one, and checks its files before they go.
    fs::write(lab.data("newer.json"), b"{\"schema_version\": 99}").unwrap();
    fs::write(lab.data(".words.journal"), b"{\"journal\":7}\n").unwrap();
    let found = lab.core.unusable_datasets(&lab.project).unwrap().damaged;
    let told: Vec<(&str, bool)> = found
        .iter()
        .map(|dataset| (dataset.name.as_str(), dataset.removable))
        .collect();
    assert_eq!(told, [("broken", true), ("newer", false), ("words", false)]);
    for (name, removable) in told {
        let removed = lab.core.remove_dataset_or_damaged(&lab.project, name);
        assert_eq!(removed.is_ok(), removable, "{name}");
    }
    assert!(!lab.data("broken.json").exists());
    assert!(lab.data("newer.json").is_file() && lab.data(".words.journal").is_file());
}

#[test]
fn what_is_no_dataset_or_is_one_of_media_is_not_told_here() {
    let lab = Lab::new("unusable-others");
    // Files of the user beside the datasets.
    fs::create_dir(lab.data("my_notes")).unwrap();
    // A description of media that is damaged otherwise.
    fs::write(
        lab.data("pets.json"),
        b"{\"schema_version\": 99, \"kind\": \"media\", \"name\": \"pets\", \"files\": []}",
    )
    .unwrap();
    let media = lab.core.media_datasets(&lab.project).unwrap();
    let listed: Vec<&str> = media.datasets.iter().map(|one| one.name.as_str()).collect();
    assert_eq!(listed, ["pets"]);
    assert_eq!(lab.unusable(), (Vec::new(), Vec::new()));
}

#[test]
fn a_step_that_still_runs_is_not_told_as_stopped() {
    let lab = Lab::new("unusable-running");
    let mut asked = 0;
    lab.core
        .import_dataset(
            &lab.project,
            &lab.scratch.path("story.txt"),
            "story",
            None,
            &mut |_| {
                if lab.data(".story.journal").exists() {
                    asked += 1;
                    assert_eq!(lab.unusable(), (Vec::new(), Vec::new()));
                    let again = lab.core.import_dataset(
                        &lab.project,
                        &lab.scratch.path("story.txt"),
                        "story",
                        None,
                        &mut |_| ControlFlow::Continue(()),
                    );
                    assert_eq!(code(again), "EL-DATA-041");
                }
                ControlFlow::Continue(())
            },
        )
        .unwrap();
    assert!(asked > 0);
}
