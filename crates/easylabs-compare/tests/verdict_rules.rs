//! Hard cases of the rules of a verdict, one by one: exact areas under cancellation,
//! values next to the smallest float, a lead far below the size of the values, and a
//! variant that starts late.

mod common;

use common::*;
use easylabs_compare::{
    CurvePoint, Judgement, LossCurve, NotEstablishedReason, ReportOptions, ScoreKind, Variant,
    compare,
};

/// Three runs whose curves at unit steps are `[h, 100 - y, -h, 0, y, 0, h]` with
/// `h = 2^62` and `y = base + i`: the area is exactly 100 for every run, since the halves
/// of the ends and the middle `-h` cancel and `100 - y` and `y` add up to 100.
fn cancelling(label: &str, lr: f64, base: f64) -> Variant {
    let h = 2f64.powi(62);
    Variant {
        label: label.into(),
        runs: (1..=3)
            .map(|i| {
                let mut recipe = with_lr(lr);
                recipe.seed = i;
                let y = base + i as f64;
                record(
                    &format!("{label}-{i}"),
                    &recipe,
                    &graph(),
                    &[h, 100.0 - y, -h, 0.0, y, 0.0, h],
                )
            })
            .collect(),
    }
}

#[test]
fn equal_areas_under_cancellation_give_no_winner() {
    let mut options = independent();
    options.score = ScoreKind::MeanLoss;
    let variants = [cancelling("A", 0.001, 0.0), cancelling("B", 0.002, 80.0)];
    let comparison = compare(&variants, &options, &compare_limits()).unwrap();
    let results = comparison.results.unwrap();
    for score in &results.run_scores {
        assert_eq!(score.area, Some(100.0), "{}", score.run_id);
        assert_eq!(score.mean_loss, Some(100.0 / 6.0), "{}", score.run_id);
    }
    assert_eq!(
        results.verdicts[0].judgement,
        Judgement::NotEstablished {
            reason: NotEstablishedReason::NoSpread {
                variants: vec!["A".into(), "B".into()],
            },
        }
    );
    assert_eq!(results.verdicts[0].observed_difference, 0.0);
}

#[test]
fn a_constant_curve_of_the_smallest_float_keeps_its_height_between_points() {
    let d = f64::from_bits(1);
    let curve = LossCurve::new(vec![
        CurvePoint { step: 1, value: d },
        CurvePoint { step: 5, value: d },
    ])
    .unwrap();
    let sample = curve.value_at(3).unwrap();
    assert_eq!(sample.value, d);
    assert!(!sample.exact);
    assert_eq!(curve.area(3, 5), Some(2.0 * d));
    assert_eq!(curve.area(1, 5), Some(4.0 * d));
    assert_eq!(curve.area(2, 4), Some(2.0 * d));
}

#[test]
fn a_lead_far_below_the_size_of_the_values_is_seen() {
    let ending =
        |label: &str, lr: f64, x: f64| variant_ending_at(label, &with_lr(lr), &[1e200, x, 0.0]);
    let comparison = compare_independent(&[ending("A", 0.001, 1e-200), ending("B", 0.002, 2e-200)]);
    let results = comparison.results.unwrap();
    let last = results.leaders.last().unwrap();
    assert_eq!(last.to_step, 4);
    assert_eq!(last.from_step, 4);
    assert_eq!(last.leader.as_deref(), Some("A"));
    // (2e-200 - 1e-200) / 3, rounded once.
    assert_eq!(results.verdicts[0].observed_difference, 1e-200 / 3.0);
}

/// A variant of three runs whose losses are `early` at the first two steps and
/// `late + i` at the last two.
fn early_and_late(label: &str, lr: f64, early: f64, late: f64) -> Variant {
    Variant {
        label: label.into(),
        runs: (1..=3)
            .map(|i| {
                let mut recipe = with_lr(lr);
                recipe.seed = i;
                let y = late + i as f64;
                record(
                    &format!("{label}-{i}"),
                    &recipe,
                    &graph(),
                    &[early, early, y, y],
                )
            })
            .collect(),
    }
}

#[test]
fn a_variant_that_starts_late_keeps_the_verdict_on_the_mean_loss_from_being_given() {
    let mut options = independent();
    options.score = ScoreKind::MeanLoss;
    let mut variants = vec![
        early_and_late("A", 0.001, 100.0, 0.0),
        early_and_late("B", 0.002, 0.0, 20.0),
    ];
    let results = compare(&variants, &options, &compare_limits())
        .unwrap()
        .results
        .unwrap();
    assert!(
        matches!(&results.verdicts[0].judgement, Judgement::Different { better, .. } if better == "B"),
        "{:?}",
        results.verdicts[0]
    );
    // C finishes all four steps but logs only from step 3.
    let mut recipe = with_lr(0.003);
    recipe.steps = 4;
    let mut events = complete_events("C", &[1.0, 2.0, 3.0, 4.0]);
    events.drain(1..3);
    variants.push(Variant {
        label: "C".into(),
        runs: vec![record_events("C", &recipe, &graph(), events)],
    });
    let results = compare(&variants, &options, &compare_limits())
        .unwrap()
        .results
        .unwrap();
    assert_eq!(results.first_common_step, 3);
    assert_eq!(
        results.verdicts[0].judgement,
        Judgement::NotEstablished {
            reason: NotEstablishedReason::RunsStartLate {
                runs: vec!["C".into()],
            },
        }
    );
    // Each variant of the pair has several runs, so the reason does not speak of two runs.
    let text = compare(&variants, &options, &compare_limits())
        .unwrap()
        .to_markdown(&ReportOptions::standard());
    assert!(
        text.contains("a shorter range than the runs of this pair share"),
        "{text}"
    );
    assert!(!text.contains("these two runs"), "{text}");
    // The final loss does not depend on where the range starts.
    options.score = ScoreKind::FinalLoss;
    let results = compare(&variants, &options, &compare_limits())
        .unwrap()
        .results
        .unwrap();
    assert!(
        matches!(&results.verdicts[0].judgement, Judgement::Different { better, .. } if better == "A"),
        "{:?}",
        results.verdicts[0]
    );
}
