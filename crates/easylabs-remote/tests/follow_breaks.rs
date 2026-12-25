//! What a follow does when it loses sight of a run that goes on: it tries again and then
//! gives up, and in neither case is the run asked to stop. Nor is it when this computer fails,
//! which ends the follow at once. Only an error that says something about the run itself stops
//! it.

mod common;

use common::{
    RUN_DIR, TempDir, plan,
    scripted::{Scripted, follow_frames, line, sha256},
    ssh::Lab,
};
use easylabs_ir::{Event, RunStatus};
use easylabs_remote::{
    Cancel, RemoteError, RunObserver, RunPhase, RunPlan, follow_run, run_remote,
};
use serde_json::json;
use std::io::ErrorKind;

struct Quiet;

impl RunObserver for Quiet {}

/// A run with one checkpoint, finished.
fn a_run() -> Scripted {
    let bytes = b"weights".to_vec();
    let checkpoint = "checkpoints/step4.safetensors";
    let events = [
        Event::Started {
            schema_version: easylabs_ir::SCHEMA_VERSION,
            run_id: "run-1".to_owned(),
            step: 0,
            device: "cpu".to_owned(),
            inputs_sha256: None,
        },
        Event::Checkpoint {
            step: 4,
            file: checkpoint.to_owned(),
            sha256: sha256(&bytes),
        },
        Event::Finished { step: 4, loss: 0.5 },
    ]
    .map(|event| line(&event));
    let mut runtime = Scripted::new(common::limits());
    runtime.follow = follow_frames(&events, "final");
    runtime
        .files
        .insert(format!("{RUN_DIR}/{checkpoint}"), bytes);
    runtime
}

/// The ways to lose sight of a run.
fn breaks() -> Vec<RemoteError> {
    vec![
        RemoteError::Disconnected { reason: "reset" },
        RemoteError::KernelGone,
        RemoteError::HostKeyUnknown,
        RemoteError::HostKeyChanged,
        RemoteError::PasswordRequired,
        RemoteError::InvalidTarget {
            field: "key_file",
            reason: "no such file",
        },
        RemoteError::SshClientUnavailable { kind: None },
    ]
}

/// A machine that is reinstalled, or whose list of keys is being changed, refuses the login
/// for a while. The run on it goes on.
#[test]
fn a_follow_that_is_not_let_in_again_tries_on_and_never_stops_the_run() {
    for error in breaks() {
        // For a while.
        let dir = TempDir::new("follow-refused");
        let mut runtime = a_run();
        runtime.follow_errors = [error.clone(), error.clone()].into();
        let machine = runtime.machine.clone();
        let outcome = follow_run(
            &mut runtime,
            &machine,
            &plan(&dir),
            &mut Quiet,
            &Cancel::new(),
        )
        .expect("the machine lets the follow in again");
        assert_eq!(outcome.status, RunStatus::Finished, "{error}");
        assert_eq!(outcome.reconnects, 2, "{error}");
        assert_eq!(runtime.cancels, 0, "{error}: the run was asked to stop");
        // For good.
        let dir = TempDir::new("follow-refused-for-good");
        let mut runtime = a_run();
        runtime.follow_errors = std::iter::repeat_n(error.clone(), 100).collect();
        let gave_up = follow_run(
            &mut runtime,
            &machine,
            &plan(&dir),
            &mut Quiet,
            &Cancel::new(),
        )
        .expect_err("nobody lets the follow in");
        let RemoteError::GaveUp { reconnects, last } = &gave_up else {
            panic!("{error}: {gave_up:?}");
        };
        assert_eq!((*reconnects, &**last), (4, &error));
        assert_eq!(runtime.cancels, 0, "{error}: the run was asked to stop");
    }
}

/// A checkpoint is the largest thing that is fetched during a run, so a bad connection hits
/// it first.
#[test]
fn a_checkpoint_whose_download_broke_off_is_fetched_again_and_never_stops_the_run() {
    let mut errors = breaks();
    errors.extend(
        [
            "the download broke off more often than allowed",
            "the download stopped without progress as often as the retry policy allows",
        ]
        .map(|reason| RemoteError::Transfer { reason }),
    );
    for error in errors {
        let dir = TempDir::new("checkpoint-breaks");
        let mut runtime = a_run();
        runtime.download_errors = [error.clone(), error.clone()].into();
        let machine = runtime.machine.clone();
        let outcome = follow_run(
            &mut runtime,
            &machine,
            &plan(&dir),
            &mut Quiet,
            &Cancel::new(),
        )
        .expect("the third download works");
        assert_eq!(outcome.status, RunStatus::Finished, "{error}");
        assert_eq!(outcome.checkpoints.len(), 1, "{error}");
        assert_eq!(runtime.downloads.len(), 3, "{error}");
        assert_eq!(runtime.cancels, 0, "{error}: the run was asked to stop");
        // For good: the follow gives up, the run goes on.
        let dir = TempDir::new("checkpoint-breaks-for-good");
        let mut runtime = a_run();
        runtime.download_errors = std::iter::repeat_n(error.clone(), 100).collect();
        let gave_up = follow_run(
            &mut runtime,
            &machine,
            &plan(&dir),
            &mut Quiet,
            &Cancel::new(),
        )
        .expect_err("no download works");
        assert!(
            matches!(gave_up, RemoteError::GaveUp { .. }),
            "{error}: {gave_up:?}"
        );
        assert_eq!(runtime.cancels, 0, "{error}: the run was asked to stop");
    }
}

/// The partial copy of a checkpoint cannot be written here, for a reason of the kind `kind`.
fn fails_here(kind: ErrorKind) -> RemoteError {
    RemoteError::LocalFile {
        reason: "the partial copy of the fetched file could not be written",
        kind: Some(kind),
    }
}

/// Follows `runtime` once by `plan` without a cancel, and returns the error it ends with.
fn failed_follow(runtime: &mut Scripted, plan: &RunPlan) -> RemoteError {
    let machine = runtime.machine.clone();
    follow_run(runtime, &machine, plan, &mut Quiet, &Cancel::new()).expect_err("a failure")
}

/// The disk here is full, or nobody may write to the folder. That says nothing about the run: it
/// goes on, and the next follow takes up where this one ended.
#[test]
fn a_failure_on_this_computer_ends_the_follow_and_never_stops_the_run() {
    for kind in [ErrorKind::StorageFull, ErrorKind::PermissionDenied] {
        let dir = TempDir::new("follow-fails-here");
        let plan = plan(&dir);
        let mut runtime = a_run();
        runtime.download_errors = [fails_here(kind)].into();
        assert_eq!(failed_follow(&mut runtime, &plan), fails_here(kind));
        assert_eq!(runtime.cancels, 0, "{kind}: the run was asked to stop");
        let machine = runtime.machine.clone();
        let outcome = follow_run(&mut runtime, &machine, &plan, &mut Quiet, &Cancel::new())
            .expect("this computer works again");
        assert_eq!(outcome.status, RunStatus::Finished, "{kind}");
        assert_eq!(outcome.checkpoints.len(), 1, "{kind}");
    }
    // The copy of the events cannot be used at all.
    let dir = TempDir::new("follow-no-events-here");
    let mut plan = plan(&dir);
    plan.local_events = dir.file("occupied", b"x").join("events.jsonl");
    let mut runtime = a_run();
    let error = failed_follow(&mut runtime, &plan);
    assert_eq!(error.code(), "EL-REMOTE-033", "{error:?}");
    assert_eq!(runtime.cancels, 0, "the run was asked to stop");
}

/// Whoever asked the run to stop gets it stopped, also if this computer then fails.
#[test]
fn a_run_that_was_asked_to_stop_stops_although_this_computer_fails() {
    let dir = TempDir::new("follow-stop-fails-here");
    let mut runtime = a_run();
    runtime.download_errors = [fails_here(ErrorKind::StorageFull)].into();
    let machine = runtime.machine.clone();
    let cancel = Cancel::new();
    cancel.cancel();
    let error = follow_run(&mut runtime, &machine, &plan(&dir), &mut Quiet, &cancel)
        .expect_err("this computer failed");
    assert!(matches!(error, RemoteError::RunStopped { .. }), "{error:?}");
}

/// A checkpoint is refused by its size alone, before its first byte. If any file of the run may be
/// that large, only the room here is too small. If none may, the machine cannot be trusted.
#[test]
fn a_checkpoint_there_is_no_room_for_here_does_not_stop_the_run() {
    let follow = |max_file_bytes: u64| {
        let dir = TempDir::new("follow-no-room");
        let mut plan = plan(&dir);
        plan.max_file_bytes = max_file_bytes;
        let mut runtime = a_run();
        runtime.download_errors = [RemoteError::Transfer {
            reason: "the file on the machine is larger than a file of this run can be, or than \
                     the free space of this computer",
        }]
        .into();
        (failed_follow(&mut runtime, &plan), runtime.cancels)
    };
    let (error, cancels) = follow(u64::MAX);
    assert_eq!(error.code(), "EL-REMOTE-033", "{error:?}");
    assert_eq!(cancels, 0, "the run was asked to stop");
    let (error, cancels) = follow(1);
    assert!(matches!(error, RemoteError::RunStopped { .. }), "{error:?}");
    assert!(cancels > 0);
}

/// An error that is no break still stops the run: a machine that hands out another file than
/// the event names cannot be trusted to go on.
#[test]
fn a_damaged_checkpoint_still_stops_the_run() {
    let dir = TempDir::new("checkpoint-damaged");
    let mut runtime = a_run();
    runtime.download_errors = [RemoteError::ChecksumMismatch].into();
    let machine = runtime.machine.clone();
    let error = follow_run(
        &mut runtime,
        &machine,
        &plan(&dir),
        &mut Quiet,
        &Cancel::new(),
    )
    .expect_err("damaged");
    assert!(matches!(error, RemoteError::RunStopped { .. }), "{error:?}");
    assert!(runtime.cancels > 0);
}

/// Refuses the login from the first broken connection on, for one attempt.
struct Door<'a> {
    lab: &'a Lab,
    reconnects: u32,
}

impl RunObserver for Door<'_> {
    fn phase(&mut self, phase: &RunPhase) {
        if matches!(phase, RunPhase::Reconnecting { .. }) {
            self.reconnects += 1;
            let auth = if self.reconnects == 1 { "rejected" } else { "" };
            self.lab.set(json!({"auth": auth, "follow_cut_after": 2}));
        }
    }
}

/// The same with the client: the connection breaks, the next login is refused, the one
/// after it works.
#[test]
fn a_login_refused_once_during_a_run_does_not_stop_it() {
    let lab = Lab::with(
        "follow-login",
        json!({"counts": {"follow_cut": 1}, "follow_cut_after": 2}),
    );
    let mut runtime = lab.runtime();
    let machine = runtime.machine_id().clone();
    let dir = TempDir::new("follow-login-local");
    let mut door = Door {
        lab: &lab,
        reconnects: 0,
    };
    let outcome = run_remote(
        &mut runtime,
        &machine,
        &plan(&dir),
        &mut door,
        &Cancel::new(),
    )
    .expect("the run goes on");
    assert_eq!(outcome.status, RunStatus::Finished);
    assert_eq!(outcome.reconnects, 2);
    assert!(!lab.file(&format!("{RUN_DIR}/cancel")).exists());
    assert_eq!(lab.violations(), "");
}
