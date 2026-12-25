//! The rules a whole comparison keeps, tried on many comparisons generated from fixed
//! seeds and on hand-picked hard cases.
//!
//! 1. A verdict on two variants rests only on the runs of these two, at the end their
//!    recipes plan and, for the mean loss, from the first step they share. Another variant
//!    can keep it from being given, never change it, at the same level for the pair.
//! 2. The variant named as better has the lower mean of the runs the interval is about,
//!    and the difference shown next to the interval has the sign of the interval.
//! 3. Read as pairs, the report names the means of the paired runs and how many runs had no
//!    partner.
//! 4. The verdicts do not depend on the order of the runs within a variant.
//! 5. The area under a curve scales exactly with the values, down to the smallest floats.

mod common;

use common::*;
use easylabs_compare::{
    CompareOptions, Comparison, CurvePoint, Design, Judgement, LossCurve, NotEstablishedReason,
    ReportOptions, Variant, compare,
};
use easylabs_ir::Event;

/// A variant of `finals.len()` runs with seeds 1, 2, ... whose losses are 4, then the
/// given value at step 2, then 2, then the final value at step 4.
fn variant(label: &str, lr: f64, middles: &[f64], finals: &[f64]) -> Variant {
    let runs = finals
        .iter()
        .zip(middles)
        .enumerate()
        .map(|(index, (last, middle))| {
            let mut recipe = with_lr(lr);
            recipe.seed = index as u64 + 1;
            record(
                &format!("{label}-{}", recipe.seed),
                &recipe,
                &graph(),
                &[4.0, *middle, 2.0, *last],
            )
        })
        .collect();
    Variant {
        label: label.into(),
        runs,
    }
}

/// Replaces run `index` of `variant` by one that planned four steps and stopped after
/// `steps` of them, with or without saying that it failed.
fn cut(variant: &mut Variant, index: usize, steps: usize, failed: bool) -> String {
    let mut recipe = variant.runs[index].recipe().clone();
    recipe.steps = 4;
    let id = variant.runs[index].run_id().to_owned();
    let mut events = vec![started(&id, 0)];
    events.extend(steps_from(1, &[4.0, 3.0, 2.0][..steps]));
    if failed {
        events.push(Event::Failed {
            step: steps as u64,
            code: "EL-ENG-404".into(),
            message: "the loss is not finite".into(),
        });
    }
    variant.runs[index] = record_events(&id, &recipe, &graph(), events);
    id
}

fn options(design: Design, confidence: f64) -> CompareOptions {
    let mut options = CompareOptions::standard();
    options.design = design;
    options.confidence = confidence;
    options
}

#[test]
fn a_run_of_a_third_variant_that_stopped_early_does_not_change_the_verdict_on_two_others() {
    // A hard case. A and B have three finished runs each, all ending at loss 1 at
    // step 4: at the planned end there is no difference. At step 2 A has 1, 2, 3 and B has
    // 10, 11, 12 (means 2 and 11, s = 1, t = 9 / sqrt(2/3) = 11.02). One run of C stopped
    // after step 2, so the steps all runs share end at 2. A verdict on A and B at step 2
    // would not be the verdict at their planned end; none is given.
    let a = variant("A", 0.001, &[1.0, 2.0, 3.0], &[1.0, 1.0, 1.0]);
    let b = variant("B", 0.003, &[10.0, 11.0, 12.0], &[1.0, 1.0, 1.0]);
    let mut c = variant("C", 0.004, &[3.0, 3.0, 3.0], &[1.0, 2.0, 3.0]);
    let stopped = cut(&mut c, 2, 2, false);
    let comparison = compare_independent(&[a, b, c]);
    let results = comparison.results.as_ref().unwrap();
    assert_eq!(results.last_common_step, 2);
    for verdict in &results.verdicts {
        assert_eq!(
            verdict.judgement,
            Judgement::NotEstablished {
                reason: NotEstablishedReason::RunsNotFinished {
                    runs: vec![stopped.clone()]
                }
            },
            "{} and {}",
            verdict.a,
            verdict.b
        );
    }
}

/// The verdict on the pair `a`, `b` of a comparison.
fn verdict_on<'a>(comparison: &'a Comparison, a: &str, b: &str) -> &'a Judgement {
    &comparison
        .results
        .as_ref()
        .unwrap()
        .verdicts
        .iter()
        .find(|verdict| verdict.a == a && verdict.b == b)
        .unwrap()
        .judgement
}

#[test]
fn another_variant_can_keep_a_verdict_from_being_given_but_never_change_it() {
    let mut rng = Rng::new(11);
    let mut seen = [0_usize; 3];
    for case in 0..60 {
        let count = rng.range(3, 4) as usize;
        let labels = ["A", "B", "C", "D"];
        let mut variants: Vec<Variant> = (0..count)
            .map(|index| {
                let runs = rng.range(3, 5) as usize;
                let centre = rng.between(0.5, 1.5);
                let finals: Vec<f64> = (0..runs).map(|_| centre + rng.between(-0.2, 0.2)).collect();
                let middles: Vec<f64> = (0..runs).map(|_| rng.between(1.0, 20.0)).collect();
                variant(labels[index], 0.001 * (index + 1) as f64, &middles, &finals)
            })
            .collect();
        let mut stopped = None;
        if case % 2 == 1 {
            let target = rng.range(0, count as u64 - 1) as usize;
            let run = rng.range(0, variants[target].runs.len() as u64 - 1) as usize;
            let steps = rng.range(1, 3) as usize;
            stopped = Some((
                target,
                cut(&mut variants[target], run, steps, rng.range(0, 1) == 0),
            ));
        }
        let design = if case % 4 < 2 {
            Design::Independent
        } else {
            Design::PairedBySeed
        };
        let all = compare(&variants, &options(design, 0.95), &compare_limits()).unwrap();
        let level = all.results.as_ref().unwrap().adjusted_confidence;
        for first in 0..count {
            for second in first + 1..count {
                let (a, b) = (labels[first], labels[second]);
                let found = verdict_on(&all, a, b);
                match &stopped {
                    Some((_, run)) => {
                        let Judgement::NotEstablished {
                            reason: NotEstablishedReason::RunsNotFinished { runs },
                        } = found
                        else {
                            panic!("case {case}, {a} and {b}: {found:?}");
                        };
                        assert!(runs.contains(run), "case {case}: {runs:?}");
                        seen[0] += 1;
                    }
                    None => {
                        // The same pair alone, judged at the level the pair had above.
                        let alone = compare(
                            &[variants[first].clone(), variants[second].clone()],
                            &options(design, level),
                            &compare_limits(),
                        )
                        .unwrap();
                        let expected = verdict_of(&alone, 0);
                        match (found, expected) {
                            (
                                Judgement::Different { interval: x, .. },
                                Judgement::Different { interval: y, .. },
                            )
                            | (
                                Judgement::NoDifferenceShown { interval: x, .. },
                                Judgement::NoDifferenceShown { interval: y, .. },
                            ) => assert_eq!(x, y, "case {case}, {a} and {b}"),
                            (found, expected) => {
                                assert_eq!(found, expected, "case {case}, {a} and {b}")
                            }
                        }
                        seen[1 + matches!(found, Judgement::Different { .. }) as usize] += 1;
                    }
                }
            }
        }
    }
    assert!(seen.iter().all(|count| *count > 10), "{seen:?}");
}

#[test]
fn the_better_variant_has_the_lower_mean_of_the_runs_the_interval_is_about() {
    let mut rng = Rng::new(12);
    let mut different = 0;
    for case in 0..80 {
        let (n_a, n_b) = (rng.range(3, 6) as usize, rng.range(3, 6) as usize);
        let centre_a = rng.between(0.5, 1.5);
        let centre_b = centre_a + rng.between(-0.6, 0.6);
        let spread = rng.between(0.01, 0.3);
        let mut finals = |n: usize, centre: f64| -> Vec<f64> {
            (0..n)
                .map(|_| centre + spread * rng.between(-1.0, 1.0))
                .collect()
        };
        let (fa, fb) = (finals(n_a, centre_a), finals(n_b, centre_b));
        let a = variant("A", 0.001, &[3.0; 6], &fa);
        let b = variant("B", 0.003, &[3.0; 6], &fb);
        let design = if case % 2 == 0 {
            Design::Independent
        } else {
            Design::PairedBySeed
        };
        let comparison = compare(&[a, b], &options(design, 0.95), &compare_limits()).unwrap();
        let verdict = &comparison.results.as_ref().unwrap().verdicts[0];
        let (mean_a, mean_b, difference) = match &verdict.paired_means {
            Some(means) => (means.mean_a, means.mean_b, means.difference),
            None => (verdict.mean_a, verdict.mean_b, verdict.observed_difference),
        };
        assert_eq!(
            verdict.paired_means.is_some(),
            design == Design::PairedBySeed
        );
        if let Judgement::Different {
            better, interval, ..
        } = &verdict.judgement
        {
            different += 1;
            let expected = if mean_b < mean_a { "B" } else { "A" };
            assert_eq!(better, expected, "case {case}: {verdict:?}");
            assert_eq!(
                difference > 0.0,
                interval.low > 0.0,
                "case {case}: {verdict:?}"
            );
            assert!(
                interval.low <= difference && difference <= interval.high,
                "case {case}: {verdict:?}"
            );
        }
    }
    assert!(different > 10, "{different}");
}

#[test]
fn read_as_pairs_the_report_names_the_means_of_the_pairs_and_the_runs_left_out() {
    // A hard case. A has seeds 1 to 4 with final losses 1, 1, 1, 9 (mean 3 over all
    // four runs, 1 over the three with a partner); B has seeds 1 to 3 with 2, 2.2, 1.8
    // (mean 2). The pairs differ by 1, 1.2 and 0.8: mean 1, interval above 0, A has the
    // lower loss. The sentence has to explain that with the means of the pairs, 1 and 2,
    // not with the means over all runs, where A looks worse.
    let a = variant_ending_at("A", &with_lr(0.001), &[1.0, 1.0, 1.0, 9.0]);
    let b = variant_ending_at("B", &with_lr(0.003), &[2.0, 2.2, 1.8]);
    let comparison = compare(
        &[a, b],
        &options(Design::PairedBySeed, 0.95),
        &compare_limits(),
    )
    .unwrap();
    let verdict = &comparison.results.as_ref().unwrap().verdicts[0];
    let means = verdict.paired_means.as_ref().unwrap();
    assert_eq!((means.mean_a, means.mean_b), (1.0, 2.0));
    assert!((means.difference - 1.0).abs() < 1e-15);
    let markdown = comparison.to_markdown(&ReportOptions::standard());
    let line = markdown
        .lines()
        .find(|line| line.contains("**different**"))
        .unwrap();
    assert!(
        line.contains("A has the lower final loss: over the 3 pairs of runs with the same seed, A scores 1 and B scores 2, a difference of 1 (B minus A)"),
        "{line}"
    );
    assert!(
        line.contains(
            "1 run without a partner is left out; over all runs A scores 3 and B scores 2"
        ),
        "{line}"
    );
    assert!(!line.contains("a difference of -1"), "{line}");
}

#[test]
fn the_verdicts_do_not_depend_on_the_order_of_the_runs() {
    let mut rng = Rng::new(14);
    for case in 0..40 {
        let n = rng.range(3, 6) as usize;
        let fa: Vec<f64> = (0..n).map(|_| rng.between(0.5, 1.5)).collect();
        let fb: Vec<f64> = (0..n).map(|_| rng.between(0.6, 1.6)).collect();
        let a = variant("A", 0.001, &[3.0; 6], &fa);
        let b = variant("B", 0.003, &[3.0; 6], &fb);
        let (mut a2, mut b2) = (a.clone(), b.clone());
        rng.shuffle(&mut a2.runs);
        rng.shuffle(&mut b2.runs);
        for design in [Design::Independent, Design::PairedBySeed] {
            let first = compare(
                &[a.clone(), b.clone()],
                &options(design, 0.95),
                &compare_limits(),
            )
            .unwrap();
            let second = compare(
                &[a2.clone(), b2.clone()],
                &options(design, 0.95),
                &compare_limits(),
            )
            .unwrap();
            let (x, y) = (
                &first.results.as_ref().unwrap().verdicts[0],
                &second.results.as_ref().unwrap().verdicts[0],
            );
            assert_eq!(x.judgement, y.judgement, "case {case}");
            assert_eq!(x.mean_a, y.mean_a);
            assert_eq!(x.observed_difference, y.observed_difference);
            assert_eq!(x.paired_means, y.paired_means);
        }
    }
}

#[test]
fn the_area_scales_exactly_with_the_values_down_to_the_smallest_floats() {
    // Values k * 2^e with whole numbers k from 0 to 8 and steps with whole gaps: the area of
    // the counts k is a sum of halves and exact, so the area of the values is that sum times
    // 2^e, rounded once. Below 2^-1022 halving a value first loses its last bit, which is
    // what went wrong before: (1, 0) and (3, d) with d the smallest float have area d.
    let d = f64::from_bits(1);
    let smallest = LossCurve::new(vec![
        CurvePoint {
            step: 1,
            value: 0.0,
        },
        CurvePoint { step: 3, value: d },
    ])
    .unwrap();
    assert_eq!(smallest.area(1, 3), Some(d));
    let mut rng = Rng::new(15);
    for case in 0..5000 {
        let n = rng.range(2, 10) as usize;
        let mut step = rng.range(0, 1000);
        let mut counts = Vec::with_capacity(n);
        let mut steps = Vec::with_capacity(n);
        for _ in 0..n {
            steps.push(step);
            counts.push(rng.range(0, 8) as f64);
            step += rng.range(1, 5);
        }
        let exponent = if case % 2 == 0 {
            rng.range(0, 60) as i32 - 1074
        } else {
            rng.range(0, 2040) as i32 - 1074
        };
        let unit = 2_f64.powi(exponent.max(-1022)) * 2_f64.powi((exponent + 1022).min(0));
        let curve = |values: &[f64]| {
            LossCurve::new(
                steps
                    .iter()
                    .zip(values)
                    .map(|(step, value)| CurvePoint {
                        step: *step,
                        value: *value,
                    })
                    .collect(),
            )
            .unwrap()
        };
        let values: Vec<f64> = counts.iter().map(|k| k * unit).collect();
        for (value, k) in values.iter().zip(&counts) {
            assert_eq!(value / unit, *k, "the test values have to be exact");
        }
        let (from, to) = (steps[0], steps[n - 1]);
        // The trapezoid rule on the counts, in plain loops: halves of small whole numbers,
        // exact.
        let mut exact = 0.0;
        for i in 1..n {
            exact += (steps[i] - steps[i - 1]) as f64 * (counts[i - 1] + counts[i]) / 2.0;
        }
        assert_eq!(curve(&counts).area(from, to), Some(exact));
        let expected = exact * unit;
        assert_eq!(
            curve(&values).area(from, to),
            Some(expected),
            "case {case}: counts {counts:?}, steps {steps:?}, unit 2^{exponent}"
        );
    }
}
