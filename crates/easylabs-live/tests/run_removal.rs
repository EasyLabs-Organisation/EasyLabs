//! A run is removed through the window's side of the core: everything it holds goes and nothing
//! else, the window hears what keeps it, and opening the project clears away what a removal left
//! that was ended in between.

mod common;

use common::{Scratch, follow, live, new_project};
use easylabs_core::RunOptions;
use easylabs_live::LiveCore;
use easylabs_workbench::{Core, ProjectInfo, RunId, RunUse, TaskContext, WbError};
use std::{fs, path::Path};

/// The folder of the run `name` of `project` with `files`, each of ten bytes.
fn make(project: &ProjectInfo, name: &str, files: &[&str]) -> RunId {
    let folder = project.folder.join("runs").join(name);
    fs::create_dir_all(&folder).unwrap();
    for file in files {
        fs::write(folder.join(file), b"ten bytes.").unwrap();
    }
    RunId::new(name)
}

/// The names in `folder`, sorted.
fn names_in(folder: &Path) -> Vec<String> {
    let entries = fs::read_dir(folder).unwrap();
    let names = entries.map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned());
    let mut names: Vec<String> = names.collect();
    names.sort();
    names
}

/// A run of `project` that stopped after three steps and that no job holds any more.
fn stopped_run(core: &LiveCore, project: &ProjectInfo) -> RunId {
    let opened = core.core().open_project(&project.folder).unwrap();
    let recipe = core
        .core()
        .load_recipe(&opened, "recipes/default.json")
        .unwrap();
    let options = RunOptions {
        stop_after: Some(3),
        ..RunOptions::default()
    };
    let ticket = core.start_run_with(project, &recipe, options).unwrap();
    follow(&ticket.feed, |_| {});
    let folder = project.folder.join("runs").join(ticket.run.as_str());
    let lock = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(folder.join("run.lock"))
        .unwrap();
    // The job says that it ended a moment before it lets go of the run.
    lock.lock().unwrap();
    lock.unlock().unwrap();
    ticket.run
}

#[test]
fn a_run_goes_with_everything_it_holds_and_the_project_stays() {
    let scratch = Scratch::new("run-removed");
    let core = live(&scratch.path("home"));
    let project = new_project(&core, &scratch.path("lab"));
    let task = &TaskContext::detached();
    let (first, second) = (stopped_run(&core, &project), stopped_run(&core, &project));
    let before = core.open_project(&project.folder).unwrap();

    let both = [first.clone(), second.clone()];
    let used = core.run_use(&project, &both, task).unwrap();
    let one = core.run_use(&project, &both[..1], task).unwrap();
    assert!(one.bytes > 0 && used.bytes > one.bytes, "{used:?} {one:?}");
    assert_eq!(RunUse { bytes: 0, ..used }, RunUse::default());

    let removal = core.remove_run(&project, &first, task).unwrap();
    assert_eq!((removal.bytes, removal.left), (one.bytes, Vec::new()));
    let left = core.runs(&project).unwrap();
    assert!(left.iter().map(|run| &run.run).eq([&second]), "{left:?}");
    assert_eq!(names_in(&project.folder.join("runs")), [second.as_str()]);
    assert_eq!(core.open_project(&project.folder).unwrap(), before);

    let gone = core.remove_run(&project, &first, task).unwrap_err();
    assert_eq!(gone.code, "EL-CORE-006", "{gone:?}");
}

#[test]
fn what_keeps_a_run_is_named_inside_the_project_and_nothing_goes() {
    let scratch = Scratch::new("run-kept");
    let core = live(&scratch.path("home"));
    let project = new_project(&core, &scratch.path("lab"));
    let task = &TaskContext::detached();
    let run = make(&project, "run-1", &["manifest.json", "notes.txt"]);
    for refused in [
        core.run_use(&project, std::slice::from_ref(&run), task)
            .unwrap_err(),
        core.remove_run(&project, &run, task).unwrap_err(),
    ] {
        assert_eq!(refused.code, "EL-CORE-193", "{refused:?}");
        assert!(
            refused.message.contains("\"runs/run-1/notes.txt\""),
            "{refused:?}"
        );
    }
    let folder = project.folder.join("runs/run-1");
    assert_eq!(names_in(&folder), ["manifest.json", "notes.txt"]);
}

/// Nobody decides whether a run goes by the half of an answer.
#[test]
fn a_look_that_was_cancelled_answers_nothing() {
    let scratch = Scratch::new("run-look-cancelled");
    let core = live(&scratch.path("home"));
    let project = new_project(&core, &scratch.path("lab"));
    let run = make(&project, "run-1", &["manifest.json"]);
    let task = TaskContext::detached();
    task.cancel();
    let runs = std::slice::from_ref(&run);
    let refused = core.run_use(&project, runs, &task).unwrap_err();
    assert_eq!(refused.code, WbError::Cancelled.code(), "{refused:?}");
    let refused = core.remove_run(&project, &run, &task).unwrap_err();
    assert_eq!(refused.code, WbError::Cancelled.code(), "{refused:?}");
    assert!(project.folder.join("runs/run-1/manifest.json").is_file());
}

#[test]
fn opening_a_project_clears_away_what_a_removal_left() {
    let scratch = Scratch::new("run-rest");
    let core = live(&scratch.path("home"));
    let project = new_project(&core, &scratch.path("lab"));
    make(&project, "run-2", &["manifest.json"]);
    make(&project, ".removed-1-run-1", &["events.jsonl", "run.lock"]);
    make(&project, ".removed-2-run-1", &["notes.txt"]);
    let runs = project.folder.join("runs");
    let all = [".removed-1-run-1", ".removed-2-run-1", "run-2"];

    // Somebody who has not approved the folder changes nothing in it.
    let other = live(&scratch.path("other home"));
    let shown = other.open_project(&project.folder).unwrap();
    assert!(shown.profile.profile().is_none(), "{shown:?}");
    assert_eq!(names_in(&runs), all);

    // What somebody put into a rest stays, and keeps nobody from opening the project.
    core.open_project(&project.folder).unwrap();
    assert_eq!(names_in(&runs), all[1..]);
    assert_eq!(names_in(&runs.join(all[1])), ["notes.txt"]);
}
