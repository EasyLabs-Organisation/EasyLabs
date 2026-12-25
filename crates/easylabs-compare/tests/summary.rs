//! Run summaries from an event log and a manifest.

mod common;

use common::*;
use easylabs_compare::{
    CompareError, CurveOptions, CurvePoint, RunHistory, RunState, SegmentEnd, Smoothing,
    parse_event_log, read_event_log, summarize,
};
use easylabs_ir::{Event, EventLog};
use std::fs;

fn point(step: u64, value: f64) -> CurvePoint {
    CurvePoint { step, value }
}

fn summary_of(events: Vec<Event>) -> easylabs_compare::RunSummary {
    summarize(&log(events), &manifest("run-a"), None, &compare_limits()).unwrap()
}

#[test]
fn a_finished_run_is_summed_up() {
    let mut events = vec![started("run-a", 0)];
    events.extend(steps_from(1, &[2.0, 1.5, 1.0]));
    events.push(checkpoint(3));
    events.extend(steps_from(4, &[1.2, 0.8]));
    events.push(checkpoint(5));
    events.push(Event::Finished { step: 5, loss: 0.8 });
    let summary = summarize(&log(events), &manifest("run-a"), Some(5), &compare_limits()).unwrap();
    assert_eq!(summary.run_id, "run-a");
    assert_eq!(summary.state, RunState::Finished);
    assert_eq!(summary.planned_steps, Some(5));
    assert_eq!(summary.steps_done, 5);
    assert_eq!(summary.first_loss, Some(point(1, 2.0)));
    assert_eq!(summary.last_loss, Some(point(5, 0.8)));
    assert_eq!(summary.best_loss, Some(point(5, 0.8)));
    assert_eq!(summary.last_learning_rate, Some(0.1 / 5.0));
    assert_eq!(summary.loss_points, 5);
    let at: Vec<u64> = summary.checkpoints.iter().map(|item| item.step).collect();
    assert_eq!(at, [3, 5]);
    assert_eq!(
        summary.checkpoints[0].file,
        "checkpoints/step-3.safetensors"
    );
    assert_eq!(summary.segments.len(), 1);
    assert_eq!(summary.segments[0].end, SegmentEnd::Finished);
    assert_eq!(summary.resumes, 0);
    assert_eq!(summary.redone_steps, 0);
    assert!(!summary.torn_tail);
    assert!(summary.failure.is_none());
    assert_eq!(summary.device, "cpu");
    assert_eq!(summary.engine.name, "burn");
}

#[test]
fn the_best_loss_is_the_lowest_with_its_step() {
    let summary = summary_of(complete_events("run-a", &[2.0, 0.5, 1.0, 0.5, 0.9]));
    assert_eq!(summary.best_loss, Some(point(2, 0.5)));
    assert_eq!(summary.last_loss, Some(point(5, 0.9)));
}

#[test]
fn a_failed_run_keeps_its_curve_and_says_why_it_stopped() {
    let mut events = vec![started("run-a", 0)];
    events.extend(steps_from(1, &[2.0, 1.5, 1.0]));
    events.push(Event::Failed {
        step: 3,
        code: "EL-ENG-404".into(),
        message: "the loss is not finite".into(),
    });
    let summary = summary_of(events);
    assert_eq!(summary.state, RunState::Failed);
    assert_eq!(summary.steps_done, 3);
    assert_eq!(summary.loss_points, 3);
    let failure = summary.failure.unwrap();
    assert_eq!(failure.step, 3);
    assert_eq!(failure.code, "EL-ENG-404");
    assert_eq!(failure.message, "the loss is not finite");
    assert_eq!(summary.segments[0].end, SegmentEnd::Failed);
}

#[test]
fn a_cancelled_run_is_marked_cancelled() {
    let mut events = vec![started("run-a", 0)];
    events.extend(steps_from(1, &[2.0, 1.5, 1.0, 0.9]));
    events.push(checkpoint(4));
    events.push(Event::Cancelled { step: 4 });
    let summary = summary_of(events);
    assert_eq!(summary.state, RunState::Cancelled);
    assert_eq!(summary.steps_done, 4);
    assert_eq!(summary.checkpoints.len(), 1);
    assert_eq!(summary.segments[0].end, SegmentEnd::Cancelled);
}

#[test]
fn a_log_without_an_end_is_incomplete() {
    let mut events = vec![started("run-a", 0)];
    events.extend(steps_from(1, &[2.0, 1.5]));
    let summary = summary_of(events);
    assert_eq!(summary.state, RunState::Incomplete);
    assert_eq!(summary.steps_done, 2);
    assert_eq!(summary.segments[0].end, SegmentEnd::Open);
    assert!(!summary.torn_tail);
}

#[test]
fn a_start_without_steps_has_no_losses() {
    let summary = summary_of(vec![started("run-a", 0)]);
    assert_eq!(summary.steps_done, 0);
    assert_eq!(summary.first_loss, None);
    assert_eq!(summary.last_loss, None);
    assert_eq!(summary.best_loss, None);
    assert_eq!(summary.last_learning_rate, None);
    assert_eq!(summary.loss_points, 0);
}

#[test]
fn a_resumed_run_shows_where_it_was_interrupted_and_what_was_done_twice() {
    // First go: steps 1 to 6, a checkpoint at 4, then the worker died without a word.
    let mut events = vec![started("run-a", 0)];
    events.extend(steps_from(1, &[5.0, 4.0, 3.0, 2.0]));
    events.push(checkpoint(4));
    events.extend(steps_from(5, &[9.0, 9.0]));
    // Second go: resumed at the checkpoint; steps 5 and 6 are done again, with other values.
    events.push(started("run-a", 4));
    events.extend(steps_from(5, &[1.8, 1.7, 1.6, 1.5]));
    events.push(Event::Finished { step: 8, loss: 1.5 });
    let summary = summary_of(events);
    assert_eq!(summary.state, RunState::Finished);
    assert_eq!(summary.steps_done, 8);
    assert_eq!(summary.resumes, 1);
    assert_eq!(summary.segments.len(), 2);
    assert_eq!(summary.segments[0].started_at_step, 0);
    assert_eq!(summary.segments[0].last_step, 6);
    assert_eq!(summary.segments[0].end, SegmentEnd::Interrupted);
    assert_eq!(summary.segments[1].started_at_step, 4);
    assert_eq!(summary.segments[1].last_step, 8);
    assert_eq!(summary.segments[1].end, SegmentEnd::Finished);
    assert_eq!(summary.redone_steps, 2);
    assert_eq!(summary.discarded_points, 2);
    assert_eq!(summary.loss_points, 8);
    // The two values of the first go that were done again do not count, neither as the
    // last loss nor in the curve.
    assert_eq!(summary.best_loss, Some(point(8, 1.5)));
    let history = RunHistory::from_log(
        &log({
            let mut events = vec![started("run-a", 0)];
            events.extend(steps_from(1, &[5.0, 4.0, 3.0, 2.0, 9.0, 9.0]));
            events.push(started("run-a", 4));
            events.extend(steps_from(5, &[1.8, 1.7]));
            events
        }),
        &manifest("run-a"),
        None,
        &compare_limits(),
    )
    .unwrap();
    let values: Vec<f64> = history.curve().points().iter().map(|p| p.value).collect();
    assert_eq!(values, [5.0, 4.0, 3.0, 2.0, 1.8, 1.7]);
}

#[test]
fn a_run_cancelled_and_resumed_names_the_cancellation() {
    let mut events = vec![started("run-a", 0)];
    events.extend(steps_from(1, &[3.0, 2.0, 1.0]));
    events.push(checkpoint(3));
    events.push(Event::Cancelled { step: 3 });
    events.push(started("run-a", 3));
    events.extend(steps_from(4, &[0.9]));
    events.push(Event::Failed {
        step: 4,
        code: "EL-ENG-401".into(),
        message: "device lost".into(),
    });
    events.push(started("run-a", 3));
    events.extend(steps_from(4, &[0.8, 0.7]));
    let summary = summary_of(events);
    assert_eq!(summary.resumes, 2);
    let ends: Vec<SegmentEnd> = summary.segments.iter().map(|s| s.end).collect();
    assert_eq!(
        ends,
        [SegmentEnd::Cancelled, SegmentEnd::Failed, SegmentEnd::Open]
    );
    assert_eq!(summary.state, RunState::Incomplete);
    assert_eq!(summary.redone_steps, 1);
}

#[test]
fn a_torn_last_line_is_reported_and_not_read() {
    let mut bytes: Vec<u8> = Vec::new();
    for event in [started("run-a", 0)]
        .into_iter()
        .chain(steps_from(1, &[2.0, 1.0, 0.5]))
    {
        bytes.extend(event.to_line().unwrap().into_bytes());
    }
    bytes.extend_from_slice(br#"{"event":"step","step":4,"lo"#);
    let torn = EventLog::parse(&bytes).unwrap();
    let summary = summarize(&torn, &manifest("run-a"), None, &compare_limits()).unwrap();
    assert!(summary.torn_tail);
    assert_eq!(summary.state, RunState::Incomplete);
    assert_eq!(summary.steps_done, 3);
    assert_eq!(summary.last_loss, Some(point(3, 0.5)));
}

#[test]
fn a_torn_tail_after_the_end_still_makes_the_run_incomplete() {
    let mut bytes: Vec<u8> = Vec::new();
    for event in complete_events("run-a", &[2.0, 1.0]) {
        bytes.extend(event.to_line().unwrap().into_bytes());
    }
    bytes.extend_from_slice(br#"{"event":"started","sch"#);
    let torn = EventLog::parse(&bytes).unwrap();
    let summary = summarize(&torn, &manifest("run-a"), None, &compare_limits()).unwrap();
    assert!(summary.torn_tail);
    assert_eq!(summary.state, RunState::Incomplete);
}

#[test]
fn an_empty_log_is_refused() {
    for bytes in [&b""[..], &br#"{"event":"started","sch"#[..]] {
        let empty = EventLog::parse(bytes).unwrap();
        let error = summarize(&empty, &manifest("run-a"), None, &compare_limits()).unwrap_err();
        assert_eq!(error, CompareError::EmptyLog);
        assert_eq!(error.code(), "EL-CMP-001");
    }
}

#[test]
fn steps_that_run_backwards_or_repeat_are_refused() {
    let cases = [
        // a repeated step
        vec![
            started("run-a", 0),
            step(1, 1.0, 0.1),
            step(2, 1.0, 0.1),
            step(2, 1.0, 0.1),
        ],
        // a step that goes back
        vec![
            started("run-a", 0),
            step(1, 1.0, 0.1),
            step(3, 1.0, 0.1),
            step(2, 1.0, 0.1),
        ],
        // a first step that is not above the start
        vec![started("run-a", 4), step(4, 1.0, 0.1)],
        // a checkpoint behind the last step
        vec![
            started("run-a", 0),
            step(1, 1.0, 0.1),
            step(2, 1.0, 0.1),
            checkpoint(1),
        ],
        // an end behind the last step
        vec![
            started("run-a", 0),
            step(1, 1.0, 0.1),
            step(2, 1.0, 0.1),
            Event::Cancelled { step: 1 },
        ],
    ];
    for events in cases {
        let error =
            summarize(&log(events), &manifest("run-a"), None, &compare_limits()).unwrap_err();
        assert!(
            matches!(error, CompareError::StepsNotIncreasing { .. }),
            "{error}"
        );
        assert_eq!(error.code(), "EL-CMP-005");
    }
}

#[test]
fn the_error_for_backward_steps_names_the_event() {
    let events = vec![
        started("run-a", 0),
        step(1, 1.0, 0.1),
        step(3, 1.0, 0.1),
        step(2, 1.0, 0.1),
    ];
    let error = summarize(&log(events), &manifest("run-a"), None, &compare_limits()).unwrap_err();
    assert_eq!(
        error,
        CompareError::StepsNotIncreasing {
            event: 4,
            previous: 3,
            found: 2
        }
    );
}

#[test]
fn a_run_cannot_resume_beyond_the_step_it_reached() {
    let mut events = vec![started("run-a", 0)];
    events.extend(steps_from(1, &[2.0, 1.0, 0.5]));
    events.push(started("run-a", 5));
    let error = summarize(&log(events), &manifest("run-a"), None, &compare_limits()).unwrap_err();
    assert_eq!(
        error,
        CompareError::ResumeAhead {
            event: 5,
            found: 5,
            reached: 3
        }
    );
    assert_eq!(error.code(), "EL-CMP-006");
}

#[test]
fn numbers_that_are_not_finite_are_refused() {
    let cases = [
        (vec![started("run-a", 0), step(1, f64::NAN, 0.1)], "loss"),
        (
            vec![started("run-a", 0), step(1, f64::INFINITY, 0.1)],
            "loss",
        ),
        (
            vec![started("run-a", 0), step(1, 1.0, f64::NEG_INFINITY)],
            "learning_rate",
        ),
        (
            vec![
                started("run-a", 0),
                step(1, 1.0, 0.1),
                Event::Finished {
                    step: 1,
                    loss: f64::NAN,
                },
            ],
            "loss",
        ),
    ];
    for (events, field) in cases {
        let error = summarize(
            &raw_log(events),
            &manifest("run-a"),
            None,
            &compare_limits(),
        )
        .unwrap_err();
        assert!(
            matches!(&error, CompareError::NonFinite { field: found, .. } if *found == field),
            "{error}"
        );
        assert_eq!(error.code(), "EL-CMP-004");
    }
}

#[test]
fn a_step_beyond_the_plan_is_refused() {
    let events = complete_events("run-a", &[3.0, 2.0, 1.0]);
    let error =
        summarize(&log(events), &manifest("run-a"), Some(2), &compare_limits()).unwrap_err();
    assert!(matches!(
        error,
        CompareError::BeyondPlan {
            found: 3,
            planned: 2,
            ..
        }
    ));
    assert_eq!(error.code(), "EL-CMP-007");
}

#[test]
fn a_log_of_another_run_is_refused() {
    let events = complete_events("run-b", &[3.0, 2.0]);
    let error = summarize(&log(events), &manifest("run-a"), None, &compare_limits()).unwrap_err();
    assert_eq!(
        error,
        CompareError::RunIdMismatch {
            expected: "run-a".into(),
            found: "run-b".into()
        }
    );
    assert_eq!(error.code(), "EL-CMP-008");
}

#[test]
fn a_log_with_too_many_events_is_refused() {
    let events = complete_events("run-a", &[3.0, 2.0, 1.0]);
    let count = events.len();
    let mut limits = compare_limits();
    limits.max_events = count - 1;
    let error = summarize(&log(events.clone()), &manifest("run-a"), None, &limits).unwrap_err();
    assert_eq!(
        error,
        CompareError::TooManyEvents {
            found: count,
            maximum: count - 1
        }
    );
    limits.max_events = count;
    assert!(summarize(&log(events), &manifest("run-a"), None, &limits).is_ok());
}

#[test]
fn a_log_is_read_within_the_limit_the_caller_states() {
    let bytes: Vec<u8> = complete_events("run-a", &[3.0, 2.0])
        .iter()
        .flat_map(|event| event.to_line().unwrap().into_bytes())
        .collect();
    let mut limits = compare_limits();
    assert!(parse_event_log(&bytes, &limits).is_ok());
    limits.max_log_bytes = bytes.len() as u64 - 1;
    let error = parse_event_log(&bytes, &limits).unwrap_err();
    assert_eq!(error.code(), "EL-CMP-002");

    let folder = std::env::temp_dir().join(format!("easylabs-compare-log-{}", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
    let file = folder.join("events.jsonl");
    fs::write(&file, &bytes).unwrap();
    limits.max_log_bytes = bytes.len() as u64;
    assert_eq!(read_event_log(&file, &limits).unwrap().events.len(), 5);
    limits.max_log_bytes = 10;
    let too_large = read_event_log(&file, &limits).unwrap_err();
    assert_eq!(
        too_large,
        CompareError::LogTooLarge {
            found: bytes.len() as u64,
            maximum: 10
        }
    );
    assert_eq!(
        read_event_log(&folder.join("missing.jsonl"), &compare_limits())
            .unwrap_err()
            .code(),
        "EL-CMP-026"
    );
    fs::write(&file, b"this is not an event\n").unwrap();
    assert_eq!(
        read_event_log(&file, &compare_limits()).unwrap_err().code(),
        "EL-CMP-027"
    );
    fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn a_log_with_a_line_that_is_not_an_event_is_refused_with_a_code() {
    let error = parse_event_log(b"{\"event\":\"step\"}\n", &compare_limits()).unwrap_err();
    assert!(matches!(error, CompareError::Event(_)));
    assert_eq!(error.code(), "EL-CMP-027");
}

#[test]
fn the_curve_is_smoothed_and_then_thinned_for_display() {
    let events = complete_events("run-a", &[5.0, 3.0, 9.0, 4.0, 4.0, 2.0, 8.0, 6.0, 7.0, 1.0]);
    let history =
        RunHistory::from_log(&log(events), &manifest("run-a"), None, &compare_limits()).unwrap();
    let raw = history.curve_points(&CurveOptions::none()).unwrap();
    assert_eq!(raw.len(), 10);
    // Thinned without smoothing; the hand calculation is in tests/curve.rs.
    let thinned = history
        .curve_points(&CurveOptions {
            smoothing: Smoothing::None,
            max_points: Some(6),
        })
        .unwrap();
    let steps: Vec<u64> = thinned.iter().map(|p| p.step).collect();
    assert_eq!(steps, [1, 3, 10]);
    // Moving average over two points: 5, 4, 6, 6.5, 4, 3, 5, 7, 6.5, 4. A budget of 6 is one
    // section of ten: first 5 (step 1), lowest 3 (step 6), highest 7 (step 8), last 4
    // (step 10). A budget of 8 is two sections of five: steps 1..5 hold 5, 4, 6, 6.5, 4
    // (first 5, lowest 4 at step 2, highest 6.5 at step 4, last 4 at step 5) and steps
    // 6..10 hold 3, 5, 7, 6.5, 4 (first and lowest 3 at step 6, highest 7 at step 8, last
    // 4 at step 10).
    let smoothed_and_thinned = |budget| {
        let points = history
            .curve_points(&CurveOptions {
                smoothing: Smoothing::MovingAverage { window: 2 },
                max_points: Some(budget),
            })
            .unwrap();
        points
            .iter()
            .map(|p| (p.step, p.value))
            .collect::<Vec<(u64, f64)>>()
    };
    assert_eq!(
        smoothed_and_thinned(6),
        [(1, 5.0), (6, 3.0), (8, 7.0), (10, 4.0)]
    );
    assert_eq!(
        smoothed_and_thinned(8),
        [
            (1, 5.0),
            (2, 4.0),
            (4, 6.5),
            (5, 4.0),
            (6, 3.0),
            (8, 7.0),
            (10, 4.0)
        ]
    );
}
