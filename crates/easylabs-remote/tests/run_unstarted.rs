//! A run that never started leaves nothing on the machine: what was sent for it is removed
//! again, or the error says that it stays; and a run that was cancelled before it began cannot
//! begin later.

mod common;

use common::{RUN_DIR, RUN_FOLDER, TempDir, plan, remote, scripted::Scripted, ssh::Lab};
use easylabs_remote::{
    Cancel, RemoteError, RunObserver, RunPhase, RunPlan, SshRuntime, cancel_run, prepare_run,
    remove_run, run_remote, start_run,
};
use serde_json::json;

/// Gives the cancel when the second file is about to be sent: the first is there already.
struct CancelsTheUpload(Cancel);

impl RunObserver for CancelsTheUpload {
    fn phase(&mut self, phase: &RunPhase) {
        if matches!(phase, RunPhase::Uploading { index: 1 }) {
            self.0.cancel();
        }
    }
}

/// Takes the folder of the run away when the second file is about to be sent, as if its disk
/// went, and gives the cancel.
struct LosesTheFolder<'a> {
    lab: &'a Lab,
    cancel: Cancel,
}

impl RunObserver for LosesTheFolder<'_> {
    fn phase(&mut self, phase: &RunPhase) {
        if matches!(phase, RunPhase::Uploading { index: 1 }) {
            std::fs::remove_dir_all(self.lab.file(RUN_FOLDER)).expect("the folder of the run");
            self.cancel.cancel();
        }
    }
}

struct Quiet;

impl RunObserver for Quiet {}

fn run(lab: &Lab, plan: &RunPlan, observer: &mut dyn RunObserver, cancel: &Cancel) -> RemoteError {
    let mut runtime: SshRuntime = lab.runtime();
    let machine = runtime.machine_id().clone();
    run_remote(&mut runtime, &machine, plan, observer, cancel).expect_err("the run never started")
}

/// The commands that reached the machine, each as the line its shell got.
fn lines(lab: &Lab) -> Vec<String> {
    lab.calls()
        .into_iter()
        .filter_map(|args| args.last().cloned())
        .collect()
}

#[test]
fn a_run_cancelled_during_the_upload_leaves_nothing_on_the_machine() {
    let lab = Lab::new("unstarted-cancel");
    let dir = TempDir::new("unstarted-cancel-local");
    let cancel = Cancel::new();
    let error = run(
        &lab,
        &plan(&dir),
        &mut CancelsTheUpload(cancel.clone()),
        &cancel,
    );
    assert_eq!(error, RemoteError::Cancelled);
    assert!(
        lines(&lab).iter().any(|line| line.contains("easylabs-put")),
        "a file was sent before the cancel"
    );
    assert!(
        !lab.file(RUN_FOLDER).exists(),
        "the folder of the run stays"
    );
    assert_eq!(lab.violations(), "");
}

#[test]
fn files_that_cannot_be_removed_are_named_in_the_error() {
    let dir = TempDir::new("unstarted-left");
    let cancel = Cancel::new();
    let mut runtime = Scripted::new(common::limits());
    runtime.remove_fails = true;
    let machine = runtime.machine.clone();
    let mut observer = CancelsTheUpload(cancel.clone());
    // The runtime of the test does not look at the cancel while it sends; the start does.
    let error = run_remote(&mut runtime, &machine, &plan(&dir), &mut observer, &cancel)
        .expect_err("cancelled");
    assert_eq!(error.code(), "EL-REMOTE-059", "{error:?}");
    assert!(error.is_cancelled(), "{error:?}");
    assert!(error.to_string().contains("may still lie"), "{error}");
}

/// A folder that is not found was not removed: it may lie on a disk that is missing, with what was
/// sent in it.
#[test]
fn a_folder_that_is_missing_does_not_count_as_removed() {
    let lab = Lab::new("unstarted-gone");
    let dir = TempDir::new("unstarted-gone-local");
    let cancel = Cancel::new();
    let mut observer = LosesTheFolder {
        lab: &lab,
        cancel: cancel.clone(),
    };
    let plan = plan(&dir);
    let error = run(&lab, &plan, &mut observer, &cancel);
    assert_eq!(error.code(), "EL-REMOTE-059", "{error:?}");
    assert!(error.is_cancelled(), "{error:?}");
    let mut runtime = lab.runtime();
    let machine = runtime.machine_id().clone();
    let error = remove_run(&mut runtime, &machine, &plan, &Cancel::new())
        .expect_err("there is nothing to remove");
    assert_eq!(error, RemoteError::RemoteFileMissing);
    assert_eq!(lab.violations(), "");
}

/// The removal is the last thing that happens to a run on a machine. A connection that breaks
/// just then takes only the answer with it: were it not asked again, the run would count as one
/// with files there for good, since nobody can find the folder any more.
#[test]
fn a_connection_that_breaks_during_the_removal_leaves_no_doubt_about_the_files() {
    let dir = TempDir::new("unstarted-removal-cut");
    let plan = plan(&dir);
    let lost = || RemoteError::Disconnected {
        reason: "the machine did not answer",
    };
    let removals = |runtime: &Scripted| {
        let programs = runtime.programs.iter();
        programs.filter(|words| words[0] == "rm").count()
    };
    let mut runtime = Scripted::new(common::limits());
    let machine = runtime.machine.clone();
    runtime.remove_errors.push_back(lost());
    remove_run(&mut runtime, &machine, &plan, &Cancel::new()).expect("removed");
    assert_eq!(removals(&runtime), 2);

    // A machine that does not come back is not asked without end.
    let mut runtime = Scripted::new(common::limits());
    runtime.remove_fails = true;
    let error = remove_run(&mut runtime, &machine, &plan, &Cancel::new()).expect_err("no answer");
    assert_eq!(error, lost());
    assert_eq!(removals(&runtime), 3);
}

#[test]
fn the_folder_of_a_run_is_made_for_the_account_alone_before_anything_is_sent() {
    let lab = Lab::new("unstarted-folder");
    let dir = TempDir::new("unstarted-folder-local");
    let mut runtime = lab.runtime();
    let machine = runtime.machine_id().clone();
    let plan = plan(&dir);
    prepare_run(&mut runtime, &machine, &plan, &mut Quiet, &Cancel::new()).expect("prepared");
    let lines = lines(&lab);
    let made = format!("'mkdir' '-p' '-m' '700' '--' '{RUN_FOLDER}'");
    let folder = lines.iter().position(|line| *line == made);
    let first_file = lines.iter().position(|line| line.contains("easylabs-put"));
    assert!(folder.is_some() && folder < first_file, "{lines:?}");
    assert!(lab.file(common::WORKER).is_file());

    remove_run(&mut runtime, &machine, &plan, &Cancel::new()).expect("removed");
    assert!(!lab.file(RUN_FOLDER).exists());
    assert_eq!(lab.violations(), "");
}

#[test]
fn a_file_outside_the_folder_of_the_run_is_refused_before_anything_is_sent() {
    let lab = Lab::new("unstarted-outside");
    let dir = TempDir::new("unstarted-outside-local");
    // The worker of the plan lies beside the run folder; a folder directly below / could be
    // one of the system.
    for folder in [RUN_DIR, "/content"] {
        let mut plan = plan(&dir);
        plan.folder = remote(folder);
        let error = run(&lab, &plan, &mut Quiet, &Cancel::new());
        assert_eq!(error.code(), "EL-REMOTE-034", "{folder}: {error}");
        let mut runtime = lab.runtime();
        let machine = runtime.machine_id().clone();
        let error = remove_run(&mut runtime, &machine, &plan, &Cancel::new())
            .expect_err("nothing is removed either");
        assert_eq!(error.code(), "EL-REMOTE-034", "{folder}: {error}");
    }
    assert!(lab.calls().is_empty(), "{:?}", lab.calls());
}

/// The connection breaks while the run is started, before the worker does anything: the run
/// is asked to stop, nothing runs, and what was sent goes.
#[test]
fn a_start_that_never_reached_the_worker_is_stopped_for_good_and_leaves_nothing() {
    let lab = Lab::with("unstarted-cut", json!({"counts": {"start_cut": 1}}));
    let dir = TempDir::new("unstarted-cut-local");
    let error = run(&lab, &plan(&dir), &mut Quiet, &Cancel::new());
    let RemoteError::RunStopped { cause } = &error else {
        panic!("{error:?}");
    };
    assert_eq!(cause.code(), "EL-REMOTE-020", "{cause:?}");
    assert!(
        !lab.file(RUN_FOLDER).exists(),
        "the folder of the run stays"
    );
    assert_eq!(lab.violations(), "");
}

/// The worker answers `not-running` to a cancel that comes before the start, and that answer
/// has to stay true: the start that comes after it is refused.
#[test]
fn a_run_cancelled_before_it_began_cannot_begin_later() {
    let lab = Lab::new("unstarted-late");
    let dir = TempDir::new("unstarted-late-local");
    let mut runtime = lab.runtime();
    let machine = runtime.machine_id().clone();
    let plan = plan(&dir);
    let cancel = Cancel::new();
    prepare_run(&mut runtime, &machine, &plan, &mut Quiet, &cancel).expect("prepared");
    assert!(!cancel_run(&mut runtime, &machine, &plan, &mut Quiet, &cancel).expect("an answer"));
    let error = start_run(&mut runtime, &machine, &plan, &mut Quiet, &cancel)
        .expect_err("the start comes too late");
    assert!(matches!(error, RemoteError::Worker { .. }), "{error:?}");
    assert!(
        !lab.file(&format!("{RUN_DIR}/events.jsonl")).exists(),
        "nothing ran"
    );
}
