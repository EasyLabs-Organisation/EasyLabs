//! What the screen shows of one run: its curve, its state and what can be done with it.

mod forms_support;

use easylabs_ir::{Event, EventLog, RunStatus};
use easylabs_workbench::{
    Arg, ManualClock, Msg, RunView, Trend, loss_trend, loss_trend_at_end, run_summary_text,
};
use forms_support::{checkpoint, log_bytes, log_of, started, step};

fn finished(step: u64, loss: f64) -> Event {
    Event::Finished { step, loss }
}

fn failed(step: u64) -> Event {
    Event::Failed {
        step,
        code: "EL-ENG-401".to_owned(),
        message: "the loss is not finite".to_owned(),
    }
}

/// A view that took every event one by one, as a live run does.
fn live(events: &[Event]) -> RunView {
    let mut view = RunView::default();
    for event in events {
        view.apply(event);
    }
    view
}

fn count(value: u64) -> Arg {
    Arg::Count(value)
}

fn loss(value: f64, decimals: u8) -> Arg {
    Arg::Float { value, decimals }
}

#[test]
fn a_view_of_a_finished_run_holds_its_curve_and_its_facts() {
    let events = [
        started(0),
        step(1, 2.0),
        step(2, 1.5),
        checkpoint(2),
        step(3, 1.0),
        finished(3, 1.0),
    ];
    let view = RunView::from_log(&log_of(&events));
    assert_eq!(view.points(), [(1, 2.0), (2, 1.5), (3, 1.0)]);
    assert_eq!(view.status(), RunStatus::Finished);
    assert_eq!(view.last_step(), 3);
    assert_eq!(view.last_loss(), Some(1.0));
    assert_eq!(view.learning_rate(), Some(0.1));
    assert_eq!(view.device(), Some("cpu"));
    assert_eq!(view.run_id(), Some("run-1"));
    let saved = view.last_checkpoint().unwrap();
    assert_eq!(
        (saved.step, saved.file.as_str()),
        (2, "checkpoints/step-2.safetensors")
    );
    assert!(view.failure().is_none());
    assert!(
        !view.is_resumable(),
        "a finished run has nothing left to do"
    );
    assert!(!view.torn_tail());
}

#[test]
fn a_view_made_from_events_one_by_one_equals_the_view_of_the_log() {
    let events = [
        started(0),
        step(1, 2.0),
        checkpoint(1),
        step(2, 1.5),
        failed(2),
    ];
    assert_eq!(live(&events), RunView::from_log(&log_of(&events)));
}

#[test]
fn a_log_that_was_torn_off_is_incomplete_and_can_be_resumed() {
    let mut bytes = log_bytes(&[started(0), step(1, 2.0), checkpoint(1), step(2, 1.5)]);
    bytes.extend_from_slice(br#"{"event":"step","step":3,"lo"#);
    let log = EventLog::parse(&bytes).unwrap();
    assert!(log.torn_tail);
    let view = RunView::from_log(&log);
    assert_eq!(view.status(), RunStatus::Incomplete);
    assert!(view.torn_tail());
    assert!(view.is_resumable());
    assert_eq!(view.last_step(), 2);
    assert_eq!(view.points().len(), 2);
    assert_eq!(view.resume_step(), Some(1));
}

#[test]
fn a_log_without_an_end_is_incomplete_and_can_be_resumed() {
    let view = RunView::from_log(&log_of(&[started(0), step(1, 2.0)]));
    assert_eq!(view.status(), RunStatus::Incomplete);
    assert!(view.is_resumable());
    assert_eq!(
        view.resume_step(),
        None,
        "no checkpoint: it starts again from the beginning"
    );
}

#[test]
fn a_run_that_failed_or_was_cancelled_can_be_resumed_and_says_why() {
    let view = live(&[started(0), step(1, 2.0), checkpoint(1), failed(2)]);
    assert_eq!(view.status(), RunStatus::Failed);
    assert!(view.is_resumable());
    let failure = view.failure().unwrap();
    assert_eq!(failure.step, 2);
    assert_eq!(failure.code, "EL-ENG-401");
    assert_eq!(failure.message, "the loss is not finite");
    let view = live(&[started(0), step(1, 2.0), Event::Cancelled { step: 1 }]);
    assert_eq!(view.status(), RunStatus::Cancelled);
    assert!(view.is_resumable());
    assert!(view.failure().is_none());
}

#[test]
fn a_resumed_run_replaces_what_came_after_its_checkpoint() {
    let view = live(&[
        started(0),
        step(1, 2.0),
        checkpoint(1),
        step(2, 1.5),
        step(3, 1.4),
        failed(3),
        started(1),
    ]);
    assert_eq!(view.status(), RunStatus::Incomplete);
    assert_eq!(view.points(), [(1, 2.0)]);
    assert_eq!(view.last_step(), 1);
    assert!(view.failure().is_none());
    let mut view = view;
    assert!(view.apply(&step(2, 1.2)));
    assert!(view.apply(&finished(2, 1.2)));
    assert_eq!(view.points(), [(1, 2.0), (2, 1.2)]);
    assert_eq!(view.status(), RunStatus::Finished);
}

#[test]
fn a_resume_forgets_checkpoints_after_its_own_start() {
    let view = live(&[
        started(0),
        step(1, 2.0),
        checkpoint(1),
        step(2, 1.5),
        checkpoint(2),
        Event::Cancelled { step: 2 },
        started(1),
    ]);
    assert_eq!(view.last_checkpoint().map(|saved| saved.step), Some(1));
}

#[test]
fn an_event_that_changes_nothing_says_so() {
    let mut view = live(&[started(0), step(1, 2.0), step(2, 1.5)]);
    assert!(!view.apply(&step(2, 1.5)), "the same step again");
    assert!(!view.apply(&step(1, 9.0)), "an older step");
    assert_eq!(view.points(), [(1, 2.0), (2, 1.5)]);
    assert!(view.apply(&step(3, 1.0)));
    assert!(view.apply(&finished(3, 1.0)));
    assert!(
        !view.apply(&step(4, 0.5)),
        "nothing follows the end but a new start"
    );
    assert_eq!(view.status(), RunStatus::Finished);
    assert!(
        !view.apply(&started(3)),
        "a finished run is not resumed; its start again is a line read twice"
    );
    let mut cancelled = live(&[started(0), step(1, 2.0), Event::Cancelled { step: 1 }]);
    assert!(
        cancelled.apply(&started(1)),
        "after any other end a new start changes the view"
    );
}

#[test]
fn the_progress_is_the_share_of_the_steps_done() {
    let view = live(&[started(0), step(1, 2.0), step(2, 1.5), step(3, 1.0)]);
    assert!((view.progress(12) - 0.25).abs() < 1e-6);
    assert_eq!(view.progress(0), 0.0);
    assert_eq!(view.progress(2), 1.0, "never above 1");
    assert_eq!(RunView::default().progress(10), 0.0);
}

#[test]
fn the_time_left_follows_the_pace_of_the_steps() {
    let clock = ManualClock::new(1_000);
    let mut view = RunView::default().with_total_steps(100);
    assert_eq!(view.eta_ms(&clock), None, "no step yet");
    view.apply_timed(&started(0), &clock);
    clock.advance(500);
    view.apply_timed(&step(1, 2.0), &clock);
    assert_eq!(view.eta_ms(&clock), None, "one step is no pace");
    clock.advance(100);
    view.apply_timed(&step(2, 1.9), &clock);
    clock.advance(100);
    view.apply_timed(&step(3, 1.8), &clock);
    assert_eq!(view.eta_ms(&clock), Some(97 * 100));
    clock.advance(40);
    assert_eq!(view.eta_ms(&clock), Some(97 * 100 - 40));
    clock.advance(1_000_000);
    assert_eq!(
        view.eta_ms(&clock),
        None,
        "never negative, and no count-down to zero while 97 steps are left"
    );
}

#[test]
fn there_is_no_time_left_for_a_run_that_ended_or_has_no_total() {
    let clock = ManualClock::new(0);
    let mut view = RunView::default().with_total_steps(3);
    view.apply_timed(&started(0), &clock);
    for number in 1..=3 {
        clock.advance(10);
        view.apply_timed(&step(number, 1.0), &clock);
    }
    assert_eq!(view.eta_ms(&clock), Some(0), "all steps are done");
    view.apply_timed(&finished(3, 1.0), &clock);
    assert_eq!(view.eta_ms(&clock), None);
    let mut untold = RunView::default();
    untold.apply_timed(&started(0), &clock);
    clock.advance(10);
    untold.apply_timed(&step(1, 1.0), &clock);
    clock.advance(10);
    untold.apply_timed(&step(2, 1.0), &clock);
    assert_eq!(untold.eta_ms(&clock), None);
}

#[test]
fn a_resume_starts_the_pace_again() {
    let clock = ManualClock::new(0);
    let mut view = RunView::default().with_total_steps(10);
    view.apply_timed(&started(0), &clock);
    clock.advance(10);
    view.apply_timed(&step(1, 1.0), &clock);
    clock.advance(10);
    view.apply_timed(&step(2, 1.0), &clock);
    view.apply_timed(&started(1), &clock);
    assert_eq!(
        view.eta_ms(&clock),
        None,
        "the pace of the earlier part does not count"
    );
}

fn curve(losses: &[f64]) -> RunView {
    let mut view = RunView::default();
    view.apply(&started(0));
    for (index, value) in losses.iter().enumerate() {
        view.apply(&step(index as u64 + 1, *value));
    }
    view
}

#[test]
fn the_trend_compares_the_last_steps_with_the_ones_before() {
    assert_eq!(curve(&[]).trend(), None);
    assert_eq!(curve(&[1.0]).trend(), None);
    assert_eq!(curve(&[2.0, 1.0]).trend(), Some(Trend::Falling));
    assert_eq!(curve(&[1.0, 2.0]).trend(), Some(Trend::Rising));
    assert_eq!(curve(&[1.0, 1.001]).trend(), Some(Trend::Flat));
    let falling: Vec<f64> = (0..40).map(|n| 2.0 - f64::from(n) * 0.02).collect();
    assert_eq!(curve(&falling).trend(), Some(Trend::Falling));
    let mut rising_at_the_end: Vec<f64> = (0..40).map(|n| 2.0 - f64::from(n) * 0.02).collect();
    rising_at_the_end.extend((0..20).map(|n| 1.2 + f64::from(n) * 0.05));
    assert_eq!(curve(&rising_at_the_end).trend(), Some(Trend::Rising));
    assert_eq!(curve(&[0.0, 0.0, 0.0]).trend(), Some(Trend::Flat));
}

/// Every step learns from another batch, so a loss that stays where it is still goes up and
/// down. That is no direction, wherever the last steps happen to stand.
#[test]
fn the_ups_and_downs_of_a_level_loss_are_no_direction() {
    let up_and_down = |n: u32| ((f64::from(n) * 12.989_8 + 4.141_4).sin() * 43_758.545_3).fract();
    let level: Vec<f64> = (0..240).map(|n| 0.35 + 0.02 * up_and_down(n)).collect();
    let flat = level
        .chunks(60)
        .filter(|part| {
            let (earlier, recent) = part.split_at(30);
            loss_trend(earlier, recent) == Some(Trend::Flat)
        })
        .count();
    assert_eq!(flat, 4);
    let rising: Vec<f64> = level.iter().map(|loss| loss + 0.05).collect();
    assert_eq!(loss_trend(&level, &rising), Some(Trend::Rising));
    assert_eq!(loss_trend(&rising, &level), Some(Trend::Falling));
    assert_eq!(loss_trend(&[], &level), None);
    assert_eq!(loss_trend(&level, &[]), None);
}

/// After a long way down a loss creeps on, and its curve looks flat. The same small fall is much
/// for a run that came down a little only.
#[test]
fn a_fall_at_the_end_of_a_run_counts_beside_its_whole_fall() {
    let (earlier, recent) = ([0.40; 10], [0.37; 10]);
    assert_eq!(loss_trend(&earlier, &recent), Some(Trend::Falling));
    let at_end = |first| loss_trend_at_end(first, &earlier, &recent);
    assert_eq!(at_end(5.77), Some(Trend::Flat), "0.03 of 5.40");
    assert_eq!(at_end(0.97), Some(Trend::Falling), "0.03 of 0.60");
    // A loss that rises or stays does so whatever the way before.
    let rose = loss_trend_at_end(5.77, &recent, &earlier);
    assert_eq!(rose, Some(Trend::Rising));
    let stayed = loss_trend_at_end(0.97, &recent, &recent);
    assert_eq!(stayed, Some(Trend::Flat));
    assert_eq!(loss_trend_at_end(5.77, &[], &recent), None);
}

#[test]
fn the_summary_says_step_loss_and_trend() {
    let view = curve(&[0.5, 0.45, 0.412]).with_total_steps(2_000);
    assert_eq!(
        run_summary_text(&view),
        Msg::new("run_summary.step_total_falling")
            .with("step", count(3))
            .with("total", count(2_000))
            .with("loss", loss(0.412, 3))
    );
    let view = curve(&[0.4, 0.5]);
    assert_eq!(
        run_summary_text(&view),
        Msg::new("run_summary.step_rising")
            .with("step", count(2))
            .with("loss", loss(0.5, 3))
    );
    let view = curve(&[0.4, 0.4]).with_total_steps(10);
    assert_eq!(run_summary_text(&view).key(), "run_summary.step_total_flat");
    let view = curve(&[0.4]).with_total_steps(10);
    assert_eq!(
        run_summary_text(&view),
        Msg::new("run_summary.step_total_single")
            .with("step", count(1))
            .with("total", count(10))
            .with("loss", loss(0.4, 3))
    );
    assert_eq!(
        run_summary_text(&curve(&[0.4])).key(),
        "run_summary.step_single"
    );
}

#[test]
fn the_summary_of_a_run_without_a_step_says_so() {
    assert_eq!(
        run_summary_text(&RunView::default()),
        Msg::new("run_summary.no_steps")
    );
    assert_eq!(
        run_summary_text(&live(&[started(0)])),
        Msg::new("run_summary.no_steps")
    );
}

#[test]
fn the_summary_of_the_end_of_a_run_says_how_it_ended() {
    let view = live(&[started(0), step(1, 2.0), step(2, 0.25), finished(2, 0.25)]);
    assert_eq!(
        run_summary_text(&view),
        Msg::new("run_finished")
            .with("count", count(2))
            .with("loss", loss(0.25, 3))
    );
    let view = live(&[started(0), step(1, 2.0), failed(1)]);
    assert_eq!(
        run_summary_text(&view),
        Msg::new("run_summary.failed")
            .with("step", count(1))
            .with("code", Arg::Code("EL-ENG-401".to_owned()))
    );
    let view = live(&[started(0), step(1, 2.0), Event::Cancelled { step: 1 }]);
    assert_eq!(
        run_summary_text(&view),
        Msg::new("run_summary.cancelled").with("step", count(1))
    );
}

#[test]
fn the_loss_is_written_with_about_three_significant_digits() {
    let decimals = |value: f64| {
        let message = run_summary_text(&curve(&[value]));
        message
            .args()
            .iter()
            .find_map(|(name, arg)| match arg {
                Arg::Float { decimals, .. } if name == "loss" => Some(*decimals),
                _ => None,
            })
            .unwrap()
    };
    assert_eq!(decimals(0.412), 3);
    assert_eq!(decimals(2.0), 2);
    assert_eq!(decimals(12.34), 1);
    assert_eq!(decimals(123.4), 0);
    assert_eq!(decimals(98_765.0), 0);
    assert_eq!(decimals(0.0412), 4);
    assert_eq!(decimals(0.000_412), 6);
    assert_eq!(decimals(0.0), 3);
    assert_eq!(decimals(1e-30), 8, "never more than eight digits");
}
