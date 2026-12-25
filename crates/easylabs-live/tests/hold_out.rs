//! A part held back for checking, as the window asks for it: while a file is taken in, and
//! of a dataset that has only the part to train on.

mod common;

use common::{Scratch, live, new_project};
use easylabs_live::LiveCore;
use easylabs_workbench::{
    Core, DatasetInfo, HeldOut, HoldOut, ProjectInfo, SplitIntegrity, SplitUnit, TaskContext,
    WbError,
};
use std::{fs, thread};

fn lab(scratch: &Scratch) -> (LiveCore, ProjectInfo) {
    let core = live(&scratch.path("home"));
    let project = new_project(&core, &scratch.path("lab"));
    (core, project)
}

/// The dataset `name` as the list of the project shows it.
fn listed(core: &LiveCore, project: &ProjectInfo, name: &str) -> Option<DatasetInfo> {
    let datasets = core.datasets(project, &TaskContext::detached()).unwrap();
    datasets
        .into_iter()
        .find(|dataset| dataset.manifest.name == name)
}

fn story(lines: usize) -> String {
    (0..lines).map(|line| format!("line {line}\n")).collect()
}

#[test]
fn a_text_is_taken_in_as_one_dataset_with_both_parts() {
    let scratch = Scratch::new("hold-out-text");
    let (core, project) = lab(&scratch);
    let file = scratch.path("My Story.txt");
    fs::write(&file, story(400)).unwrap();
    let task = &TaskContext::detached();
    let hold_out = Some(HoldOut::default());
    let added = core
        .import_dataset(&project, &file, hold_out, task)
        .unwrap();
    let Some(HeldOut::Parts(parts)) = &added.held_out else {
        panic!("no parts: {added:?}");
    };
    assert_eq!(parts.unit, SplitUnit::Lines(4));
    assert_eq!((parts.train.entries, parts.validation.entries), (360, 40));
    let states = ["train", "validation"].map(|part| (part.to_owned(), SplitIntegrity::Verified));
    assert_eq!(added.dataset.splits, states);
    // The list reads the files again and finds the same.
    assert_eq!(listed(&core, &project, "my_story"), Some(added.dataset));
    let shown = core
        .preview_dataset(&project, "my_story", "validation", 100)
        .unwrap();
    assert_eq!(shown.total, Some(40));
}

#[test]
fn a_file_too_short_to_divide_is_taken_in_whole() {
    let scratch = Scratch::new("hold-out-short");
    let (core, project) = lab(&scratch);
    let file = scratch.path("short.txt");
    fs::write(&file, "one\ntwo\n").unwrap();
    let task = &TaskContext::detached();
    let hold_out = HoldOut::default();
    let added = core
        .import_dataset(&project, &file, Some(hold_out), task)
        .unwrap();
    assert_eq!(added.held_out, Some(HeldOut::TooFew { units: 1 }));
    assert_eq!(added.dataset.manifest.splits.len(), 1);
    // Asked for later, it is refused, and no second dataset is made.
    let failure = core
        .hold_out_part(&project, "short", "short_parts", hold_out, task)
        .unwrap_err();
    assert_eq!(failure.code, "EL-DATA-040", "{failure}");
    assert_eq!(listed(&core, &project, "short_parts"), None);
}

#[test]
fn a_part_of_pairs_is_held_back_in_a_new_dataset() {
    let scratch = Scratch::new("hold-out-pairs");
    let (core, project) = lab(&scratch);
    let file = scratch.path("taste.jsonl");
    let pairs: String = (0..40)
        .map(|index| {
            format!(
                "{{\"prompt\":\"question {index}\",\"chosen\":\"good\",\"rejected\":\"bad\"}}\n"
            )
        })
        .collect();
    fs::write(&file, pairs).unwrap();
    let task = &TaskContext::detached();
    let whole = core.import_dataset(&project, &file, None, task).unwrap();
    assert_eq!(whole.held_out, None);
    let made = core
        .hold_out_part(&project, "taste", "taste_parts", HoldOut::default(), task)
        .unwrap();
    assert!(matches!(made.held_out, Some(HeldOut::Parts(_))));
    let info = core
        .describe_preferences(&project, "taste_parts", task)
        .unwrap();
    assert_eq!(info.split("train").unwrap().pairs, 36);
    assert_eq!(info.split("validation").unwrap().pairs, 4);
    assert_eq!(listed(&core, &project, "taste"), Some(whole.dataset));
}

/// Cancelled while the parts are written, an import either was done or left no dataset and
/// nothing else.
#[test]
fn an_import_that_is_cancelled_while_it_divides_leaves_nothing_or_was_done() {
    let scratch = Scratch::new("hold-out-cancel");
    let (core, project) = lab(&scratch);
    let file = scratch.path("story.txt");
    // Long enough that each reading looks for a cancel several times.
    fs::write(&file, story(150_000)).unwrap();
    let task = TaskContext::detached();
    let hold_out = Some(HoldOut::default());
    let answer = thread::scope(|scope| {
        let import = scope.spawn(|| core.import_dataset(&project, &file, hold_out, &task));
        // The journal is made right before the parts are written.
        let journal = scratch.path("lab/data/.story.journal");
        while !journal.exists() && !import.is_finished() {
            thread::yield_now();
        }
        task.cancel();
        import.join().unwrap()
    });
    let listed = listed(&core, &project, "story");
    match answer {
        Ok(added) => assert_eq!(listed, Some(added.dataset)),
        Err(failure) => {
            assert_eq!(failure.code, "EL-DATA-003", "{failure:?}");
            assert_eq!(listed, None);
            assert!(!scratch.path("lab/data/story").exists());
            assert!(!scratch.path("lab/data/.story.journal").exists());
        }
    }
}

#[test]
fn a_call_that_was_cancelled_before_reads_and_writes_nothing() {
    let scratch = Scratch::new("hold-out-cancelled");
    let (core, project) = lab(&scratch);
    let file = scratch.path("story.txt");
    fs::write(&file, story(40)).unwrap();
    let task = &TaskContext::detached();
    task.cancel();
    let hold_out = HoldOut::default();
    let failures = [
        core.import_dataset(&project, &file, Some(hold_out), task),
        core.hold_out_part(&project, "tiny", "tiny_parts", hold_out, task),
    ];
    for failure in failures {
        assert_eq!(failure.unwrap_err().code, WbError::Cancelled.code());
    }
    assert_eq!(listed(&core, &project, "story"), None);
    assert_eq!(listed(&core, &project, "tiny_parts"), None);
}
