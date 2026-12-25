//! Exporting a run through the gateway of the window, with the real core and its worker: the
//! folder holds a model that reads back, and a refusal names no private folder.
//!
//! The worker is the program of this build; `cargo test --workspace` builds it.

mod common;

use common::{Scratch, follow, live, new_project_from};
use easylabs_live::LiveCore;
use easylabs_weights::ExportedModel;
use easylabs_workbench::{
    Core, ExportChoice, ExportNaming, JobEnd, ProjectInfo, RunId, TaskContext, WbError,
};
use std::{fs, path::Path};

/// The steps of the run; it saves a checkpoint after every second one.
const STEPS: u64 = 4;

/// A project from the template `tiny-mlp` with one finished run.
fn finished_run(core: &LiveCore, folder: &Path) -> (ProjectInfo, RunId) {
    let project = new_project_from(core, folder, "tiny-mlp");
    let mut recipe = core.load_recipe(&project, "recipes/default.json").unwrap();
    recipe.steps = STEPS;
    recipe.checkpoint_every = 2;
    let ticket = core.start_run(&project, &recipe, false).unwrap();
    let (events, end) = follow(&ticket.feed, |_| {});
    assert_eq!(end, JobEnd::Finished, "{events:?}");
    (project, ticket.run)
}

#[test]
fn a_finished_run_is_exported_and_reads_back() {
    let scratch = Scratch::new("export-run");
    let core = live(&scratch.path("home"));
    let (project, run) = finished_run(&core, &scratch.path("lab"));
    let task = TaskContext::detached();

    let target = scratch.path("my-model");
    let info = core
        .export_run(&project, &run, &target, &ExportChoice::default(), &task)
        .unwrap();
    assert_eq!(info.folder_name(), "my-model");
    assert!(info.folder.is_absolute());
    assert_eq!((info.step, info.finished), (STEPS, true));
    assert_eq!(info.naming, ExportNaming::Easylabs);
    // Every file that is there is named, with its size.
    let mut there: Vec<(String, u64)> = fs::read_dir(&target)
        .unwrap()
        .map(|entry| {
            let entry = entry.unwrap();
            let name = entry.file_name().to_string_lossy().into_owned();
            (name, entry.metadata().unwrap().len())
        })
        .collect();
    let mut named: Vec<(String, u64)> = info
        .files
        .iter()
        .map(|file| (file.name.clone(), file.bytes))
        .collect();
    there.sort();
    named.sort();
    assert_eq!(named, there);
    // It checks the size and the checksum of every file.
    let model = ExportedModel::open(&target, &project.limits).unwrap();
    assert_eq!(model.description().training.step, STEPS);
    assert_eq!(
        model.description().exported_utc,
        None,
        "no time unless asked"
    );

    // An earlier checkpoint, with the time.
    let early = scratch.path("early");
    let choice = ExportChoice {
        step: Some(2),
        record_time: true,
    };
    let info = core
        .export_run(&project, &run, &early, &choice, &task)
        .unwrap();
    assert_eq!((info.step, info.finished), (2, false));
    let model = ExportedModel::open(&early, &project.limits).unwrap();
    assert!(model.description().exported_utc.is_some());
}

#[test]
fn a_refused_export_writes_nothing_and_names_no_private_folder() {
    let scratch = Scratch::new("export-refused");
    let private = scratch.path("PASSWORT-7f3a");
    fs::create_dir_all(&private).unwrap();
    let core = live(&scratch.path("home"));
    let (project, run) = finished_run(&core, &private.join("lab"));
    let task = TaskContext::detached();
    let full = private.join("full");
    fs::create_dir_all(&full).unwrap();
    fs::write(full.join("notes.txt"), b"mine").unwrap();

    for (target, code) in [
        (private.join("lab").join("model"), "EL-WEIGHTS-033"),
        (full.clone(), "EL-WEIGHTS-030"),
        (private.join("missing").join("model"), "EL-WEIGHTS-035"),
    ] {
        let failure = core
            .export_run(&project, &run, &target, &ExportChoice::default(), &task)
            .unwrap_err();
        assert_eq!(failure.code, code, "{}", failure.message);
        assert!(
            !failure.message.contains("PASSWORT"),
            "names a private folder: {}",
            failure.message
        );
    }
    assert!(!private.join("lab").join("model").exists());
    assert_eq!(fs::read(full.join("notes.txt")).unwrap(), b"mine");
    assert_eq!(fs::read_dir(&full).unwrap().count(), 1);
}

#[test]
fn a_cancelled_export_writes_nothing() {
    let scratch = Scratch::new("export-cancelled");
    let core = live(&scratch.path("home"));
    let (project, run) = finished_run(&core, &scratch.path("lab"));
    let task = TaskContext::detached();
    task.cancel();
    let target = scratch.path("model");
    let failure = core
        .export_run(&project, &run, &target, &ExportChoice::default(), &task)
        .unwrap_err();
    assert_eq!(failure.code, WbError::Cancelled.code());
    assert!(!target.exists());
}
