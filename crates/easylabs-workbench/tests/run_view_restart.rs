//! A run that was cancelled or failed and starts again with the same first lines (a
//! deterministic restart) is going again at once: its state, the sentence about it and the
//! time left all say so, not only one of them, also while the view holds the lines back.

mod forms_support;

use easylabs_ir::{Event, RunStatus};
use easylabs_workbench::{Arg, ManualClock, Msg, RunView, run_summary_text};
use forms_support::{started, step};

const TOTAL: u64 = 10;

fn failed(step: u64) -> Event {
    Event::Failed {
        step,
        code: "EL-ENG-401".to_owned(),
        message: "the loss is not finite".to_owned(),
    }
}

fn cancelled(step: u64) -> Event {
    Event::Cancelled { step }
}

/// The loss of a step: the same every time the run comes to it, as with a fixed seed.
fn loss_at(number: u64) -> f64 {
    2.0 / number as f64
}

/// A run of `TOTAL` steps that took steps 1 to 4 ten milliseconds apart and then ended
/// with `end`.
fn ended(end: &Event, clock: &ManualClock) -> RunView {
    let mut view = RunView::default().with_total_steps(TOTAL);
    view.apply_timed(&started(0), clock);
    for number in 1..=4 {
        clock.advance(10);
        view.apply_timed(&step(number, loss_at(number)), clock);
    }
    view.apply_timed(end, clock);
    view
}

fn again(at: u64) -> Msg {
    Msg::new("run_summary.again_total")
        .with("step", Arg::Count(at))
        .with("total", Arg::Count(TOTAL))
}

#[test]
fn the_sentence_about_a_restart_says_the_run_goes_again_not_how_it_ended() {
    for end in [cancelled(4), failed(4)] {
        let clock = ManualClock::new(0);
        let mut view = ended(&end, &clock);
        assert_ne!(view.status(), RunStatus::Incomplete);
        view.apply_timed(&started(0), &clock);
        assert!(view.holds_back(), "the same start is held back");
        assert_eq!(view.status(), RunStatus::Incomplete, "{end:?}");
        assert_eq!(run_summary_text(&view), again(0), "after {end:?}");
        for number in 1..=4 {
            view.apply_timed(&step(number, loss_at(number)), &clock);
            assert!(view.holds_back());
            assert_eq!(run_summary_text(&view), again(number), "after {end:?}");
        }
        view.apply_timed(&step(5, 0.3), &clock);
        assert!(!view.holds_back(), "a step beyond the end decides");
        assert_eq!(view.status(), RunStatus::Incomplete);
        assert_eq!(view.last_step(), 5);
        assert_eq!(
            run_summary_text(&view).key(),
            "run_summary.step_total_falling"
        );
    }
}

#[test]
fn the_sentence_without_a_total_says_where_the_restart_is() {
    let clock = ManualClock::new(0);
    let mut view = RunView::default();
    view.apply_timed(&started(0), &clock);
    view.apply_timed(&step(1, 1.0), &clock);
    view.apply_timed(&cancelled(1), &clock);
    view.apply_timed(&started(0), &clock);
    view.apply_timed(&step(1, 1.0), &clock);
    assert_eq!(
        run_summary_text(&view),
        Msg::new("run_summary.again").with("step", Arg::Count(1))
    );
}

#[test]
fn the_time_left_of_a_restart_follows_the_pace_of_its_own_steps() {
    for end in [cancelled(4), failed(4)] {
        let clock = ManualClock::new(0);
        let mut view = ended(&end, &clock);
        assert_eq!(view.eta_ms(&clock), None, "an ended run has no time left");
        clock.advance(1_000);
        view.apply_timed(&started(0), &clock);
        assert_eq!(view.eta_ms(&clock), None, "no step of the restart yet");
        clock.advance(50);
        view.apply_timed(&step(1, loss_at(1)), &clock);
        assert_eq!(view.eta_ms(&clock), None, "one step is no pace");
        clock.advance(50);
        view.apply_timed(&step(2, loss_at(2)), &clock);
        assert_eq!(view.eta_ms(&clock), Some(8 * 50), "after {end:?}");
        clock.advance(20);
        assert_eq!(
            view.eta_ms(&clock),
            Some(8 * 50 - 20),
            "the time counts off"
        );
        clock.advance(30);
        view.apply_timed(&step(3, loss_at(3)), &clock);
        clock.advance(50);
        view.apply_timed(&step(4, loss_at(4)), &clock);
        assert!(view.holds_back());
        assert_eq!(view.eta_ms(&clock), Some(6 * 50), "steps 1 to 4 in 150 ms");
        clock.advance(50);
        view.apply_timed(&step(5, 0.3), &clock);
        assert!(!view.holds_back());
        assert_eq!(
            view.eta_ms(&clock),
            Some(5 * 50),
            "the held steps keep their times once they count: steps 1 to 5 in 200 ms"
        );
    }
}

#[test]
fn lines_read_again_up_to_the_end_leave_the_run_as_it_ended() {
    let clock = ManualClock::new(0);
    let end = cancelled(4);
    let mut view = ended(&end, &clock);
    let before = view.clone();
    view.apply_timed(&started(0), &clock);
    for number in 1..=4 {
        view.apply_timed(&step(number, loss_at(number)), &clock);
    }
    view.apply_timed(&end, &clock);
    assert_eq!(view.status(), RunStatus::Cancelled, "the same end again");
    assert_eq!(
        run_summary_text(&view),
        Msg::new("run_summary.cancelled").with("step", Arg::Count(4))
    );
    assert_eq!(view.eta_ms(&clock), None);
    assert_eq!(view, before, "it shows what it showed");
}

#[test]
fn two_views_are_equal_only_if_both_go_again_or_neither_does() {
    let clock = ManualClock::new(0);
    let ended_view = ended(&cancelled(4), &clock);
    let mut going = ended_view.clone();
    going.apply(&started(0));
    assert_ne!(
        going, ended_view,
        "one says cancelled, the other running again"
    );
    let mut further = going.clone();
    further.apply(&step(1, loss_at(1)));
    assert_ne!(further, going, "they are at different steps of the restart");
}
