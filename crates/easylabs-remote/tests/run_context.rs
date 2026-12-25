//! The events of a run are checked as a course, not only as bytes: they belong to the run
//! asked for, steps go forward unless a start resumes from a written checkpoint, the end
//! the worker reports is the end the events show, and a local copy of another run is not
//! continued.

mod common;

use common::{TempDir, fake::Fake, plan, signed_in};
use easylabs_ir::{Event, RunStatus};
use easylabs_remote::{
    Accelerator, Cancel, ColabRuntime, Machine, MachineRequest, PlainCode, RemoteError,
    RemoteRuntime, RunObserver, RunOutcome, Shape, follow_run, run_remote,
};

struct Quiet;

impl RunObserver for Quiet {}

fn started(run_id: &str, step: u64) -> Event {
    Event::Started {
        schema_version: easylabs_ir::SCHEMA_VERSION,
        run_id: run_id.to_owned(),
        step,
        device: "cuda:0".to_owned(),
        inputs_sha256: None,
    }
}

fn step(step: u64) -> Event {
    Event::Step {
        step,
        loss: 1.0 / (step as f64 + 1.0),
        learning_rate: 0.001,
    }
}

fn checkpoint(step: u64) -> Event {
    Event::Checkpoint {
        step,
        file: format!("checkpoints/step-{step}.bin"),
        // The fake puts in the checksum of the bytes it writes.
        sha256: "0".repeat(64),
    }
}

fn finished(step: u64) -> Event {
    Event::Finished { step, loss: 0.5 }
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

/// Runs a run whose worker writes exactly `events`.
fn run_with(events: Vec<Event>, name: &str) -> (Result<RunOutcome, RemoteError>, TempDir) {
    let fake = Fake::start();
    fake.state().script.events = Some(events);
    let (mut runtime, machine) = machine(&fake);
    let dir = TempDir::new(name);
    let result = run_remote(
        &mut runtime,
        &machine.id,
        &plan(&dir),
        &mut Quiet,
        &Cancel::new(),
    );
    (result, dir)
}

/// The failure itself, also when the run was stopped because of it.
fn cause(error: &RemoteError) -> &RemoteError {
    match error {
        RemoteError::RunStopped { cause } | RemoteError::RunMayBeActive { cause, .. } => cause,
        other => other,
    }
}

fn assert_contradiction(result: Result<RunOutcome, RemoteError>, secured: &str) {
    let error = result.expect_err("the events do not fit the run");
    assert_eq!(cause(&error).code(), "EL-REMOTE-058", "{error:?}");
    let message = error.to_string();
    assert!(message.contains(secured), "{message}");
}

fn local_lines(dir: &TempDir) -> usize {
    std::fs::read_to_string(dir.path().join("events.jsonl"))
        .expect("local events")
        .lines()
        .count()
}

#[test]
fn a_start_of_another_run_in_the_middle_is_refused() {
    let (result, dir) = run_with(
        vec![
            started("run-1", 0),
            step(1),
            step(2),
            started("run-2", 0),
            step(1),
            finished(1),
        ],
        "other-run",
    );
    assert_contradiction(result, "up to step 2, no checkpoint");
    assert_eq!(
        local_lines(&dir),
        3,
        "nothing of the other run is taken over"
    );
}

#[test]
fn a_step_that_goes_back_without_a_new_start_is_refused() {
    let (result, dir) = run_with(
        vec![
            started("run-1", 0),
            step(1),
            step(2),
            step(3),
            step(1),
            finished(3),
        ],
        "step-back",
    );
    assert_contradiction(result, "up to step 3");
    assert_eq!(local_lines(&dir), 4);
}

#[test]
fn a_run_resumed_from_a_written_checkpoint_is_followed() {
    let (result, dir) = run_with(
        vec![
            started("run-1", 0),
            step(1),
            step(2),
            checkpoint(2),
            step(3),
            started("run-1", 2),
            step(3),
            step(4),
            finished(4),
        ],
        "resumed",
    );
    let outcome = result.expect("a resume from a checkpoint fits");
    assert_eq!(outcome.status, RunStatus::Finished);
    assert_eq!(outcome.last_step, Some(4));
    assert_eq!(local_lines(&dir), 9);
}

#[test]
fn a_resume_from_a_step_without_a_checkpoint_is_refused() {
    let (result, _dir) = run_with(
        vec![
            started("run-1", 0),
            step(1),
            step(2),
            checkpoint(2),
            step(3),
            started("run-1", 3),
            step(4),
            finished(4),
        ],
        "resumed-wrong",
    );
    assert_contradiction(result, "up to step 3 and the checkpoint of step 2");
}

#[test]
fn a_reported_end_without_a_final_event_is_not_taken() {
    // The fake worker reports `end final` once its run is done, here without a final event.
    let (result, _dir) = run_with(vec![started("run-1", 0), step(1), step(2)], "no-final");
    assert_contradiction(result, "up to step 2");
}

#[test]
fn a_local_copy_of_another_run_is_not_continued() {
    let fake = Fake::start();
    fake.state().script.events = Some(vec![started("run-1", 0), step(1), finished(1)]);
    let (mut runtime, machine) = machine(&fake);
    let dir = TempDir::new("other-copy");
    let plan = plan(&dir);
    run_remote(&mut runtime, &machine.id, &plan, &mut Quiet, &Cancel::new()).expect("run");
    // The local copy is replaced by one of another run with the same length: the byte
    // position alone fits.
    let text = std::fs::read_to_string(&plan.local_events).expect("local events");
    let other = text.replace("\"run-1\"", "\"run-2\"");
    assert_eq!(other.len(), text.len());
    std::fs::write(&plan.local_events, &other).expect("other copy");
    let result = follow_run(&mut runtime, &machine.id, &plan, &mut Quiet, &Cancel::new());
    assert_contradiction(result, "no event of the run is secured yet");
    assert_eq!(
        std::fs::read_to_string(&plan.local_events).expect("kept"),
        other,
        "the local copy is kept as it is"
    );
}
