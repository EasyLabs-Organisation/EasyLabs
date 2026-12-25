//! Means, spreads, intervals, areas and quantiles at the edges of what a float holds,
//! checked against hand calculations from the textbook definitions.
//!
//! Definitions used: the arithmetic mean and the sample standard deviation with divisor
//! `n - 1` (NIST/SEMATECH e-Handbook of Statistical Methods, 1.3.5.1 and 1.3.5.6), Welch's
//! interval with the Welch-Satterthwaite degrees of freedom (same handbook, 1.3.5.3), the
//! critical values of Student's t (same handbook, 1.3.6.7.2; the seven-digit values used here
//! are checked against an integration of the density in tests/compare_verdicts.rs) and the
//! trapezoid rule for the area under a polyline.

mod common;

use common::*;
use easylabs_compare::{
    CurvePoint, Judgement, LossCurve, NotEstablishedReason, describe, student_t_critical, welch,
};

fn relative(found: f64, expected: f64, tolerance: f64) {
    assert!(
        (found - expected).abs() <= tolerance * expected.abs(),
        "found {found:e}, expected {expected:e}"
    );
}

#[test]
fn the_mean_of_values_far_apart_in_size_is_exact() {
    // (1e18 + 1 - 1e18) / 3 = 1/3.
    let stats = describe(&[1e18, 1.0, -1e18], 0.95).unwrap();
    relative(stats.mean, 1.0 / 3.0, 1e-15);
    // The order of the values does not matter.
    let other = describe(&[1.0, -1e18, 1e18], 0.95).unwrap();
    assert_eq!(other.mean, stats.mean);
}

#[test]
fn a_constant_group_has_its_value_as_mean_and_no_spread() {
    for count in [2, 3, 10, 20, 1000] {
        let values = vec![0.1; count];
        let stats = describe(&values, 0.95).unwrap();
        assert_eq!(stats.mean, 0.1, "{count} values");
        assert_eq!(stats.std_dev, Some(0.0), "{count} values");
        // A spread of zero gives no interval of the mean: t * 0 / sqrt(n) is not an
        // interval but the absence of any measured spread.
        assert_eq!(stats.interval, None, "{count} values");
    }
}

#[test]
fn identical_scores_in_groups_of_different_size_make_no_winner() {
    let a = variant_ending_at("A", &with_lr(0.001), &[0.1; 10]);
    let b = variant_ending_at("B", &with_lr(0.003), &[0.1; 20]);
    let comparison = compare_independent(&[a, b]);
    let results = comparison.results.as_ref().unwrap();
    let verdict = &results.verdicts[0];
    assert_eq!(verdict.mean_a, 0.1);
    assert_eq!(verdict.mean_b, 0.1);
    assert_eq!(verdict.observed_difference, 0.0);
    assert_eq!(
        verdict.judgement,
        Judgement::NotEstablished {
            reason: NotEstablishedReason::NoSpread {
                variants: vec!["A".into(), "B".into()]
            }
        }
    );
    // Nobody leads at any step: the means are equal everywhere.
    assert!(results.leaders.iter().all(|span| span.leader.is_none()));
    assert_eq!(results.lead_changes, 0);
    // The losses side by side are equal too.
    let last = results.at_steps.last().unwrap();
    assert_eq!(last.values[0].mean, last.values[1].mean);
}

#[test]
fn a_spread_whose_square_underflows_is_still_measured() {
    // In units of u = 1e-200: A = 0, 1, 2 and B = 1, 2, 3. Each has mean spread s = 1 u,
    // so the standard error is sqrt(1/3 + 1/3) u = sqrt(2/3) u, the degrees of freedom are
    // 4 and t(0.975, 4) = 2.7764451. The interval 1 u +- 2.2669 u holds 0.
    let unit = 1e-200;
    let a = [0.0, unit, 2.0 * unit];
    let b = [unit, 2.0 * unit, 3.0 * unit];
    let result = welch(&a, &b, 0.95).unwrap();
    relative(result.difference, unit, 1e-12);
    relative(result.standard_error, (2.0_f64 / 3.0).sqrt() * unit, 1e-12);
    relative(result.degrees_of_freedom, 4.0, 1e-12);
    relative(
        result.interval.low,
        (1.0 - 2.7764451 * (2.0_f64 / 3.0).sqrt()) * unit,
        1e-6,
    );
    relative(
        result.interval.high,
        (1.0 + 2.7764451 * (2.0_f64 / 3.0).sqrt()) * unit,
        1e-6,
    );
    assert!(describe(&a, 0.95).unwrap().std_dev.unwrap() > 0.0);
    // The same through a comparison: no difference shown.
    let comparison = compare_independent(&[
        variant_ending_at("A", &with_lr(0.001), &a),
        variant_ending_at("B", &with_lr(0.003), &b),
    ]);
    assert!(
        matches!(
            verdict_of(&comparison, 0),
            Judgement::NoDifferenceShown { .. }
        ),
        "{:?}",
        verdict_of(&comparison, 0)
    );
}

#[test]
fn the_interval_scales_with_the_values() {
    // A = 1.0, 1.1, 0.9 and B = 2.0, 2.2, 1.8 (hand calculation in tests/stats.rs):
    // difference 1, standard error sqrt(1/60), 50/17 degrees of freedom. Multiplying every
    // value by a power of ten changes the difference and the standard error by the same
    // factor and leaves the degrees of freedom and the verdict alone.
    let base = welch(&[1.0, 1.1, 0.9], &[2.0, 2.2, 1.8], 0.95).unwrap();
    for scale in [1e-200, 1e-100, 1e100, 1e200] {
        let a: Vec<f64> = [1.0, 1.1, 0.9].iter().map(|v| v * scale).collect();
        let b: Vec<f64> = [2.0, 2.2, 1.8].iter().map(|v| v * scale).collect();
        let scaled = welch(&a, &b, 0.95).unwrap();
        relative(scaled.difference, base.difference * scale, 1e-12);
        relative(scaled.standard_error, base.standard_error * scale, 1e-12);
        relative(scaled.degrees_of_freedom, 50.0 / 17.0, 1e-12);
        relative(scaled.interval.low, base.interval.low * scale, 1e-12);
        relative(scaled.interval.high, base.interval.high * scale, 1e-12);
    }
}

#[test]
fn groups_without_spread_are_never_decided() {
    // The difference 1 is real, but with a standard error of 0 Welch's interval is not
    // defined: nothing can be said about how sure it is.
    let a = variant_ending_at("A", &with_lr(0.001), &[1.0, 1.0, 1.0]);
    let b = variant_ending_at("B", &with_lr(0.003), &[2.0, 2.0, 2.0]);
    let comparison = compare_independent(&[a, b]);
    let verdict = &comparison.results.as_ref().unwrap().verdicts[0];
    assert_eq!(verdict.observed_difference, 1.0);
    assert!(
        matches!(verdict.judgement, Judgement::NotEstablished { .. }),
        "{:?}",
        verdict.judgement
    );
    // Welch's interval itself refuses.
    assert!(welch(&[1.0, 1.0, 1.0], &[2.0, 2.0, 2.0], 0.95).is_err());
}

#[test]
fn a_confidence_out_of_range_is_refused_even_for_a_single_value() {
    for confidence in [0.0, 1.0, 2.0, -1.0, f64::NAN] {
        assert_eq!(
            describe(&[0.75], confidence).unwrap_err().code(),
            "EL-CMP-017",
            "{confidence}"
        );
    }
}

#[test]
fn the_area_is_exact_at_the_largest_steps() {
    // Two points of value 2 one step apart: one trapezoid of width 1 and height 2.
    let k = 1_u64 << 53;
    for (first, second) in [(k, k + 1), (u64::MAX - 1, u64::MAX)] {
        let curve = LossCurve::new(vec![
            CurvePoint {
                step: first,
                value: 2.0,
            },
            CurvePoint {
                step: second,
                value: 2.0,
            },
        ])
        .unwrap();
        assert_eq!(
            curve.area(first, second),
            Some(2.0),
            "steps {first}..{second}"
        );
    }
    // The mean of the two ends is formed without overflow: width 1, height f64::MAX.
    let curve = LossCurve::new(vec![
        CurvePoint {
            step: 1,
            value: f64::MAX,
        },
        CurvePoint {
            step: 2,
            value: f64::MAX,
        },
    ])
    .unwrap();
    assert_eq!(curve.area(1, 2), Some(f64::MAX));
}

#[test]
fn the_t_quantile_for_huge_degrees_of_freedom_is_the_normal_quantile() {
    // The two-sided 95 % quantile of the standard normal distribution is 1.959963984540054;
    // the t quantile approaches it as the degrees of freedom grow.
    // At 1e7 degrees of freedom the first term of the expansion in 1 / df (Abramowitz and
    // Stegun 26.7.5), (z^3 + z) / (4 df), still adds 2.372e-7.
    relative(
        student_t_critical(0.95, 1e7).unwrap(),
        1.959_963_984_540_054 + 2.372_27e-7,
        1e-10,
    );
    for df in [1e10, 1e15, 1e20, 1e100, f64::MAX] {
        relative(
            student_t_critical(0.95, df).unwrap(),
            1.959_963_984_540_054,
            1e-9,
        );
    }
    relative(
        student_t_critical(0.99, 1e20).unwrap(),
        2.575_829_303_548_901,
        1e-9,
    );
    relative(
        student_t_critical(0.90, 1e20).unwrap(),
        1.644_853_626_951_472_2,
        1e-9,
    );
}

#[test]
fn the_t_quantile_is_continuous_across_the_whole_range_of_degrees_of_freedom() {
    // The quantile falls as the degrees of freedom rise, with no jump anywhere.
    let mut previous = f64::INFINITY;
    let mut df = 1.0;
    while df < 1e30 {
        let t = student_t_critical(0.95, df).unwrap();
        assert!(
            t <= previous + 1e-14 * previous,
            "t({df}) = {t} rises above {previous}"
        );
        assert!(
            t > 1.959_963_984_540_05,
            "t({df}) = {t} is below the normal quantile"
        );
        previous = t;
        df *= 1.07;
    }
    // Table values far from the closed forms.
    relative(student_t_critical(0.95, 120.0).unwrap(), 1.979_930_4, 1e-7);
    relative(student_t_critical(0.95, 1e4).unwrap(), 1.960_201_2, 1e-7);
}
