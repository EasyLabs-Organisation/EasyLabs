//! Letting go of a run: it goes on on the machine without this computer and can be followed
//! again later; a run whose files are still being sent is not started.

mod common;

use common::{RUN_FOLDER, TempDir, plan, ssh::Lab};
use easylabs_ir::{Event, EventLog, RunStatus};
use easylabs_remote::{Cancel, RemoteError, RunObserver, RunPhase, follow_run, run_remote};
use serde_json::json;

/// Lets go of the run at the first moment `at` names, and cancels it at the first `stop` names.
struct LetsGo {
    cancel: Cancel,
    at: fn(&Moment<'_>) -> bool,
    stop: fn(&Moment<'_>) -> bool,
    events: Vec<Event>,
}

/// What a run reports.
enum Moment<'a> {
    Phase(&'a RunPhase),
    Event(&'a Event),
}

impl LetsGo {
    fn at(cancel: &Cancel, at: fn(&Moment<'_>) -> bool) -> Self {
        Self {
            cancel: cancel.clone(),
            at,
            stop: |_| false,
            events: Vec::new(),
        }
    }

    fn look(&self, moment: &Moment<'_>) {
        if (self.stop)(moment) {
            self.cancel.cancel();
        }
        if (self.at)(moment) {
            self.cancel.leave();
        }
    }
}

impl RunObserver for LetsGo {
    fn phase(&mut self, phase: &RunPhase) {
        self.look(&Moment::Phase(phase));
    }

    fn event(&mut self, event: &Event) {
        self.events.push(event.clone());
        self.look(&Moment::Event(event));
    }
}

/// Follows until the end and checks that the run finished by itself and every event is here
/// once.
fn assert_goes_on(lab: &Lab, dir: &TempDir, first: Vec<Event>) {
    let mut runtime = lab.runtime();
    let machine = runtime.machine_id().clone();
    let cancel = Cancel::new();
    let mut rest = LetsGo::at(&cancel, |_| false);
    let outcome =
        follow_run(&mut runtime, &machine, &plan(dir), &mut rest, &cancel).expect("followed again");
    assert_eq!(outcome.status, RunStatus::Finished);
    let local = std::fs::read(dir.path().join("events.jsonl")).expect("local events");
    let events: Vec<Event> = first.into_iter().chain(rest.events).collect();
    assert_eq!(EventLog::parse(&local).expect("events").events, events);
}

#[test]
fn a_run_that_is_let_go_of_goes_on_and_is_found_again() {
    let moments: [fn(&Moment<'_>) -> bool; 3] = [
        |moment| matches!(moment, Moment::Phase(RunPhase::Starting)),
        |moment| matches!(moment, Moment::Event(Event::Step { step: 2, .. })),
        |moment| matches!(moment, Moment::Phase(RunPhase::FetchingCheckpoint { .. })),
    ];
    for (index, at) in moments.into_iter().enumerate() {
        let lab = Lab::new(&format!("let-go-{index}"));
        let dir = TempDir::new(&format!("let-go-local-{index}"));
        let cancel = Cancel::new();
        let mut observer = LetsGo::at(&cancel, at);
        let mut runtime = lab.runtime();
        let machine = runtime.machine_id().clone();
        let error = run_remote(&mut runtime, &machine, &plan(&dir), &mut observer, &cancel)
            .expect_err("let go of");
        assert_eq!(error, RemoteError::LetGo, "{index}");
        assert_eq!(error.code(), "EL-REMOTE-111");
        assert!(!error.is_cancelled(), "nothing was stopped");
        if index == 0 {
            // It was let go of before the start reached the machine: whoever follows it finds
            // no run and says so.
            assert!(observer.events.is_empty());
            continue;
        }
        assert_goes_on(&lab, &dir, observer.events);
        assert_eq!(lab.violations(), "");
    }
}

#[test]
fn letting_go_ends_the_wait_for_a_run_that_was_asked_to_stop() {
    let lab = Lab::with(
        "let-go-stopping",
        json!({"run": {"steps": 2_000, "step_ms": 20, "checkpoint_every": 5_000}}),
    );
    let dir = TempDir::new("let-go-stopping-local");
    let cancel = Cancel::new();
    let mut observer = LetsGo {
        stop: |moment| matches!(moment, Moment::Event(Event::Step { step: 2, .. })),
        ..LetsGo::at(&cancel, |moment| {
            matches!(moment, Moment::Phase(RunPhase::Cancelling))
        })
    };
    let mut runtime = lab.runtime();
    let machine = runtime.machine_id().clone();
    let error = run_remote(&mut runtime, &machine, &plan(&dir), &mut observer, &cancel)
        .expect_err("let go of");
    assert_eq!(error, RemoteError::LetGo);
    // Nobody asked the run to stop yet, so the machine still computes; stop it now.
    let cancel = Cancel::new();
    cancel.cancel();
    let mut rest = LetsGo::at(&Cancel::new(), |_| false);
    let outcome =
        follow_run(&mut runtime, &machine, &plan(&dir), &mut rest, &cancel).expect("stopped");
    assert_eq!(outcome.status, RunStatus::Cancelled);
}

#[test]
fn a_run_that_is_let_go_of_while_its_files_are_sent_is_not_started() {
    let lab = Lab::new("let-go-upload");
    let dir = TempDir::new("let-go-upload-local");
    let cancel = Cancel::new();
    let mut observer = LetsGo::at(&cancel, |moment| {
        matches!(moment, Moment::Phase(RunPhase::Uploading { index: 1 }))
    });
    let mut runtime = lab.runtime();
    let machine = runtime.machine_id().clone();
    let error = run_remote(&mut runtime, &machine, &plan(&dir), &mut observer, &cancel)
        .expect_err("let go of");
    assert_eq!(error, RemoteError::Cancelled);
    assert!(
        !lab.file(RUN_FOLDER).exists(),
        "the folder of the run stays"
    );
}
