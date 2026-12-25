//! A whole run on a machine against the fake server: upload, start, follow, checkpoints,
//! and the ways it goes wrong.

mod common;

use common::{RUN_DIR, TempDir, fake::Fake, plan, signed_in};
use easylabs_ir::{Event, EventLog, RunStatus};
use easylabs_remote::{
    Accelerator, Cancel, ColabRuntime, Machine, MachineRequest, ManualClock, PlainCode,
    RemoteError, RemoteRuntime, ResourceSample, RunObserver, RunPhase, Shape, follow_run,
    run_remote,
};
use sha2::{Digest, Sha256};
use std::{sync::Arc, time::Duration};

#[derive(Default)]
struct Watcher {
    phases: Vec<RunPhase>,
    events: Vec<Event>,
    resources: Vec<ResourceSample>,
    cancel_after_steps: Option<(u64, Cancel)>,
}

impl RunObserver for Watcher {
    fn phase(&mut self, phase: &RunPhase) {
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

fn machine(fake: &Fake) -> (ColabRuntime, Machine) {
    let (mut runtime, _store) = signed_in(fake);
    let machine = runtime
        .acquire(
            &MachineRequest {
                accelerator: Accelerator::Gpu(PlainCode::new("T4").expect("code")),
                shape: Shape::Standard,
                image_version: None,
            },
            &Cancel::new(),
        )
        .expect("machine");
    (runtime, machine)
}

fn remote_events(fake: &Fake) -> Vec<u8> {
    let id = fake.runtime_ids()[0].clone();
    fake.state().runtimes[&id].files[&format!("{}/events.jsonl", RUN_DIR.trim_start_matches('/'))]
        .clone()
}

fn hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// The local event file equals the remote one, parses, and every line was seen once.
fn assert_mirrored(fake: &Fake, dir: &TempDir, watcher: &Watcher) -> EventLog {
    let local = std::fs::read(dir.path().join("events.jsonl")).expect("local events");
    assert_eq!(
        String::from_utf8_lossy(&local),
        String::from_utf8_lossy(&remote_events(fake))
    );
    let log = EventLog::parse(&local).expect("event log");
    assert!(!log.torn_tail);
    assert_eq!(log.events, watcher.events, "every event once, in order");
    log
}

fn assert_checkpoints(dir: &TempDir, log: &EventLog) -> usize {
    let mut count = 0;
    for event in &log.events {
        if let Event::Checkpoint { file, sha256, .. } = event {
            let bytes =
                std::fs::read(dir.path().join("checkpoints").join(file)).expect("checkpoint");
            assert_eq!(&hex(&bytes), sha256);
            count += 1;
        }
    }
    count
}

#[test]
fn a_run_mirrors_the_event_file_and_brings_back_checkpoints() {
    let fake = Fake::start();
    let (runtime, machine) = machine(&fake);
    // The output pauses only as long as the computer is busy elsewhere: on a clock that
    // stands, such a pause is never taken for a lost connection, so every reconnect
    // counted here is a real one.
    let mut runtime = runtime.with_clock(Arc::new(ManualClock::new()));
    let dir = TempDir::new("run");
    let plan = plan(&dir);
    let mut watcher = Watcher::default();
    let outcome = run_remote(
        &mut runtime,
        &machine.id,
        &plan,
        &mut watcher,
        &Cancel::new(),
    )
    .expect("run");
    assert_eq!(outcome.status, RunStatus::Finished);
    assert_eq!(outcome.last_step, Some(6));
    assert_eq!(outcome.reconnects, 0, "{:?}", watcher.phases);
    let log = assert_mirrored(&fake, &dir, &watcher);
    assert_eq!(assert_checkpoints(&dir, &log), 2);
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
            .any(|phase| matches!(phase, RunPhase::FetchingCheckpoint { .. }))
    );
    let state = fake.state();
    assert!(state.violations.is_empty(), "{:?}", state.violations);
    let id = state.runtimes.keys().next().cloned().expect("runtime");
    assert!(
        state.runtimes[&id]
            .executable
            .contains("content/easylabs/bin/easylabs-worker")
    );
}

#[test]
fn a_cut_connection_in_the_middle_loses_and_repeats_nothing() {
    let fake = Fake::start();
    {
        let mut state = fake.state();
        state.drop_follow_after_events = Some(2);
        state.follow_drops_left = 2;
    }
    let (mut runtime, machine) = machine(&fake);
    let dir = TempDir::new("cut");
    let plan = plan(&dir);
    let mut watcher = Watcher::default();
    let outcome = run_remote(
        &mut runtime,
        &machine.id,
        &plan,
        &mut watcher,
        &Cancel::new(),
    )
    .expect("run");
    assert_eq!(outcome.status, RunStatus::Finished);
    assert!(outcome.reconnects >= 2, "{}", outcome.reconnects);
    assert!(
        watcher
            .phases
            .iter()
            .any(|phase| matches!(phase, RunPhase::Reconnecting { .. }))
    );
    let log = assert_mirrored(&fake, &dir, &watcher);
    assert_eq!(assert_checkpoints(&dir, &log), 2);
    let from = fake.state().follow_from.clone();
    assert_eq!(from[0], 0);
    assert!(from.windows(2).all(|pair| pair[0] <= pair[1]), "{from:?}");
    assert!(from.iter().any(|offset| *offset > 0));
}

#[test]
fn cuts_without_progress_give_up_with_an_error() {
    let fake = Fake::start();
    {
        let mut state = fake.state();
        state.drop_follow_after_events = Some(0);
        state.follow_drops_left = 100;
    }
    let (mut runtime, machine) = machine(&fake);
    let dir = TempDir::new("give-up");
    let mut plan = plan(&dir);
    plan.max_reconnects = 2;
    let error = run_remote(
        &mut runtime,
        &machine.id,
        &plan,
        &mut Watcher::default(),
        &Cancel::new(),
    )
    .expect_err("gives up");
    assert!(
        matches!(error, RemoteError::GaveUp { reconnects: 3, .. }),
        "{error:?}"
    );
}

#[test]
fn expired_tokens_in_the_middle_are_renewed() {
    let fake = Fake::start();
    let (mut runtime, machine) = machine(&fake);
    {
        let mut state = fake.state();
        state.invalidate_proxy_after = Some(12);
        state.access_tokens.clear();
    }
    let dir = TempDir::new("expired");
    let plan = plan(&dir);
    let mut watcher = Watcher::default();
    let outcome = run_remote(
        &mut runtime,
        &machine.id,
        &plan,
        &mut watcher,
        &Cancel::new(),
    )
    .expect("run");
    assert_eq!(outcome.status, RunStatus::Finished);
    assert_mirrored(&fake, &dir, &watcher);
    let state = fake.state();
    assert!(state.runtime_gets >= 1);
    assert!(state.refreshes >= 1);
}

#[test]
fn a_cut_checkpoint_download_is_resumed() {
    let fake = Fake::start();
    fake.state().truncate_downloads = 1;
    let (mut runtime, machine) = machine(&fake);
    let dir = TempDir::new("cut-checkpoint");
    let plan = plan(&dir);
    let mut watcher = Watcher::default();
    let outcome = run_remote(
        &mut runtime,
        &machine.id,
        &plan,
        &mut watcher,
        &Cancel::new(),
    )
    .expect("run");
    assert_eq!(outcome.status, RunStatus::Finished);
    let log = assert_mirrored(&fake, &dir, &watcher);
    assert_eq!(assert_checkpoints(&dir, &log), 2);
}

#[test]
fn a_checkpoint_with_a_wrong_checksum_stops_the_run() {
    let fake = Fake::start();
    let (mut runtime, machine) = machine(&fake);
    let dir = TempDir::new("bad-checkpoint");
    let plan = plan(&dir);
    fake.state().corrupt_downloads = true;
    let error = run_remote(
        &mut runtime,
        &machine.id,
        &plan,
        &mut Watcher::default(),
        &Cancel::new(),
    )
    .expect_err("corrupt checkpoint");
    // The cause, and that the run on the machine was asked to stop and is not running.
    let RemoteError::RunStopped { cause } = &error else {
        panic!("{error:?}");
    };
    assert!(
        matches!(**cause, RemoteError::ChecksumMismatch),
        "{error:?}"
    );
    let id = fake.runtime_ids()[0].clone();
    assert!(
        fake.state().runtimes[&id]
            .runs
            .values()
            .all(|run| run.cancelled || run.done)
    );
    let kept: Vec<_> = std::fs::read_dir(dir.path().join("checkpoints"))
        .map(|entries| {
            entries
                .filter_map(Result::ok)
                .map(|entry| entry.path())
                .collect()
        })
        .unwrap_or_default();
    assert!(kept.iter().all(|path| path.is_dir()), "{kept:?}");
}

#[test]
fn cancelling_stops_the_run_and_waits_for_its_last_event() {
    let fake = Fake::start();
    {
        let mut state = fake.state();
        state.script.steps = 200;
        state.script.checkpoint_every = 1_000;
        state.script.step_interval = Duration::from_millis(20);
    }
    let (mut runtime, machine) = machine(&fake);
    let dir = TempDir::new("cancel");
    let plan = plan(&dir);
    let cancel = Cancel::new();
    let mut watcher = Watcher {
        cancel_after_steps: Some((3, cancel.clone())),
        ..Watcher::default()
    };
    let outcome = run_remote(&mut runtime, &machine.id, &plan, &mut watcher, &cancel)
        .expect("a cancelled run is an outcome");
    assert_eq!(outcome.status, RunStatus::Cancelled);
    assert!(watcher.phases.contains(&RunPhase::Cancelling));
    let log = assert_mirrored(&fake, &dir, &watcher);
    assert!(matches!(log.events.last(), Some(Event::Cancelled { .. })));
    assert!(log.events.len() < 100);
}

#[test]
fn following_again_after_a_crash_continues_where_the_local_file_ends() {
    let fake = Fake::start();
    let (mut runtime, machine) = machine(&fake);
    let dir = TempDir::new("crash");
    let plan = plan(&dir);
    run_remote(
        &mut runtime,
        &machine.id,
        &plan,
        &mut Watcher::default(),
        &Cancel::new(),
    )
    .expect("first run");
    // EasyLabs stopped in the middle of writing: keep three lines and half a fourth.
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
    let outcome = follow_run(
        &mut runtime,
        &machine.id,
        &plan,
        &mut watcher,
        &Cancel::new(),
    )
    .expect("follow again");
    assert_eq!(outcome.status, RunStatus::Finished);
    assert_eq!(std::fs::read(&plan.local_events).expect("events"), full);
    assert_eq!(fake.state().follow_from.last().copied(), Some(cut as u64));
    assert_eq!(
        watcher.events.len(),
        EventLog::parse(&full).expect("log").events.len() - 3
    );
}
