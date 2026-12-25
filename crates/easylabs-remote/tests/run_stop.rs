//! A run that was started is never left behind by a local error: the local event file is
//! made ready before anything is sent, and an error after the start asks the run to stop
//! and says whether that was confirmed.

mod common;

use common::{TempDir, fake::Fake, plan, signed_in};
use easylabs_remote::{
    Accelerator, Cancel, Clock, ColabRuntime, Machine, MachineRequest, ManualClock, RemoteError,
    RemoteRuntime, RunObserver, Shape, run_remote,
};
use std::{sync::Arc, time::Duration};

fn setup(fake: &Fake) -> (ColabRuntime, Machine) {
    let (mut runtime, _) = signed_in(fake);
    let machine = runtime
        .acquire(
            &MachineRequest {
                accelerator: Accelerator::Cpu,
                shape: Shape::Standard,
                image_version: None,
            },
            &Cancel::new(),
        )
        .expect("machine");
    (runtime, machine)
}

struct Watch;
impl RunObserver for Watch {}

/// Moves the clock on by `by` when the run reports step `at_step`.
struct PassesTheDeadline {
    clock: Arc<ManualClock>,
    by: Duration,
    at_step: u64,
}

impl RunObserver for PassesTheDeadline {
    fn event(&mut self, event: &easylabs_ir::Event) {
        if let easylabs_ir::Event::Step { step, .. } = event
            && *step == self.at_step
        {
            self.clock.advance(self.by);
        }
    }
}

fn active_runs(fake: &Fake) -> usize {
    let id = fake.runtime_ids()[0].clone();
    fake.state().runtimes[&id]
        .runs
        .values()
        .filter(|run| !run.cancelled && !run.done)
        .count()
}

fn all_runs(fake: &Fake) -> usize {
    let id = fake.runtime_ids()[0].clone();
    fake.state().runtimes[&id].runs.len()
}

#[test]
fn an_unusable_local_event_file_is_found_before_anything_is_sent_or_started() {
    let fake = Fake::start();
    let (mut runtime, machine) = setup(&fake);
    let dir = TempDir::new("events-occupied");
    let mut plan = plan(&dir);
    plan.local_events = dir.file("occupied", b"x").join("events.jsonl");
    let error = run_remote(&mut runtime, &machine.id, &plan, &mut Watch, &Cancel::new())
        .expect_err("no local event file");
    assert!(matches!(error, RemoteError::LocalFile { .. }), "{error:?}");
    assert_eq!(all_runs(&fake), 0, "nothing was started");
    let puts = fake
        .state()
        .log
        .iter()
        .filter(|line| line.starts_with("PUT"))
        .count();
    assert_eq!(puts, 0, "nothing was sent");
}

#[test]
fn an_error_after_the_start_stops_the_run_and_says_so() {
    let fake = Fake::start();
    let (mut runtime, machine) = setup(&fake);
    let dir = TempDir::new("checksum-stop");
    let plan = plan(&dir);
    {
        let mut state = fake.state();
        state.script.steps = 200;
        state.script.checkpoint_every = 2;
        state.script.step_interval = Duration::from_millis(30);
        state.corrupt_downloads = true;
    }
    let error = run_remote(&mut runtime, &machine.id, &plan, &mut Watch, &Cancel::new())
        .expect_err("damaged checkpoint");
    match &error {
        RemoteError::RunStopped { cause } => {
            assert!(
                matches!(**cause, RemoteError::ChecksumMismatch),
                "{cause:?}"
            );
        }
        other => panic!("expected RunStopped, got {other:?}"),
    }
    assert_eq!(error.code(), "EL-REMOTE-053");
    assert_eq!(all_runs(&fake), 1);
    assert_eq!(active_runs(&fake), 0, "the run on the machine was stopped");
}

/// Takes the right to run from the worker as soon as a checkpoint is fetched, so that the
/// stop that follows the damaged checkpoint cannot reach the run.
struct BreakWorker<'a> {
    fake: &'a Fake,
}

impl RunObserver for BreakWorker<'_> {
    fn phase(&mut self, phase: &easylabs_remote::RunPhase) {
        if matches!(phase, easylabs_remote::RunPhase::FetchingCheckpoint { .. }) {
            let id = self.fake.runtime_ids()[0].clone();
            if let Some(runtime) = self.fake.state().runtimes.get_mut(&id) {
                runtime.executable.clear();
            }
        }
    }
}

#[test]
fn a_stop_that_cannot_be_confirmed_says_the_run_may_still_be_active() {
    let fake = Fake::start();
    let (mut runtime, machine) = setup(&fake);
    let dir = TempDir::new("stop-fails");
    let plan = plan(&dir);
    {
        let mut state = fake.state();
        state.script.steps = 200;
        state.script.checkpoint_every = 2;
        state.script.step_interval = Duration::from_millis(30);
        state.corrupt_downloads = true;
    }
    let error = run_remote(
        &mut runtime,
        &machine.id,
        &plan,
        &mut BreakWorker { fake: &fake },
        &Cancel::new(),
    )
    .expect_err("damaged checkpoint");
    let RemoteError::RunMayBeActive { cause, stop } = &error else {
        panic!("{error:?}");
    };
    assert!(
        matches!(**cause, RemoteError::ChecksumMismatch),
        "{cause:?}"
    );
    assert!(!stop.code().is_empty());
    assert_eq!(error.code(), "EL-REMOTE-054");
    assert!(
        error.to_string().contains("may still be running"),
        "{error}"
    );
    assert_eq!(active_runs(&fake), 1, "the run is in fact still active");
}

/// A run that keeps writing events never meets a silence limit; the deadline of the caller
/// ends it all the same, the run on the machine is stopped and the outcome says so
/// (the limit of the whole run is the caller's).
#[test]
fn the_deadline_of_the_caller_ends_an_active_long_run_and_says_how_it_ended() {
    let fake = Fake::start();
    {
        let mut state = fake.state();
        state.script.steps = 400;
        state.script.step_interval = Duration::from_millis(20);
        state.script.checkpoint_every = 1000;
    }
    let (runtime, machine) = setup(&fake);
    // The deadline is measured on the clock of the runtime; the clock passes it once the
    // run has written its fifth step.
    let clock = Arc::new(ManualClock::new());
    let mut runtime = runtime.with_clock(clock.clone());
    let dir = TempDir::new("deadline");
    let deadline = Cancel::with_deadline_on(clock.clone(), clock.now() + Duration::from_secs(3));
    let mut late = PassesTheDeadline {
        clock: Arc::clone(&clock),
        by: Duration::from_secs(3),
        at_step: 5,
    };
    let outcome = run_remote(&mut runtime, &machine.id, &plan(&dir), &mut late, &deadline)
        .expect("a run ended by the deadline is an outcome");
    assert!(deadline.is_cancelled());
    assert_eq!(outcome.status, easylabs_ir::RunStatus::Cancelled);
    assert!(
        outcome.last_step.is_some_and(|step| step < 400),
        "{outcome:?}"
    );
    assert_eq!(active_runs(&fake), 0, "the run on the machine was stopped");
}
