//! Input nobody should trust: garbage, extremes and size. Every case ends in a value or an
//! error with a code, never in a panic and never in a hang.

mod common;

use common::*;
use easylabs_compare::{
    CompareError, CurveOptions, CurvePoint, LossCurve, RunHistory, Smoothing, parse_event_log,
    summarize,
};
use easylabs_ir::Event;
use std::time::{Duration, Instant};

/// A small deterministic generator, so a failing case can be reproduced.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        self.0 >> 33
    }
}

#[test]
fn random_bytes_never_panic_the_reader() {
    let mut rng = Rng(7);
    for round in 0..3_000 {
        let length = (rng.next() % 200) as usize;
        let bytes: Vec<u8> = (0..length).map(|_| (rng.next() % 256) as u8).collect();
        match parse_event_log(&bytes, &compare_limits()) {
            Ok(log) => {
                let _ = summarize(&log, &manifest("run-a"), None, &compare_limits());
            }
            Err(error) => assert!(error.code().starts_with("EL-CMP-"), "round {round}"),
        }
    }
}

#[test]
fn damaged_event_lines_never_panic_the_summary() {
    let valid = [
        r#"{"event":"started","schema_version":1,"run_id":"run-a","step":0,"device":"cpu"}"#,
        r#"{"event":"step","step":1,"loss":2.5,"learning_rate":0.1}"#,
        r#"{"event":"step","step":2,"loss":-1e308,"learning_rate":0.0}"#,
        r#"{"event":"step","step":18446744073709551615,"loss":1e-320,"learning_rate":-0.0}"#,
        r#"{"event":"checkpoint","step":3,"file":"a/b","sha256":"00"}"#,
        r#"{"event":"finished","step":3,"loss":0.5}"#,
        r#"{"event":"failed","step":3,"code":"","message":"\u0000\u001b[31m"}"#,
        r#"{"event":"cancelled","step":0}"#,
        r#"{"event":"started","schema_version":1,"run_id":"run-a","step":1,"device":"gpu"}"#,
        r#"{"event":"step","step":1,"loss":1e999,"learning_rate":0.1}"#,
        r#"{"event":"step","step":1,"loss":null,"learning_rate":0.1}"#,
        r#"{"event":"step","step":-1,"loss":1.0,"learning_rate":0.1}"#,
        "",
        "{",
    ];
    let mut rng = Rng(99);
    for round in 0..3_000 {
        let count = 1 + (rng.next() % 8) as usize;
        let mut text = String::new();
        for _ in 0..count {
            text.push_str(valid[(rng.next() % valid.len() as u64) as usize]);
            text.push('\n');
        }
        if rng.next().is_multiple_of(4) {
            text.push_str(r#"{"event":"ste"#);
        }
        match parse_event_log(text.as_bytes(), &compare_limits()) {
            Ok(log) => match summarize(&log, &manifest("run-a"), None, &compare_limits()) {
                Ok(summary) => assert_eq!(summary.run_id, "run-a"),
                Err(error) => assert!(error.code().starts_with("EL-CMP-"), "round {round}"),
            },
            Err(error) => assert!(error.code().starts_with("EL-CMP-"), "round {round}"),
        }
    }
}

#[test]
fn the_largest_step_counts_and_extreme_values_are_handled() {
    let events = vec![
        started("run-a", 0),
        step(1, -1e308, 0.0),
        step(u64::MAX - 1, 1e-320, -0.0),
        step(u64::MAX, 5.0, 1e300),
    ];
    let history =
        RunHistory::from_log(&log(events), &manifest("run-a"), None, &compare_limits()).unwrap();
    assert_eq!(history.summary.steps_done, u64::MAX);
    assert_eq!(history.summary.best_loss.unwrap().value, -1e308);
    let curve = history.curve();
    let middle = curve.value_at(u64::MAX / 2).unwrap();
    assert!(middle.value.is_finite() && !middle.exact);
    // The area of such a curve overflows a float; callers check it and report an error.
    assert!(!curve.area(1, u64::MAX).unwrap().is_finite());
}

#[test]
fn a_value_between_two_huge_values_of_opposite_sign_stays_finite() {
    let curve = LossCurve::new(vec![
        CurvePoint {
            step: 1,
            value: -f64::MAX,
        },
        CurvePoint {
            step: 3,
            value: f64::MAX,
        },
    ])
    .unwrap();
    assert_eq!(curve.value_at(2).unwrap().value, 0.0);
}

#[test]
fn a_huge_log_is_summed_up_in_one_pass_and_thinned_for_display() {
    let count = 300_000_u64;
    let mut events = vec![started("run-a", 0)];
    events.extend((1..=count).map(|at| step(at, 1.0 + (at % 17) as f64, 0.1)));
    // The end event carries the loss of the last step, as the format says.
    events.push(Event::Finished {
        step: count,
        loss: 1.0 + (count % 17) as f64,
    });
    let mut limits = compare_limits();
    limits.max_events = events.len();
    let begun = Instant::now();
    let history =
        RunHistory::from_log(&raw_log(events), &manifest("run-a"), None, &limits).unwrap();
    assert_eq!(history.summary.loss_points, count);
    let points = history
        .curve_points(&CurveOptions {
            smoothing: Smoothing::MovingAverage { window: 5_000 },
            max_points: Some(500),
        })
        .unwrap();
    assert!(points.len() <= 500);
    assert!(
        begun.elapsed() < Duration::from_secs(30),
        "took {:?}",
        begun.elapsed()
    );
}

#[test]
fn a_window_or_span_beyond_the_curve_is_fine() {
    let curve = LossCurve::new(
        (1..=10)
            .map(|step| CurvePoint {
                step,
                value: step as f64,
            })
            .collect(),
    )
    .unwrap();
    let wide = curve
        .smoothed(&Smoothing::MovingAverage { window: usize::MAX })
        .unwrap();
    assert_eq!(wide.points().last().unwrap().value, 5.5);
    let long = curve
        .smoothed(&Smoothing::Exponential { span: usize::MAX })
        .unwrap();
    assert!(long.points().iter().all(|point| point.value.is_finite()));
    // A span beyond the curve weighs every point alike: the running mean, not the first
    // value held on.
    let last = long.points().last().unwrap().value;
    assert!((last - 5.5).abs() <= 1e-12, "{last}");
}

#[test]
fn the_limit_on_events_is_the_callers() {
    let events = complete_events("run-a", &[3.0, 2.0, 1.0]);
    let mut limits = compare_limits();
    limits.max_events = 0;
    let error = summarize(&log(events), &manifest("run-a"), None, &limits).unwrap_err();
    assert!(matches!(error, CompareError::TooManyEvents { .. }));
}

#[test]
fn every_error_has_its_own_stable_code() {
    // The codes of the errors that can be made without special input; the others are
    // covered next to the behaviour that raises them.
    let samples = [
        CompareError::EmptyLog,
        CompareError::LogTooLarge {
            found: 2,
            maximum: 1,
        },
        CompareError::TooManyEvents {
            found: 2,
            maximum: 1,
        },
        CompareError::NonFinite {
            event: 1,
            field: "loss",
        },
        CompareError::StepsNotIncreasing {
            event: 1,
            previous: 2,
            found: 1,
        },
        CompareError::ResumeAhead {
            event: 1,
            found: 2,
            reached: 1,
        },
        CompareError::BeyondPlan {
            event: 1,
            found: 2,
            planned: 1,
        },
        CompareError::RunIdMismatch {
            expected: "a".into(),
            found: "b".into(),
        },
        CompareError::PinMismatch { what: "recipe" },
        CompareError::GraphTooLarge {
            found: 2,
            maximum: 1,
        },
        CompareError::DuplicateNode { node: "a".into() },
        CompareError::InvalidSmoothing { reason: "x" },
        CompareError::InvalidPointBudget {
            found: 1,
            minimum: 4,
        },
        CompareError::InvalidCurve {
            point: 1,
            reason: "x",
        },
        CompareError::InvalidOption {
            option: "x",
            reason: "y",
        },
        CompareError::TooFewVariants { found: 1 },
        CompareError::TooManyVariants {
            found: 2,
            maximum: 1,
        },
        CompareError::TooManyRuns {
            found: 2,
            maximum: 1,
        },
        CompareError::EmptyVariant { label: "a".into() },
        CompareError::InvalidLabel { label: "a".into() },
        CompareError::DuplicateRun { run_id: "a".into() },
        CompareError::NotFiniteResult { what: "x" },
        CompareError::Statistics { reason: "x" },
        CompareError::Serialize { detail: "x".into() },
        CompareError::NoSpread { group: "x" },
        CompareError::ConflictingEndLoss {
            event: 1,
            step: 1,
            step_loss: 1.0,
            end_loss: 2.0,
        },
    ];
    let mut codes: Vec<&str> = samples.iter().map(CompareError::code).collect();
    let count = codes.len();
    codes.sort_unstable();
    codes.dedup();
    assert_eq!(codes.len(), count, "two errors share a code");
    for error in &samples {
        assert!(error.code().starts_with("EL-CMP-"));
        assert!(!error.to_string().is_empty());
    }
}
