//! A dataset of text is removed through the window's side of the core: its files go, the file
//! it was added from stays, and the window hears what uses it.

mod common;

use common::{Scratch, live, new_project};
use easylabs_live::LiveCore;
use easylabs_workbench::{Core, DatasetUse, ProjectInfo, TaskContext};
use std::fs;

/// A project with the dataset `story`, and the text it was added from beside it.
fn with_story(scratch: &Scratch) -> (LiveCore, ProjectInfo) {
    let core = live(&scratch.path("home"));
    let project = new_project(&core, &scratch.path("lab"));
    fs::write(scratch.path("story.txt"), "one\ntwo\nthree\nfour\n").unwrap();
    add_story(scratch, &core, &project);
    (core, project)
}

fn add_story(scratch: &Scratch, core: &LiveCore, project: &ProjectInfo) {
    let file = scratch.path("story.txt");
    core.import_dataset(project, &file, None, &TaskContext::detached())
        .unwrap();
}

fn names(core: &LiveCore, project: &ProjectInfo) -> Vec<String> {
    let datasets = core.datasets(project, &TaskContext::detached()).unwrap();
    let names = datasets.into_iter().map(|dataset| dataset.manifest.name);
    names.collect()
}

#[test]
fn a_dataset_added_by_mistake_goes_and_its_file_stays() {
    let scratch = Scratch::new("dataset-removed");
    let (core, project) = with_story(&scratch);
    let task = &TaskContext::detached();
    assert!(names(&core, &project).contains(&"story".to_owned()));
    let used = core.dataset_use(&project, "story", task).unwrap();
    assert_eq!(used, DatasetUse::default());
    assert_eq!(core.remove_dataset(&project, "story", task).unwrap(), 2);
    assert!(!names(&core, &project).contains(&"story".to_owned()));
    assert!(!scratch.path("lab/data/story").exists());
    assert!(scratch.path("story.txt").is_file());
    // The name is free again.
    add_story(&scratch, &core, &project);
}

#[test]
fn the_window_hears_what_uses_a_dataset() {
    let scratch = Scratch::new("dataset-used");
    let (core, project) = with_story(&scratch);
    let task = &TaskContext::detached();
    let used = core.dataset_use(&project, "tiny", task).unwrap();
    assert_eq!(used.recipes, ["recipes/default.json"]);
    assert!(used.running.is_empty() && used.kept.is_empty(), "{used:?}");
}

#[test]
fn a_dataset_whose_description_is_damaged_goes_too() {
    let scratch = Scratch::new("dataset-damaged");
    let (core, project) = with_story(&scratch);
    fs::write(scratch.path("lab/data/story.json"), "{").unwrap();
    let task = &TaskContext::detached();
    let damaged = |core: &LiveCore| core.unusable_datasets(&project, task).unwrap().damaged;
    let told = damaged(&core);
    assert!(told.len() == 1 && told[0].removable, "{told:?}");
    let used = core.dataset_use(&project, "story", task).unwrap();
    assert_eq!(used, DatasetUse::default());
    assert_eq!(core.remove_dataset(&project, "story", task).unwrap(), 2);
    assert!(damaged(&core).is_empty());
    assert!(!scratch.path("lab/data/story").exists());
    assert!(scratch.path("story.txt").is_file());
}

#[test]
fn a_file_that_changed_is_named_inside_the_project_and_nothing_goes() {
    let scratch = Scratch::new("dataset-changed");
    let (core, project) = with_story(&scratch);
    let file = scratch.path("lab/data/story/train.txt");
    fs::write(&file, "my own work\n").unwrap();
    let task = &TaskContext::detached();
    let refused = core.remove_dataset(&project, "story", task).unwrap_err();
    assert_eq!(refused.code, "EL-DATA-025", "{refused:?}");
    assert!(
        refused.message.contains("\"data/story/train.txt\""),
        "{refused:?}"
    );
    assert_eq!(fs::read_to_string(&file).unwrap(), "my own work\n");
    assert!(scratch.path("lab/data/story.json").is_file());
}
