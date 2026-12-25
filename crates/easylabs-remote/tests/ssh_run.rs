//! A whole run on an SSH machine against the test double of `ssh`: upload, start, follow,
//! checkpoints, broken connections, cancel, and the order in which things are saved.

mod common;

use common::{RUN_DIR, TempDir, plan, ssh::Lab};
use easylabs_ir::{Event, EventLog, RunStatus};
use easylabs_remote::{
    Cancel, RemoteError, RemoteLimits, ResourceSample, RunObserver, RunPhase, SshRuntime,
    follow_run, run_remote,
};
use serde_json::json;
use std::time::Duration;

#[derive(Default)]
struct Watcher {
    phases: Vec<RunPhase>,
    events: Vec<Event>,
    resources: Vec<ResourceSample>,
    cancel_after_steps: Option<(u64, Cancel)>,
    cancel_while_fetching: Option<Cancel>,
}

impl RunObserver for Watcher {
    fn phase(&mut self, phase: &RunPhase) {
        if matches!(phase, RunPhase::FetchingCheckpoint { .. })
            && let Some(cancel) = &self.cancel_while_fetching
        {
            cancel.cancel();
        }
        self.phases.push(phase.clone());
    }

    fn event(&mut self, event: &Event) {
        self.events.push(event.clone());
        if let (Some((after, cancel)), Event::Step { step, .. }) = (&self.cancel_after_steps, event)
            && step >= after
        {
            cancel.cancel();
        }
    }

    fn resources(&mut self, sample: &ResourceSample) {
        self.resources.push(sample.clone());
    }
}

fn remote_events(lab: &Lab) -> Vec<u8> {
    std::fs::read(lab.file(&format!("{RUN_DIR}/events.jsonl"))).expect("remote events")
}

fn assert_mirrored(lab: &Lab, dir: &TempDir, watcher: &Watcher) -> EventLog {
    let local = std::fs::read(dir.path().join("events.jsonl")).expect("local events");
    assert_eq!(
        String::from_utf8_lossy(&local),
        String::from_utf8_lossy(&remote_events(lab))
    );
    let log = EventLog::parse(&local).expect("event log");
    assert!(!log.torn_tail);
    assert_eq!(log.events, watcher.events, "every event once, in order");
    log
}

fn checkpoints(dir: &TempDir, log: &EventLog) -> usize {
    let mut count = 0;
    for event in &log.events {
        if let Event::Checkpoint { file, sha256, .. } = event {
            let bytes =
                std::fs::read(dir.path().join("checkpoints").join(file)).expect("checkpoint");
            let digest: String = sha2::Sha256::digest(&bytes)
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect();
            assert_eq!(&digest, sha256);
            count += 1;
        }
    }
    count
}

use sha2::Digest;

/// The `--from` numbers of the follow commands, in the order they were started.
fn follow_offsets(lab: &Lab) -> Vec<u64> {
    lab.calls()
        .iter()
        .filter_map(|args| {
            let line = args.last()?;
            let rest = line.split("'follow'").nth(1)?;
            let after = rest.split("'--from' '").nth(1)?;
            after.split('\'').next()?.parse().ok()
        })
        .collect()
}

fn quick_limits() -> RemoteLimits {
    RemoteLimits {
        output_idle_timeout: Duration::from_millis(400),
        ..common::limits()
    }
}

fn runtime(lab: &Lab) -> SshRuntime {
    lab.runtime()
}

/// A machine with `shasum` but no `sha256sum` (macOS, some small systems) takes the files
/// of a run and runs it: the check after the upload uses the same way to the checksum as
/// the upload itself.
#[test]
fn a_machine_with_only_shasum_runs() {
    let lab = Lab::with("only-shasum", json!({"no_sha256sum": true}));
    let mut runtime = runtime(&lab);
    let machine = runtime.machine_id().clone();
    let dir = TempDir::new("only-shasum-local");
    let outcome = run_remote(
        &mut runtime,
        &machine,
        &plan(&dir),
        &mut Watcher::default(),
        &Cancel::new(),
    )
    .expect("run");
    assert_eq!(outcome.status, RunStatus::Finished);
}

#[test]
fn a_run_mirrors_the_event_file_and_brings_back_checkpoints() {
    let lab = Lab::with("run", json!({"gpu": "Tesla T4"}));
    let mut runtime = runtime(&lab);
    let machine = runtime.machine_id().clone();
    let dir = TempDir::new("run-local");
    let plan = plan(&dir);
    let mut watcher = Watcher::default();
    let outcome =
        run_remote(&mut runtime, &machine, &plan, &mut watcher, &Cancel::new()).expect("run");
    assert_eq!(outcome.status, RunStatus::Finished);
    assert_eq!(outcome.last_step, Some(6));
    assert_eq!(outcome.reconnects, 0);
    let log = assert_mirrored(&lab, &dir, &watcher);
    assert_eq!(checkpoints(&dir, &log), 2);
    assert_eq!(outcome.checkpoints.len(), 2);
    assert!(!watcher.resources.is_empty());
    assert_eq!(watcher.resources[0].gpus[0].name, "Tesla T4");
    assert!(watcher.phases.contains(&RunPhase::Starting));
    assert!(
        watcher
            .phases
            .iter()
            .any(|phase| matches!(phase, RunPhase::Uploading { .. }))
    );
    assert!(
        watcher
            .phases
            .iter()
            .any(|phase| matches!(phase, RunPhase::Verifying { .. }))
    );
    assert!(
        watcher
            .phases
            .iter()
            .any(|phase| matches!(phase, RunPhase::FetchingCheckpoint { .. }))
    );
    assert!(
        lab.file(&format!("{}.exec", common::WORKER)).exists(),
        "the worker was made executable"
    );
    assert_eq!(lab.violations(), "");
}

#[test]
fn a_connection_cut_in_the_middle_of_a_line_loses_and_repeats_nothing() {
    let lab = Lab::with(
        "run-cut",
        json!({"counts": {"follow_cut": 2}, "follow_cut_after": 2, "follow_cut_mid_line": true}),
    );
    let mut runtime = runtime(&lab);
    let machine = runtime.machine_id().clone();
    let dir = TempDir::new("run-cut-local");
    let plan = plan(&dir);
    let mut watcher = Watcher::default();
    let outcome =
        run_remote(&mut runtime, &machine, &plan, &mut watcher, &Cancel::new()).expect("run");
    assert_eq!(outcome.status, RunStatus::Finished);
    assert_eq!(outcome.reconnects, 2);
    assert!(
        watcher
            .phases
            .iter()
            .any(|phase| matches!(phase, RunPhase::Reconnecting { .. }))
    );
    let log = assert_mirrored(&lab, &dir, &watcher);
    assert_eq!(checkpoints(&dir, &log), 2);
    let offsets = follow_offsets(&lab);
    assert_eq!(offsets[0], 0);
    assert!(
        offsets.windows(2).all(|pair| pair[0] < pair[1]),
        "each try starts further on: {offsets:?}"
    );
    assert_eq!(lab.violations(), "");
}

/// Some accounts greet at every login, also a program: a line in the files of the shell does it.
/// The check of such a machine passes, so a run there has to work as well, files and all.
#[test]
fn a_shell_that_greets_before_every_answer_spoils_no_run_and_no_file() {
    let lab = Lab::with(
        "run-greeting",
        json!({
            "shell_says": "Welcome to the lab machine.\n1 file waits for you\n",
            "counts": {"put_cut": 1, "get_cut": 1},
        }),
    );
    let mut runtime = runtime(&lab);
    let machine = runtime.machine_id().clone();
    runtime
        .check_connection(&Cancel::new())
        .expect("the machine can be used");
    let dir = TempDir::new("run-greeting-local");
    let mut watcher = Watcher::default();
    let outcome = run_remote(
        &mut runtime,
        &machine,
        &plan(&dir),
        &mut watcher,
        &Cancel::new(),
    )
    .expect("run");
    assert_eq!(outcome.status, RunStatus::Finished);
    assert_eq!(outcome.reconnects, 0);
    let log = assert_mirrored(&lab, &dir, &watcher);
    assert_eq!(checkpoints(&dir, &log), 2);
    assert_eq!(lab.violations(), "");
}

/// The system ends the client when somebody signs out or shuts this computer down. The machine
/// has not said anything then, so that counts as a broken connection: the run goes on.
#[test]
fn a_client_that_is_ended_from_outside_does_not_stop_the_run() {
    let lab = Lab::with(
        "run-killed",
        json!({"counts": {"follow_cut": 2}, "follow_cut_after": 2, "client_killed": true}),
    );
    let mut runtime = runtime(&lab);
    let machine = runtime.machine_id().clone();
    let dir = TempDir::new("run-killed-local");
    let mut watcher = Watcher::default();
    let outcome = run_remote(
        &mut runtime,
        &machine,
        &plan(&dir),
        &mut watcher,
        &Cancel::new(),
    )
    .expect("run");
    assert_eq!(outcome.status, RunStatus::Finished);
    assert_eq!(outcome.reconnects, 2);
    let log = assert_mirrored(&lab, &dir, &watcher);
    assert_eq!(checkpoints(&dir, &log), 2);
    assert_eq!(lab.violations(), "");
}

#[test]
fn a_silent_follow_is_repaired_and_endless_silence_gives_up() {
    let limits = quick_limits();
    let idle = limits.output_idle_timeout;
    let lab = Lab::with("run-silent", json!({"counts": {"follow_hang": 1}}));
    let mut runtime = lab.runtime_with(limits);
    // The clock of the lab stands; it goes on by the silence limit exactly when the
    // machine falls silent.
    let keeper = lab.keep_silence(idle);
    let machine = runtime.machine_id().clone();
    let dir = TempDir::new("run-silent-local");
    let mut watcher = Watcher::default();
    let outcome = run_remote(
        &mut runtime,
        &machine,
        &plan(&dir),
        &mut watcher,
        &Cancel::new(),
    )
    .expect("run");
    assert_eq!(keeper.stop(), 1, "the follow fell silent once");
    assert_eq!(outcome.status, RunStatus::Finished);
    assert_eq!(outcome.reconnects, 1);
    assert_mirrored(&lab, &dir, &watcher);
    assert_eq!(
        lab.clock.moved(),
        idle,
        "the limit ran out once, at the silence"
    );

    let lab = Lab::with("run-dead", json!({"counts": {"follow_hang": 100}}));
    let mut runtime = lab.runtime_with(limits);
    let keeper = lab.keep_silence(idle);
    let machine = runtime.machine_id().clone();
    let dir = TempDir::new("run-dead-local");
    let mut plan = plan(&dir);
    plan.max_reconnects = 2;
    let error = run_remote(
        &mut runtime,
        &machine,
        &plan,
        &mut Watcher::default(),
        &Cancel::new(),
    )
    .expect_err("gives up");
    assert_eq!(keeper.stop(), 3, "each follow fell silent");
    assert!(
        matches!(error, RemoteError::GaveUp { reconnects: 3, .. }),
        "{error:?}"
    );
    assert_eq!(
        lab.clock.moved(),
        idle * 3,
        "the limit ran out once for each silence"
    );
}

#[test]
fn cancelling_stops_the_run_on_the_machine_and_waits_for_its_last_event() {
    let lab = Lab::with(
        "run-cancel",
        json!({"run": {"steps": 400, "step_ms": 20, "checkpoint_every": 1000, "checkpoint_bytes": 10}}),
    );
    let mut runtime = runtime(&lab);
    let machine = runtime.machine_id().clone();
    let dir = TempDir::new("run-cancel-local");
    let cancel = Cancel::new();
    let mut watcher = Watcher {
        cancel_after_steps: Some((3, cancel.clone())),
        ..Watcher::default()
    };
    let outcome = run_remote(&mut runtime, &machine, &plan(&dir), &mut watcher, &cancel)
        .expect("a cancelled run is an outcome");
    assert_eq!(outcome.status, RunStatus::Cancelled);
    assert!(watcher.phases.contains(&RunPhase::Cancelling));
    let log = assert_mirrored(&lab, &dir, &watcher);
    assert!(matches!(log.events.last(), Some(Event::Cancelled { .. })));
    assert!(log.events.len() < 100);
}

#[test]
fn following_again_after_a_crash_continues_where_the_local_file_ends() {
    let lab = Lab::new("run-crash");
    let mut runtime = runtime(&lab);
    let machine = runtime.machine_id().clone();
    let dir = TempDir::new("run-crash-local");
    let plan = plan(&dir);
    run_remote(
        &mut runtime,
        &machine,
        &plan,
        &mut Watcher::default(),
        &Cancel::new(),
    )
    .expect("first run");
    let full = std::fs::read(&plan.local_events).expect("events");
    let mut cut = 0;
    for _ in 0..3 {
        cut += full[cut..]
            .iter()
            .position(|byte| *byte == b'\n')
            .expect("line")
            + 1;
    }
    std::fs::write(&plan.local_events, &full[..cut + 10]).expect("cut the file");
    let mut watcher = Watcher::default();
    let outcome = follow_run(&mut runtime, &machine, &plan, &mut watcher, &Cancel::new())
        .expect("follow again");
    assert_eq!(outcome.status, RunStatus::Finished);
    assert_eq!(std::fs::read(&plan.local_events).expect("events"), full);
    assert_eq!(follow_offsets(&lab).last().copied(), Some(cut as u64));
    assert_eq!(
        watcher.events.len(),
        EventLog::parse(&full).expect("log").events.len() - 3
    );
}

#[test]
fn a_checkpoint_event_is_saved_only_after_its_file_is_fetched_and_checked() {
    // A long run: it ends only because it is stopped, however slow the computer is.
    let lab = Lab::with(
        "run-order",
        json!({
            "corrupt_get": true,
            "run": {"steps": 400, "step_ms": 20, "checkpoint_every": 3, "checkpoint_bytes": 4000},
        }),
    );
    let mut runtime = runtime(&lab);
    let machine = runtime.machine_id().clone();
    let dir = TempDir::new("run-order-local");
    let plan = plan(&dir);
    let mut watcher = Watcher::default();
    let error = run_remote(&mut runtime, &machine, &plan, &mut watcher, &Cancel::new())
        .expect_err("the checkpoint arrives damaged");
    // The damaged checkpoint is the cause; the run was then asked to stop.
    let RemoteError::RunStopped { cause } = &error else {
        panic!("{error:?}");
    };
    assert_eq!(cause.code(), "EL-REMOTE-032");
    let local = std::fs::read(&plan.local_events).expect("local events");
    let log = EventLog::parse(&local).expect("log");
    assert!(
        log.events
            .iter()
            .all(|event| !matches!(event, Event::Checkpoint { .. })),
        "the checkpoint line is not saved without its file: {:?}",
        log.events
    );
    assert!(
        watcher
            .events
            .iter()
            .all(|event| !matches!(event, Event::Checkpoint { .. }))
    );

    lab.set(json!({"corrupt_get": false}));
    let mut watcher = Watcher::default();
    let outcome = follow_run(&mut runtime, &machine, &plan, &mut watcher, &Cancel::new())
        .expect("follow again");
    assert_eq!(outcome.status, RunStatus::Cancelled);
    let log = EventLog::parse(&std::fs::read(&plan.local_events).expect("events")).expect("log");
    // Every checkpoint the run wrote before it stopped, the damaged one first, is fetched
    // and checked now: none is skipped for good.
    assert!(
        checkpoints(&dir, &log) >= 1,
        "no checkpoint is skipped for good"
    );
    assert_eq!(
        std::fs::read(&plan.local_events).expect("events"),
        remote_events(&lab)
    );
}

/// How large a file of the run can be belongs to its plan, and the machine may name any size. A
/// larger checkpoint is refused before its first byte, and stays there for a plan that allows it.
#[test]
fn a_checkpoint_larger_than_the_plan_allows_is_not_fetched() {
    // A long run: it ends only because it is stopped, however slow the computer is.
    let lab = Lab::with(
        "run-too-large",
        json!({
            "run": {"steps": 400, "step_ms": 20, "checkpoint_every": 3, "checkpoint_bytes": 4000},
        }),
    );
    let mut runtime = runtime(&lab);
    let machine = runtime.machine_id().clone();
    let dir = TempDir::new("run-too-large-local");
    let mut plan = plan(&dir);
    plan.max_file_bytes = 3_999;
    let mut watcher = Watcher::default();
    let error = run_remote(&mut runtime, &machine, &plan, &mut watcher, &Cancel::new())
        .expect_err("larger than allowed");
    let RemoteError::RunStopped { cause } = &error else {
        panic!("{error:?}");
    };
    assert_eq!(cause.code(), "EL-REMOTE-031");
    let fetched = std::fs::read_dir(plan.local_checkpoints.join("checkpoints"));
    assert_eq!(fetched.map_or(0, Iterator::count), 0, "nothing of it came");

    plan.max_file_bytes = 4_000;
    let outcome = follow_run(&mut runtime, &machine, &plan, &mut watcher, &Cancel::new())
        .expect("as large as allowed");
    assert_eq!(outcome.status, RunStatus::Cancelled);
    let log = EventLog::parse(&std::fs::read(&plan.local_events).expect("events")).expect("log");
    assert!(checkpoints(&dir, &log) >= 1);
}

#[test]
fn cancelling_during_a_checkpoint_download_still_ends_the_run_on_the_machine() {
    let lab = Lab::with(
        "run-cancel-download",
        json!({
            "slow_get_ms": 40,
            "run": {"steps": 400, "step_ms": 20, "checkpoint_every": 2, "checkpoint_bytes": 60000},
        }),
    );
    let mut runtime = runtime(&lab);
    let machine = runtime.machine_id().clone();
    let dir = TempDir::new("run-cancel-download-local");
    let mut plan = plan(&dir);
    plan.cancel_grace = Duration::from_secs(30);
    let cancel = Cancel::new();
    let mut watcher = Watcher {
        cancel_while_fetching: Some(cancel.clone()),
        ..Watcher::default()
    };
    let outcome = run_remote(&mut runtime, &machine, &plan, &mut watcher, &cancel)
        .expect("a cancelled run is an outcome, not an error");
    assert_eq!(outcome.status, RunStatus::Cancelled);
    assert!(watcher.phases.contains(&RunPhase::Cancelling));
    let remote = EventLog::parse(&remote_events(&lab)).expect("remote log");
    assert!(
        matches!(remote.events.last(), Some(Event::Cancelled { .. })),
        "the run on the machine really ended"
    );
    assert!(
        remote.events.len() < 100,
        "it did not run on: {}",
        remote.events.len()
    );
    let log = assert_mirrored(&lab, &dir, &watcher);
    assert!(checkpoints(&dir, &log) >= 1);
}
