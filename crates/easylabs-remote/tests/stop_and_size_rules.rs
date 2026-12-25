//! A stop counts only once the worker says the run is gone, and one that comes after the end of
//! the run changes nothing; a login shell that is not a POSIX shell (PowerShell, `cmd.exe`) is
//! refused before any command; one size limit holds for every way a file moves.

mod common;

use common::{
    TempDir, plan,
    scripted::{Scripted, follow_frames, line},
    ssh::{Lab, WORK_DIR},
};
use easylabs_ir::{Event, RunStatus};
use easylabs_remote::{
    Cancel, Flow, Lane, RemoteCommand, RemoteError, RemotePath, RemoteRuntime, RunObserver,
    follow_run,
};
use serde_json::json;

struct Quiet;

impl RunObserver for Quiet {}

/// A run that breaks off with a frame nobody knows, so that it has to be stopped.
fn broken_run(runtime: &mut Scripted) {
    let started = line(&Event::Started {
        schema_version: easylabs_ir::SCHEMA_VERSION,
        run_id: "run-1".to_owned(),
        step: 0,
        device: "cpu".to_owned(),
        inputs_sha256: None,
    });
    let mut frames = follow_frames(&[started], "gone");
    frames.insert(1, "@easylabs/1 unknown-frame".to_owned());
    runtime.follow = frames;
}

#[test]
fn a_stop_counts_only_once_the_worker_says_the_run_is_gone() {
    let dir = TempDir::new("stop-confirmed");
    let plan = plan(&dir);
    let mut runtime = Scripted::new(common::limits());
    broken_run(&mut runtime);
    runtime.stays_running = 3;
    let machine = runtime.machine.clone();
    let error =
        follow_run(&mut runtime, &machine, &plan, &mut Quiet, &Cancel::new()).expect_err("broken");
    assert!(matches!(error, RemoteError::RunStopped { .. }), "{error:?}");
    assert_eq!(
        runtime.cancels, 4,
        "asked until the worker said not-running"
    );
}

#[test]
fn a_stop_the_worker_never_confirms_is_reported_as_maybe_active() {
    let dir = TempDir::new("stop-unconfirmed");
    let plan = plan(&dir);
    let mut runtime = Scripted::new(common::limits());
    broken_run(&mut runtime);
    runtime.stays_running = u32::MAX;
    // Each answer takes a third of the grace on the clock of the runtime.
    runtime.cancel_takes = plan.cancel_grace / 3;
    let machine = runtime.machine.clone();
    let error =
        follow_run(&mut runtime, &machine, &plan, &mut Quiet, &Cancel::new()).expect_err("broken");
    let RemoteError::RunMayBeActive { stop, .. } = &error else {
        panic!("a stop was confirmed that the worker never confirmed: {error:?}");
    };
    assert!(
        matches!(
            **stop,
            RemoteError::TimedOut { .. } | RemoteError::Cancelled
        ),
        "{stop:?}"
    );
    assert!(runtime.cancels >= 2, "{}", runtime.cancels);
}

/// Stops the run when its last event arrives, as the core does with a run that failed before its
/// first step: the connection is still being closed then.
struct StopsAtTheEnd(Cancel);

impl RunObserver for StopsAtTheEnd {
    fn event(&mut self, event: &Event) {
        if event.is_final() {
            self.0.cancel();
        }
    }
}

/// The run is over and all of it is here, so whoever follows it may clear the machine. If the
/// follow ended as one that was broken off, the files would stay there for nothing.
#[test]
fn a_stop_that_comes_after_the_end_of_the_run_changes_nothing() {
    let failed = line(&Event::Failed {
        step: 0,
        code: "EL-WORKER-004".to_owned(),
        message: "the data cannot be used".to_owned(),
    });
    let dir = TempDir::new("stop-too-late");
    let mut runtime = Scripted::new(common::limits());
    runtime.follow = follow_frames(&[failed], "final");
    let machine = runtime.machine.clone();
    let cancel = Cancel::new();
    let mut observer = StopsAtTheEnd(cancel.clone());
    let outcome = follow_run(&mut runtime, &machine, &plan(&dir), &mut observer, &cancel)
        .expect("the run was over before it was to stop");
    assert!(cancel.is_cancelled());
    assert_eq!(outcome.status, RunStatus::Failed);
    assert_eq!(outcome.last_step, Some(0));
    assert_eq!(runtime.cancels, 0, "a run that is over was asked to stop");
}

fn command(program: &str) -> RemoteCommand {
    RemoteCommand {
        program: program.to_owned(),
        args: vec!["1".to_owned()],
        lane: Lane::Control,
    }
}

#[test]
fn a_login_shell_that_is_not_posix_is_refused_before_any_command() {
    for system in ["powershell", "windows"] {
        let lab = Lab::with("not-posix", json!({"system": system}));
        let mut runtime = lab.runtime();
        let machine = runtime.machine_id().clone();
        let cancel = Cancel::new();
        let local = lab.dir.file("data.bin", b"0123");
        let remote = RemotePath::new(&format!("{WORK_DIR}/data.bin")).expect("path");
        let errors = [
            runtime
                .execute(
                    &machine,
                    &command("count"),
                    &mut |_| Flow::Continue,
                    &cancel,
                )
                .map(|_| ()),
            runtime
                .upload(&machine, &local, &remote, &mut |_| {}, &cancel)
                .map(|_| ()),
            runtime
                .download(
                    &machine,
                    &remote,
                    &lab.dir.path().join("back.bin"),
                    None,
                    &mut |_| {},
                    &cancel,
                )
                .map(|_| ()),
            runtime.checksum(&machine, &remote, &cancel).map(|_| ()),
            runtime.sample_resources(&cancel).map(|_| ()),
            runtime.check_connection(&cancel).map(|_| ()),
        ];
        for error in errors {
            let error = error.expect_err("not a POSIX shell");
            assert_eq!(error.code(), "EL-REMOTE-107", "{system}: {error}");
        }
        // Only the check of the shell reached the machine, once per operation.
        let calls = lab.calls();
        assert_eq!(calls.len(), 6, "{calls:?}");
        for call in &calls {
            assert_eq!(call.last().map(String::as_str), Some("'uname' '-sm'"));
        }
        assert_eq!(lab.violations(), "");
    }
}

#[test]
fn one_size_limit_holds_for_every_way_a_file_moves() {
    let lab = Lab::new("one-limit");
    let mut limits = common::limits();
    limits.max_transfer_bytes = 1000;
    let mut runtime = lab.runtime_with(limits);
    assert!(lab.settings().max_transfer_bytes > 1000);
    let machine = runtime.machine_id().clone();
    let cancel = Cancel::new();
    // Fetching a file larger than the limit of every runtime.
    let from = RemotePath::new(&format!("{WORK_DIR}/big.bin")).expect("path");
    let file = lab.file(from.as_str());
    std::fs::create_dir_all(file.parent().expect("parent")).expect("folder");
    std::fs::write(&file, common::pattern(2000, 1)).expect("file");
    let to = lab.dir.path().join("big.bin");
    let error = runtime
        .download(&machine, &from, &to, None, &mut |_| {}, &cancel)
        .expect_err("too large");
    assert_eq!(error.code(), "EL-REMOTE-031", "{error}");
    // The error names the setting to change; its value is the caller's own.
    assert!(error.to_string().contains("max_transfer_bytes"), "{error}");
    assert!(!to.exists());
    // Sending one.
    let local = lab.dir.file("big-local.bin", &common::pattern(2000, 2));
    let to_remote = RemotePath::new(&format!("{WORK_DIR}/sent.bin")).expect("path");
    let error = runtime
        .upload(&machine, &local, &to_remote, &mut |_| {}, &cancel)
        .expect_err("too large");
    assert_eq!(error.code(), "EL-REMOTE-031", "{error}");
    assert!(!lab.file(to_remote.as_str()).exists());
    // At the limit, both ways work.
    let fits = lab.dir.file("fits.bin", &common::pattern(1000, 3));
    runtime
        .upload(&machine, &fits, &to_remote, &mut |_| {}, &cancel)
        .expect("fits");
    runtime
        .download(
            &machine,
            &to_remote,
            &lab.dir.path().join("fits-back.bin"),
            None,
            &mut |_| {},
            &cancel,
        )
        .expect("fits");
}
