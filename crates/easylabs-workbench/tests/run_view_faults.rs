//! What the view of a run says when the events are odd: a loss that is not a number, a run
//! whose worker stopped answering, and events that arrive twice or belong to another run.

mod forms_support;

use easylabs_ir::{Event, RunStatus, SCHEMA_VERSION};
use easylabs_workbench::{ManualClock, RunView, Trend};
use forms_support::{checkpoint, started, step};

fn live(events: &[Event]) -> RunView {
    let mut view = RunView::default();
    for event in events {
        view.apply(event);
    }
    view
}

fn started_as(run_id: &str, step: u64) -> Event {
    Event::Started {
        schema_version: SCHEMA_VERSION,
        run_id: run_id.to_owned(),
        step,
        device: "cpu".to_owned(),
        inputs_sha256: None,
    }
}

#[test]
fn a_loss_that_is_not_a_number_has_no_trend() {
    for odd in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        let view = live(&[started(0), step(1, 2.0), step(2, odd)]);
        assert_eq!(view.trend(), None, "{odd}");
    }
    let view = live(&[started(0), step(1, f64::INFINITY), step(2, f64::INFINITY)]);
    assert_eq!(view.trend(), None, "two infinite means");
    let view = live(&[started(0), step(1, 2.0), step(2, 1.0)]);
    assert_eq!(
        view.trend(),
        Some(Trend::Falling),
        "finite losses keep their trend"
    );
}

#[test]
fn a_run_whose_next_step_is_long_overdue_has_no_estimate() {
    let clock = ManualClock::new(0);
    let mut view = RunView::default().with_total_steps(100);
    view.apply_timed(&started(0), &clock);
    clock.advance(1_000);
    view.apply_timed(&step(1, 2.0), &clock);
    clock.advance(1_000);
    view.apply_timed(&step(2, 1.9), &clock);
    assert_eq!(view.eta_ms(&clock), Some(98 * 1_000));
    clock.advance(500);
    assert_eq!(
        view.eta_ms(&clock),
        Some(98 * 1_000 - 500),
        "it counts down"
    );
    clock.advance(500_000);
    assert_eq!(
        view.eta_ms(&clock),
        None,
        "98 steps are left; the worker has not answered for a long time"
    );
}

#[test]
fn a_repeated_start_after_the_end_leaves_the_finished_run_alone() {
    let mut view = live(&[
        started(0),
        step(1, 2.0),
        checkpoint(1),
        step(2, 1.5),
        Event::Finished { step: 2, loss: 1.5 },
    ]);
    let before = view.clone();
    assert!(
        !view.apply(&started(0)),
        "a line read twice changes nothing"
    );
    assert_eq!(view, before);
    assert_eq!(view.status(), RunStatus::Finished);
    assert_eq!(view.points().len(), 2);
}

#[test]
fn a_start_of_another_run_is_not_taken_in() {
    let mut view = live(&[started(0), step(1, 2.0), step(2, 1.5)]);
    let before = view.clone();
    assert!(!view.apply(&started_as("run-2", 0)));
    assert_eq!(view, before);
    assert_eq!(view.run_id(), Some("run-1"));
}

#[test]
fn a_resume_forgets_the_learning_rate_of_the_steps_it_threw_away() {
    let view = live(&[
        started(0),
        step(1, 2.0),
        checkpoint(1),
        step(2, 1.5),
        Event::Cancelled { step: 2 },
        started(1),
    ]);
    assert_eq!(view.points(), [(1, 2.0)]);
    assert_eq!(view.learning_rate(), None, "no step of the new start yet");
}

#[test]
fn a_late_step_does_not_move_the_count_of_steps_back() {
    let mut view = live(&[started(0), step(1, 2.0), checkpoint(10)]);
    assert_eq!(view.last_step(), 10);
    view.apply(&step(5, 1.0));
    assert_eq!(view.last_step(), 10);
}
