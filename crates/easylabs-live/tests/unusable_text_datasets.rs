//! Datasets of text the window cannot offer for training: an import that was stopped halfway
//! and a dataset whose description is damaged. Both hold the name of the dataset, so the
//! window hears of each, and what a stopped import left can be removed from there.

mod common;

use common::{Scratch, live, new_project};
use easylabs_live::LiveCore;
use easylabs_workbench::{Core, ProjectInfo, TaskContext};
use std::fs;

/// A project that holds what an import of `story.txt` leaves when the program is ended right
/// after its first step, and the text itself beside it.
fn stopped(scratch: &Scratch) -> (LiveCore, ProjectInfo) {
    let core = live(&scratch.path("home"));
    let project = new_project(&core, &scratch.path("lab"));
    fs::write(scratch.path("story.txt"), "one\ntwo\nthree\nfour\n").unwrap();
    fs::write(
        scratch.path("lab/data/.story.journal"),
        "{\"journal\":{\"version\":1,\"dataset\":\"story\"}}\n",
    )
    .unwrap();
    (core, project)
}

#[test]
fn a_stopped_import_of_a_text_is_told_to_the_window() {
    let scratch = Scratch::new("stopped-text-listed");
    let (core, project) = stopped(&scratch);
    let task = &TaskContext::detached();
    // The name is taken, so the file cannot be added again.
    let refused = core
        .import_dataset(&project, &scratch.path("story.txt"), None, task)
        .unwrap_err();
    assert_eq!(refused.code, "EL-DATA-019", "{refused:?}");
    let found = core.unusable_datasets(&project, task).unwrap();
    assert_eq!(found.unfinished, ["story"]);
    assert!(found.damaged.is_empty(), "{found:?}");
    // Neither a recipe nor the part for media can use it.
    let texts = core.datasets(&project, task).unwrap();
    assert!(texts.iter().all(|dataset| dataset.manifest.name != "story"));
    let media = core.media_datasets(&project, task).unwrap();
    assert!(media.unfinished.is_empty(), "{media:?}");
}

#[test]
fn a_stopped_import_of_a_text_can_be_removed_and_done_again() {
    let scratch = Scratch::new("stopped-text-removed");
    let (core, project) = stopped(&scratch);
    let task = &TaskContext::detached();
    core.remove_media_leftovers(&project, "story", task)
        .unwrap();
    assert!(!scratch.path("lab/data/.story.journal").exists());
    let found = core.unusable_datasets(&project, task).unwrap();
    assert!(found.is_empty(), "{found:?}");
    let added = core
        .import_dataset(&project, &scratch.path("story.txt"), None, task)
        .unwrap();
    assert_eq!(added.dataset.manifest.name, "story");
}

/// A dataset does not disappear from the window because its description was damaged: the
/// person would take the data for lost, while its files are still there.
#[test]
fn a_text_dataset_with_a_damaged_description_is_not_hidden() {
    let scratch = Scratch::new("damaged-text-listed");
    let core = live(&scratch.path("home"));
    let project = new_project(&core, &scratch.path("lab"));
    let task = &TaskContext::detached();
    fs::write(scratch.path("story.txt"), "one\ntwo\nthree\nfour\n").unwrap();
    core.import_dataset(&project, &scratch.path("story.txt"), None, task)
        .unwrap();
    fs::write(
        scratch.path("lab/data/story.json"),
        "{\"schema_version\": 1",
    )
    .unwrap();

    let found = core.unusable_datasets(&project, task).unwrap();
    let names: Vec<&str> = found.damaged.iter().map(|one| one.name.as_str()).collect();
    assert_eq!(names, ["story"], "{found:?}");
    let problem = &found.damaged[0].problem;
    assert!(problem.code.starts_with("EL-"), "{problem:?}");
    assert!(problem.message.contains("story"), "{problem:?}");
    assert!(found.unfinished.is_empty(), "{found:?}");
    // The others can still be read.
    let texts = core.datasets(&project, task).unwrap();
    assert!(!texts.is_empty());
    assert!(texts.iter().all(|dataset| dataset.manifest.name != "story"));
}
