//! The numbers of a comparison: losses at the same step, areas, leaders, sparse logs, smoothing.

mod common;

use common::*;
use easylabs_compare::{CompareOptions, ScoreKind, Smoothing, Variant, compare};
#[test]
fn losses_at_the_same_step_and_the_area_under_each_curve_are_listed() {
    let a = single("A", &with_lr(0.001), &[4.0, 3.0, 2.0, 1.0]);
    let b = single("B", &with_lr(0.003), &[4.0, 2.0, 1.0, 0.5]);
    let mut options = CompareOptions::standard();
    options.at_steps = vec![2, 3];
    let comparison = compare(&[a, b], &options, &compare_limits()).unwrap();
    let results = comparison.results.as_ref().unwrap();
    let rows: Vec<(u64, Vec<f64>)> = results
        .at_steps
        .iter()
        .map(|row| {
            (
                row.step,
                row.values.iter().map(|v| v.mean.unwrap()).collect(),
            )
        })
        .collect();
    // The steps asked for, and always the last step all runs have.
    assert_eq!(
        rows,
        [
            (2, vec![3.0, 2.0]),
            (3, vec![2.0, 1.0]),
            (4, vec![1.0, 0.5])
        ]
    );
    // Steps 1 to 4. A: (4+3)/2 + (3+2)/2 + (2+1)/2 = 7.5, mean 2.5.
    // B: (4+2)/2 + (2+1)/2 + (1+.5)/2 = 5.25, mean 1.75.
    let find = |variant: &str| {
        results
            .run_scores
            .iter()
            .find(|s| s.variant == variant)
            .unwrap()
    };
    assert_eq!(find("A").area, Some(7.5));
    assert_eq!(find("A").mean_loss, Some(2.5));
    assert_eq!(find("B").area, Some(5.25));
    assert_eq!(find("B").mean_loss, Some(1.75));
    assert_eq!(find("A").final_loss, 1.0);
    assert!(!find("A").final_interpolated);
}

#[test]
fn a_step_that_no_run_reached_has_no_value() {
    let a = single("A", &with_lr(0.001), &[4.0, 3.0, 2.0, 1.0]);
    let b = single("B", &with_lr(0.003), &[4.0, 2.0, 1.0, 0.5]);
    let mut options = CompareOptions::standard();
    options.at_steps = vec![0, 9];
    let comparison = compare(&[a, b], &options, &compare_limits()).unwrap();
    let rows = &comparison.results.as_ref().unwrap().at_steps;
    let steps: Vec<u64> = rows.iter().map(|row| row.step).collect();
    assert_eq!(steps, [0, 4, 9]);
    assert!(rows[0].values.iter().all(|v| v.mean.is_none()));
    assert!(rows[2].values.iter().all(|v| v.mean.is_none()));
    assert!(rows[1].values.iter().all(|v| v.mean.is_some()));
}

#[test]
fn who_leads_at_which_step_follows_the_curves() {
    // Step 1: equal. Step 2: B (2 < 3). Step 3: A (2 < 2.5). Step 4: B (.5 < 1).
    let a = single("A", &with_lr(0.001), &[4.0, 3.0, 2.0, 1.0]);
    let b = single("B", &with_lr(0.003), &[4.0, 2.0, 2.5, 0.5]);
    let comparison = run_compare(&[a, b]);
    let results = comparison.results.as_ref().unwrap();
    let spans: Vec<(u64, u64, Option<&str>)> = results
        .leaders
        .iter()
        .map(|span| (span.from_step, span.to_step, span.leader.as_deref()))
        .collect();
    assert_eq!(
        spans,
        [
            (1, 1, None),
            (2, 2, Some("B")),
            (3, 3, Some("A")),
            (4, 4, Some("B"))
        ]
    );
    assert_eq!(results.lead_changes, 3);
}

#[test]
fn a_lead_that_holds_is_one_span_and_groups_lead_by_their_mean() {
    // A has two runs: means 3, 3, 2, 2. B is one run: 3, 2.5, 2.5, 2.5.
    // Step 1 equal; step 2 B; steps 3 and 4 A.
    let mut a = single("A", &with_lr(0.001), &[4.0, 3.0, 2.0, 1.0]);
    let mut second = with_lr(0.001);
    second.seed = 2;
    a.runs
        .push(record("A-run-2", &second, &graph(), &[2.0, 3.0, 2.0, 3.0]));
    let b = single("B", &with_lr(0.003), &[3.0, 2.5, 2.5, 2.5]);
    let comparison = run_compare(&[a, b]);
    let spans: Vec<(u64, u64, Option<&str>)> = comparison
        .results
        .as_ref()
        .unwrap()
        .leaders
        .iter()
        .map(|span| (span.from_step, span.to_step, span.leader.as_deref()))
        .collect();
    assert_eq!(spans, [(1, 1, None), (2, 2, Some("B")), (3, 4, Some("A"))]);
}

#[test]
fn runs_that_log_other_steps_are_compared_on_a_straight_line_between_points() {
    let recipe = {
        let mut recipe = with_lr(0.001);
        recipe.steps = 40;
        recipe
    };
    let events = |run: &str, points: &[(u64, f64)]| {
        let mut events = vec![started(run, 0)];
        events.extend(points.iter().map(|(at, loss)| step(*at, *loss, 0.1)));
        events
    };
    let a = record_events(
        "a",
        &recipe,
        &graph(),
        events("a", &[(10, 3.0), (20, 2.0), (40, 0.0)]),
    );
    let b = record_events(
        "b",
        &recipe,
        &graph(),
        events("b", &[(10, 3.0), (30, 1.0), (40, 1.0)]),
    );
    let mut options = CompareOptions::standard();
    options.at_steps = vec![30];
    let comparison = compare(
        &[
            Variant {
                label: "A".into(),
                runs: vec![a],
            },
            Variant {
                label: "B".into(),
                runs: vec![b],
            },
        ],
        &options,
        &compare_limits(),
    )
    .unwrap();
    let results = comparison.results.as_ref().unwrap();
    assert_eq!(
        (results.first_common_step, results.last_common_step),
        (10, 40)
    );
    let at_30 = &results.at_steps[0];
    assert_eq!(at_30.step, 30);
    assert_eq!(
        (at_30.values[0].mean, at_30.values[0].interpolated),
        (Some(1.0), true)
    );
    assert_eq!(
        (at_30.values[1].mean, at_30.values[1].interpolated),
        (Some(1.0), false)
    );
    // A: 10..20 (3+2)/2*10 = 25, 20..40 (2+0)/2*20 = 20, area 45, mean 1.5.
    // B: 10..30 (3+1)/2*20 = 40, 30..40 (1+1)/2*10 = 10, area 50, mean 5/3.
    let find = |variant: &str| {
        results
            .run_scores
            .iter()
            .find(|s| s.variant == variant)
            .unwrap()
    };
    assert_eq!(find("A").area, Some(45.0));
    assert_eq!(find("A").mean_loss, Some(1.5));
    assert_eq!(find("B").area, Some(50.0));
    // Leaders are told only where every run has a point of its own: steps 10 and 40.
    let spans: Vec<(u64, u64, Option<&str>)> = results
        .leaders
        .iter()
        .map(|span| (span.from_step, span.to_step, span.leader.as_deref()))
        .collect();
    assert_eq!(spans, [(10, 10, None), (40, 40, Some("A"))]);
}

#[test]
fn smoothing_is_applied_before_the_values_are_read() {
    let a = single("A", &with_lr(0.001), &[4.0, 3.0, 2.0, 1.0]);
    let b = single("B", &with_lr(0.003), &[4.0, 2.0, 1.0, 0.5]);
    let mut options = CompareOptions::standard();
    options.smoothing = Smoothing::MovingAverage { window: 2 };
    let comparison = compare(&[a, b], &options, &compare_limits()).unwrap();
    let verdict = &comparison.results.as_ref().unwrap().verdicts[0];
    // A: (2 + 1) / 2 = 1.5; B: (1 + .5) / 2 = .75.
    assert_eq!((verdict.mean_a, verdict.mean_b), (1.5, 0.75));
}

#[test]
fn the_verdict_can_rest_on_the_mean_loss_over_the_whole_range() {
    let a = single("A", &with_lr(0.001), &[4.0, 3.0, 2.0, 1.0]);
    let b = single("B", &with_lr(0.003), &[4.0, 2.0, 1.0, 0.5]);
    let mut options = CompareOptions::standard();
    options.score = ScoreKind::MeanLoss;
    let comparison = compare(&[a, b], &options, &compare_limits()).unwrap();
    let results = comparison.results.as_ref().unwrap();
    assert_eq!(results.score, ScoreKind::MeanLoss);
    assert_eq!(
        (results.verdicts[0].mean_a, results.verdicts[0].mean_b),
        (2.5, 1.75)
    );
}
