//! The rules the statistics keep, each tried on many cases generated from fixed seeds, on
//! its edge cases one by one, against a plain second calculation and against examples
//! worked out by hand.
//!
//! 1. Two groups whose values are all equal have no winner.
//! 2. A group of one value never gives a verdict.
//! 3. A value that is not finite never enters a statistic; it is reported.
//! 4. The result does not depend on the order of the values, and swapping the groups only
//!    mirrors it.
//! 5. A group without spread gives no interval: the certainty is never made up.
//! 6. Adding the same number to every value of both groups moves the means and changes
//!    nothing else: the difference, its standard error and the verdict stay.
//! 7. A paired interval depends only on the differences within the pairs, however large the
//!    values of a pair are.
//! 8. A spread that is there is never measured as 0.
//! 9. On ordinary numbers the results agree with the textbook formulas computed in plain
//!    loops.
//!
//! Definitions: the arithmetic mean, the sample standard deviation with divisor `n - 1`,
//! Welch's interval with the Welch-Satterthwaite degrees of freedom and the paired t
//! interval (NIST/SEMATECH e-Handbook of Statistical Methods, 1.3.5.1, 1.3.5.6, 1.3.5.3).
//! t quantiles come from `student_t_critical`, which tests/compare_verdicts.rs checks
//! against an integration of the density.

mod common;

use common::*;
use easylabs_compare::{
    CompareError, CompareOptions, Design, DifferenceInterval, Judgement, NotEstablishedReason,
    compare, describe, paired, student_t_critical, welch,
};

/// 2^-52, the distance from 1 to the next larger float.
const U: f64 = f64::EPSILON;

const LEVELS: [f64; 5] = [0.8, 0.9, 0.95, 0.99, 0.999];

/// Any finite float, with every exponent about equally likely.
fn any_finite(rng: &mut Rng) -> f64 {
    loop {
        let value = f64::from_bits(rng.next_u64());
        if value.is_finite() {
            return value;
        }
    }
}

/// A group of `n` values around `base` with a spread of about `spread`.
fn group(rng: &mut Rng, n: usize, base: f64, spread: f64) -> Vec<f64> {
    (0..n)
        .map(|_| base + spread * rng.between(-1.0, 1.0))
        .collect()
}

/// A group of values of every size: a base and a spread, each of any magnitude.
fn wild_group(rng: &mut Rng, n: usize) -> Vec<f64> {
    let base = rng.pick(&[0.0, 1.0, -1.0, 1e-300, 1e300, 1e10, -1e-10]) * rng.between(0.5, 1.0);
    let spread = 10_f64.powi(rng.range(0, 600) as i32 - 300);
    group(rng, n, base, spread)
}

fn is_constant(values: &[f64]) -> bool {
    values.windows(2).all(|pair| pair[0] == pair[1])
}

/// What the textbook formulas give, computed in plain loops.
struct Plain {
    difference: f64,
    standard_error: f64,
    degrees_of_freedom: f64,
    low: f64,
    high: f64,
}

fn plain_mean(values: &[f64]) -> f64 {
    let mut sum = 0.0;
    for value in values {
        sum += value;
    }
    sum / values.len() as f64
}

fn plain_variance(values: &[f64]) -> f64 {
    let mean = plain_mean(values);
    let mut sum = 0.0;
    for value in values {
        sum += (value - mean) * (value - mean);
    }
    sum / (values.len() - 1) as f64
}

fn plain_welch(a: &[f64], b: &[f64], confidence: f64) -> Plain {
    let (n_a, n_b) = (a.len() as f64, b.len() as f64);
    let (part_a, part_b) = (plain_variance(a) / n_a, plain_variance(b) / n_b);
    let standard_error = (part_a + part_b).sqrt();
    let degrees_of_freedom = (part_a + part_b) * (part_a + part_b)
        / (part_a * part_a / (n_a - 1.0) + part_b * part_b / (n_b - 1.0));
    let difference = plain_mean(b) - plain_mean(a);
    let half = student_t_critical(confidence, degrees_of_freedom).unwrap() * standard_error;
    Plain {
        difference,
        standard_error,
        degrees_of_freedom,
        low: difference - half,
        high: difference + half,
    }
}

fn plain_paired(a: &[f64], b: &[f64], confidence: f64) -> Plain {
    let differences: Vec<f64> = a.iter().zip(b).map(|(x, y)| y - x).collect();
    let n = differences.len() as f64;
    let difference = plain_mean(&differences);
    let standard_error = (plain_variance(&differences) / n).sqrt();
    let half = student_t_critical(confidence, n - 1.0).unwrap() * standard_error;
    Plain {
        difference,
        standard_error,
        degrees_of_freedom: n - 1.0,
        low: difference - half,
        high: difference + half,
    }
}

/// `found` lies within `tolerance` of `expected`.
fn near(found: f64, expected: f64, tolerance: f64, what: &str) {
    assert!(
        (found - expected).abs() <= tolerance,
        "{what}: found {found:e}, expected {expected:e} (tolerance {tolerance:e})"
    );
}

/// Whether an interval lies on one side of 0, the condition for a verdict "different".
fn decides(low: f64, high: f64) -> bool {
    low > 0.0 || high < 0.0
}

/// Checks `found` against `expected` scaled by `unit`: the difference, the interval and the
/// standard error to a small part of the standard error, the degrees of freedom closely.
fn same_up_to_unit(found: &DifferenceInterval, expected: &DifferenceInterval, unit: f64) {
    let tolerance = 1e-11 * expected.standard_error * unit;
    near(
        found.difference,
        expected.difference * unit,
        tolerance,
        "difference",
    );
    near(
        found.standard_error,
        expected.standard_error * unit,
        tolerance,
        "standard error",
    );
    near(
        found.degrees_of_freedom,
        expected.degrees_of_freedom,
        1e-11 * expected.degrees_of_freedom,
        "degrees of freedom",
    );
    near(
        found.interval.low,
        expected.interval.low * unit,
        tolerance,
        "lower end",
    );
    near(
        found.interval.high,
        expected.interval.high * unit,
        tolerance,
        "upper end",
    );
    let margin = 1e-9 * expected.standard_error;
    if expected.interval.low.abs() > margin && expected.interval.high.abs() > margin {
        assert_eq!(
            decides(found.interval.low, found.interval.high),
            decides(expected.interval.low, expected.interval.high),
            "{found:?} against {expected:?}"
        );
    }
}

// Rule 1.

#[test]
fn groups_of_one_equal_value_never_have_a_winner() {
    let mut rng = Rng::new(1);
    let edges = [
        0.0,
        -0.0,
        0.1,
        f64::MIN_POSITIVE,
        f64::from_bits(1),
        f64::MAX,
        -f64::MAX,
    ];
    for case in 0..2000 {
        let value = edges
            .get(case)
            .copied()
            .unwrap_or_else(|| any_finite(&mut rng));
        let (n_a, n_b) = (rng.range(2, 12) as usize, rng.range(2, 12) as usize);
        let confidence = rng.pick(&LEVELS);
        let (a, b) = (vec![value; n_a], vec![value; n_b]);
        assert_eq!(
            welch(&a, &b, confidence),
            Err(CompareError::NoSpread {
                group: "both groups"
            }),
            "{value:e}"
        );
        assert_eq!(
            paired(&a, &a, confidence),
            Err(CompareError::NoSpread {
                group: "the differences of the pairs"
            }),
            "{value:e}"
        );
        let stats = describe(&a, confidence).unwrap();
        assert_eq!(stats.mean, value);
        assert_eq!(stats.std_dev, Some(0.0));
        assert_eq!(stats.interval, None);
    }
    // Through a whole comparison, for both readings of the runs.
    for case in 0..40 {
        let value = rng.between(0.0, 10.0);
        let (n_a, n_b) = (rng.range(3, 8) as usize, rng.range(3, 8) as usize);
        let a = variant_ending_at("A", &with_lr(0.001), &vec![value; n_a]);
        let b = variant_ending_at("B", &with_lr(0.003), &vec![value; n_b]);
        let mut options = CompareOptions::standard();
        options.design = if case % 2 == 0 {
            Design::Independent
        } else {
            Design::PairedBySeed
        };
        let comparison = compare(&[a, b], &options, &compare_limits()).unwrap();
        let verdict = &comparison.results.as_ref().unwrap().verdicts[0];
        assert!(
            matches!(verdict.judgement, Judgement::NotEstablished { .. }),
            "{value} {n_a} {n_b}: {:?}",
            verdict.judgement
        );
        assert_eq!(verdict.observed_difference, 0.0);
    }
}

// Rule 2.

#[test]
fn a_group_of_one_value_never_gives_a_verdict() {
    let mut rng = Rng::new(2);
    for _ in 0..500 {
        let one = [rng.between(-5.0, 5.0)];
        let size = rng.range(1, 10) as usize;
        let other = group(&mut rng, size, 0.0, 3.0);
        for (a, b) in [(&one[..], &other[..]), (&other[..], &one[..])] {
            assert!(matches!(
                welch(a, b, 0.95),
                Err(CompareError::Statistics { .. })
            ));
            assert!(matches!(
                paired(a, b, 0.95),
                Err(CompareError::Statistics { .. })
            ));
        }
        let stats = describe(&one, 0.95).unwrap();
        assert_eq!((stats.std_dev, stats.interval), (None, None));
    }
    // Single runs in a comparison: never more than "not established".
    for _ in 0..20 {
        let a = single("A", &with_lr(0.001), &[4.0, rng.between(0.0, 3.0)]);
        let b = single("B", &with_lr(0.003), &[4.0, rng.between(0.0, 3.0)]);
        for design in [Design::Independent, Design::PairedBySeed, Design::Unstated] {
            let mut options = CompareOptions::standard();
            options.design = design;
            let comparison = compare(&[a.clone(), b.clone()], &options, &compare_limits()).unwrap();
            assert!(matches!(
                verdict_of(&comparison, 0),
                Judgement::NotEstablished {
                    reason: NotEstablishedReason::TooFewRuns { needed: 3 }
                }
            ));
        }
    }
    // And no option lets a single run count.
    let mut options = CompareOptions::standard();
    options.min_runs_per_variant = 1;
    let a = variant_ending_at("A", &with_lr(0.001), &[1.0, 2.0, 3.0]);
    let b = variant_ending_at("B", &with_lr(0.003), &[4.0, 5.0, 6.0]);
    assert!(matches!(
        compare(&[a, b], &options, &compare_limits()),
        Err(CompareError::InvalidOption {
            option: "min_runs_per_variant",
            ..
        })
    ));
}

// Rule 3.

#[test]
fn a_value_that_is_not_finite_never_enters_a_statistic() {
    let mut rng = Rng::new(3);
    let bad = [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, -f64::NAN];
    for _ in 0..2000 {
        let n = rng.range(2, 10) as usize;
        let mut a = wild_group(&mut rng, n);
        let mut b = wild_group(&mut rng, n);
        let target = if rng.range(0, 1) == 0 { &mut a } else { &mut b };
        let at = rng.range(0, n as u64 - 1) as usize;
        target[at] = rng.pick(&bad);
        let refused = CompareError::NotFiniteResult { what: "score" };
        assert_eq!(welch(&a, &b, 0.95), Err(refused.clone()));
        assert_eq!(paired(&a, &b, 0.95), Err(refused.clone()));
        let broken = if a.iter().all(|value| value.is_finite()) {
            &b
        } else {
            &a
        };
        assert_eq!(describe(broken, 0.95).unwrap_err(), refused);
    }
}

// Rule 4.

#[test]
fn the_order_of_the_values_does_not_matter_and_swapping_mirrors() {
    let mut rng = Rng::new(4);
    for _ in 0..3000 {
        let (n_a, n_b) = (rng.range(2, 15) as usize, rng.range(2, 15) as usize);
        let a = wild_group(&mut rng, n_a);
        let b = if rng.range(0, 3) == 0 {
            // Close to the first group, so that the verdict is often near the edge.
            a.iter()
                .map(|value| value * (1.0 + 4.0 * U * rng.between(-1.0, 1.0)))
                .collect()
        } else {
            wild_group(&mut rng, n_b)
        };
        let confidence = rng.pick(&LEVELS);
        let (mut a2, mut b2) = (a.clone(), b.clone());
        rng.shuffle(&mut a2);
        rng.shuffle(&mut b2);
        let first = welch(&a, &b, confidence);
        assert_eq!(first, welch(&a2, &b2, confidence), "{a:?} {b:?}");
        assert_eq!(describe(&a, confidence), describe(&a2, confidence));
        if let Ok(forward) = first {
            let backward = welch(&b, &a, confidence).unwrap();
            assert_eq!(backward.difference, -forward.difference);
            assert_eq!(backward.standard_error, forward.standard_error);
            assert_eq!(backward.degrees_of_freedom, forward.degrees_of_freedom);
            assert_eq!(backward.interval.low, -forward.interval.high);
            assert_eq!(backward.interval.high, -forward.interval.low);
        }
        // Pairs move together.
        let n = a.len().min(b.len());
        let mut order: Vec<usize> = (0..n).collect();
        rng.shuffle(&mut order);
        let (pa, pb): (Vec<f64>, Vec<f64>) = order.iter().map(|i| (a[*i], b[*i])).unzip();
        let first = paired(&a[..n], &b[..n], confidence);
        assert_eq!(first, paired(&pa, &pb, confidence));
        if let Ok(forward) = first {
            let backward = paired(&b[..n], &a[..n], confidence).unwrap();
            assert_eq!(backward.difference, -forward.difference);
            assert_eq!(backward.standard_error, forward.standard_error);
            assert_eq!(backward.interval.low, -forward.interval.high);
        }
    }
}

// Rule 5.

#[test]
fn a_group_without_spread_gives_no_certainty() {
    let mut rng = Rng::new(5);
    for _ in 0..2000 {
        let (n_a, n_b) = (rng.range(2, 12) as usize, rng.range(2, 12) as usize);
        let constant = vec![any_finite(&mut rng); n_a];
        let mut spread = wild_group(&mut rng, n_b);
        if is_constant(&spread) {
            spread[0] = spread[0].next_up();
        }
        assert_eq!(
            welch(&constant, &spread, 0.95),
            Err(CompareError::NoSpread {
                group: "the first group"
            })
        );
        assert_eq!(
            welch(&spread, &constant, 0.95),
            Err(CompareError::NoSpread {
                group: "the second group"
            })
        );
        assert_eq!(describe(&constant, 0.95).unwrap().interval, None);
        // Pairs that all differ by the same amount: here by 0 or by 1.
        let shift = rng.pick(&[0.0, 1.0]);
        let same: Vec<f64> = (0..n_a).map(|i| i as f64).collect();
        let moved: Vec<f64> = same.iter().map(|value| value + shift).collect();
        assert_eq!(
            paired(&same, &moved, 0.95),
            Err(CompareError::NoSpread {
                group: "the differences of the pairs"
            })
        );
    }
}

// Rule 6.

/// Small whole numbers, not all equal unless `allow_constant`.
fn counts(rng: &mut Rng, n: usize, most: u64) -> Vec<f64> {
    (0..n).map(|_| rng.range(0, most) as f64).collect()
}

#[test]
fn adding_one_number_to_every_value_changes_nothing_but_the_means() {
    // Values c + k * step with whole numbers k: every such value is exact, so the shifted
    // groups hold exactly the information of the counts k, and every result has to be the
    // result for k, in units of `step`. The hardest case (32 values of 1 or 1 + 2^-52,
    // 15 against 17 above) is among them, as is every pair of neighbouring floats.
    let mut rng = Rng::new(6);
    let mut decided = [0_usize; 2];
    for case in 0..4000 {
        let most = rng.pick(&[1, 1, 2, 3, 10, 1000, 1 << 20]);
        let (n_a, n_b) = (rng.range(2, 40) as usize, rng.range(2, 40) as usize);
        // B is moved up by up to `most`, so that both verdicts occur.
        let k_a = counts(&mut rng, n_a, most);
        let lift = rng.range(0, most) as f64;
        let k_b: Vec<f64> = counts(&mut rng, n_b, most)
            .iter()
            .map(|k| k + lift)
            .collect();
        let exponent = rng.range(0, 1800) as i32 - 900;
        let sign = if case % 2 == 0 { 1.0 } else { -1.0 };
        let c = sign * 2_f64.powi(exponent);
        // c + 2 * most * step stays below 2c, so every value is exact.
        let room = 52 - (64 - (2 * most).leading_zeros()) as i32;
        let step = 2_f64.powi(exponent - 52 + rng.range(0, room as u64) as i32);
        let shift = |k: &[f64]| -> Vec<f64> { k.iter().map(|k| c + k * step).collect() };
        let (a, b) = (shift(&k_a), shift(&k_b));
        for (k, value) in k_a.iter().zip(&a) {
            assert_eq!((value - c) / step, *k, "the test values have to be exact");
        }
        let confidence = rng.pick(&LEVELS);
        match (welch(&k_a, &k_b, confidence), welch(&a, &b, confidence)) {
            (Ok(expected), Ok(found)) => {
                same_up_to_unit(&found, &expected, step);
                decided[decides(found.interval.low, found.interval.high) as usize] += 1;
            }
            (Err(expected), Err(found)) => assert_eq!(found, expected),
            (expected, found) => panic!("{expected:?} against {found:?}"),
        }
        let (expected, found) = (
            describe(&k_a, confidence).unwrap(),
            describe(&a, confidence).unwrap(),
        );
        near(
            found.mean,
            c + expected.mean * step,
            2.0 * c.abs() * U,
            "mean",
        );
        near(
            found.std_dev.unwrap(),
            expected.std_dev.unwrap() * step,
            1e-12 * expected.std_dev.unwrap() * step,
            "standard deviation",
        );
    }
    // Both verdicts occur often enough for the rule to have been tested on both sides.
    assert!(decided[0] > 500 && decided[1] > 500, "{decided:?}");
}

// Rule 7.

#[test]
fn a_paired_interval_depends_only_on_the_differences() {
    // Pair i holds (o_i, o_i + k_i * step). Where k_i is 0 the offset o_i can be any float,
    // 1e200 or f64::MAX as well; elsewhere it is a whole multiple of `step` so that the sum
    // is exact. The interval has to be the one of the counts k alone (offsets 0).
    let mut rng = Rng::new(7);
    for _ in 0..4000 {
        let n = rng.range(2, 20) as usize;
        let most = rng.pick(&[1, 2, 5, 1000]);
        let k: Vec<f64> = (0..n)
            .map(|_| rng.range(0, 2 * most) as f64 - most as f64)
            .collect();
        let step = 2_f64.powi(rng.range(0, 200) as i32 - 100);
        let offsets: Vec<f64> = k
            .iter()
            .map(|k| {
                if *k == 0.0 && rng.range(0, 1) == 0 {
                    any_finite(&mut rng)
                } else {
                    (rng.range(0, 1_u64 << 40) as f64 - (1_u64 << 39) as f64) * step
                }
            })
            .collect();
        let a = offsets.clone();
        let b: Vec<f64> = offsets.iter().zip(&k).map(|(o, k)| o + k * step).collect();
        for i in 0..n {
            assert_eq!(
                (b[i] - a[i]) / step,
                k[i],
                "the test values have to be exact"
            );
        }
        let confidence = rng.pick(&LEVELS);
        match (
            paired(&vec![0.0; n], &k, confidence),
            paired(&a, &b, confidence),
        ) {
            (Ok(expected), Ok(found)) => same_up_to_unit(&found, &expected, step),
            (Err(expected), Err(found)) => assert_eq!(found, expected),
            (expected, found) => panic!("{a:?} {b:?}: {expected:?} against {found:?}"),
        }
    }
}

// Rule 8.

#[test]
fn a_spread_that_is_there_is_never_measured_as_zero() {
    let mut rng = Rng::new(8);
    for _ in 0..4000 {
        let (n_a, n_b) = (rng.range(2, 30) as usize, rng.range(2, 30) as usize);
        let a = wild_group(&mut rng, n_a);
        let b = wild_group(&mut rng, n_b);
        let mut values: Vec<f64> = a.iter().chain(&b).copied().collect();
        values.push(any_finite(&mut rng));
        for result in [
            welch(&a, &b, 0.95),
            paired(&a[..n_a.min(n_b)], &b[..n_a.min(n_b)], 0.95),
            welch(&values[..n_a], &values[n_a..], 0.95),
        ] {
            match result {
                Ok(found) => {
                    assert!(found.standard_error > 0.0, "{found:?}");
                    // The ends can round to the difference itself when the interval is
                    // narrower than the distance between floats there; they never cross it.
                    assert!(
                        found.interval.low <= found.difference
                            && found.difference <= found.interval.high,
                        "{found:?}"
                    );
                }
                Err(
                    CompareError::NoSpread { .. }
                    | CompareError::NotFiniteResult {
                        what: "standard error" | "difference" | "interval",
                    },
                ) => {}
                Err(other) => panic!("{other:?}"),
            }
        }
        if !is_constant(&a) {
            let stats = describe(&a, 0.95).unwrap();
            assert!(stats.std_dev.unwrap() > 0.0, "{a:?}");
        }
    }
}

// Rule 9.

#[test]
fn ordinary_numbers_agree_with_the_textbook_formulas() {
    let mut rng = Rng::new(9);
    let mut decided = [0_usize; 2];
    for _ in 0..4000 {
        let (n_a, n_b) = (rng.range(2, 25) as usize, rng.range(2, 25) as usize);
        let base = rng.between(-100.0, 100.0);
        let (spread_a, spread_b) = (
            10_f64.powf(rng.between(-3.0, 1.0)),
            10_f64.powf(rng.between(-3.0, 1.0)),
        );
        let gap = rng.between(-3.0, 3.0) * spread_a.max(spread_b);
        let a = group(&mut rng, n_a, base, spread_a);
        let b = group(&mut rng, n_b, base + gap, spread_b);
        let confidence = rng.pick(&LEVELS);
        let scale = base.abs() + spread_a + spread_b + gap.abs();
        for (found, plain) in [
            (
                welch(&a, &b, confidence).unwrap(),
                plain_welch(&a, &b, confidence),
            ),
            (
                paired(&a[..n_a.min(n_b)], &b[..n_a.min(n_b)], confidence).unwrap(),
                plain_paired(&a[..n_a.min(n_b)], &b[..n_a.min(n_b)], confidence),
            ),
        ] {
            near(
                found.difference,
                plain.difference,
                1e-12 * scale,
                "difference",
            );
            near(
                found.standard_error,
                plain.standard_error,
                1e-9 * plain.standard_error,
                "standard error",
            );
            near(
                found.degrees_of_freedom,
                plain.degrees_of_freedom,
                1e-9 * plain.degrees_of_freedom,
                "degrees of freedom",
            );
            near(found.interval.low, plain.low, 1e-9 * scale, "lower end");
            near(found.interval.high, plain.high, 1e-9 * scale, "upper end");
            if plain.low.abs() > 1e-8 * scale && plain.high.abs() > 1e-8 * scale {
                let verdict = decides(found.interval.low, found.interval.high);
                assert_eq!(verdict, decides(plain.low, plain.high));
                decided[verdict as usize] += 1;
            }
        }
        let stats = describe(&a, confidence).unwrap();
        near(stats.mean, plain_mean(&a), 1e-12 * scale, "mean");
        near(
            stats.std_dev.unwrap(),
            plain_variance(&a).sqrt(),
            1e-9 * spread_a,
            "standard deviation",
        );
    }
    assert!(decided[0] > 1000 && decided[1] > 1000, "{decided:?}");
}

// Examples worked out by hand.

/// The two-sided t quantile, as tests/compare_verdicts.rs checks it.
fn t(confidence: f64, degrees: f64) -> f64 {
    student_t_critical(confidence, degrees).unwrap()
}

#[test]
fn by_hand_neighbouring_floats_are_no_difference() {
    // u = 2^-52. A: 15 values 1 + u and 17 values 1. B: 17 values 1 + u and 15 values 1.
    // Means 1 + 15u/32 and 1 + 17u/32, difference 2u/32 = u/16.
    // Squared deviations of A: 15 * (17u/32)^2 + 17 * (15u/32)^2 = 8160 u^2 / 1024, over
    // 31: s^2 = 255/992 u^2; B the same. Standard error sqrt(2 * 255/992 / 32) u =
    // sqrt(255/15872) u = 0.1267517 u, degrees of freedom 2 * 31 = 62, t = (u/16) /
    // 0.1267517 u = 0.493 < t(0.975, 62) = 1.999: the interval holds 0, no winner.
    let mut a = [1.0; 32];
    a[..15].fill(1.0 + U);
    let mut b = [1.0; 32];
    b[..17].fill(1.0 + U);
    let result = welch(&a, &b, 0.95).unwrap();
    assert_eq!(result.difference, U / 16.0);
    near(
        result.standard_error,
        (255.0_f64 / 15872.0).sqrt() * U,
        1e-12 * U,
        "standard error",
    );
    near(result.degrees_of_freedom, 62.0, 1e-9, "degrees of freedom");
    let half = t(0.95, 62.0) * (255.0_f64 / 15872.0).sqrt() * U;
    near(result.interval.low, U / 16.0 - half, 1e-12 * U, "lower end");
    near(
        result.interval.high,
        U / 16.0 + half,
        1e-12 * U,
        "upper end",
    );
    assert!(result.interval.low < 0.0 && result.interval.high > 0.0);
    // The mean of A, 1 + 15u/32, rounds to 1; its spread is the one above.
    let stats = describe(&a, 0.95).unwrap();
    assert_eq!(stats.mean, 1.0);
    near(
        stats.std_dev.unwrap(),
        (255.0_f64 / 992.0).sqrt() * U,
        1e-12 * U,
        "standard deviation",
    );
    // Through a comparison: no difference shown.
    let comparison = compare_independent(&[
        variant_ending_at("A", &with_lr(0.001), &a),
        variant_ending_at("B", &with_lr(0.003), &b),
    ]);
    let verdict = &comparison.results.as_ref().unwrap().verdicts[0];
    assert!(
        matches!(verdict.judgement, Judgement::NoDifferenceShown { .. }),
        "{:?}",
        verdict.judgement
    );
    assert_eq!(verdict.observed_difference, U / 16.0);
}

#[test]
fn by_hand_a_huge_pair_does_not_hide_the_spread_of_the_others() {
    // A = 1e200, 0, 0 and B = 1e200, 0, 1. Differences 0, 0, 1: mean 1/3, squared
    // deviations 1/9 + 1/9 + 4/9 = 2/3, over 2: s^2 = 1/3, standard error
    // sqrt(1/3 / 3) = 1/3, 2 degrees of freedom, t(0.975, 2) = 4.3026527. Interval
    // 1/3 +- 1.4342176 = -1.1008843 to 1.7675509: it holds 0.
    let a = [1e200, 0.0, 0.0];
    let b = [1e200, 0.0, 1.0];
    let result = paired(&a, &b, 0.95).unwrap();
    near(result.difference, 1.0 / 3.0, 1e-15, "difference");
    near(result.standard_error, 1.0 / 3.0, 1e-15, "standard error");
    assert_eq!(result.degrees_of_freedom, 2.0);
    near(result.interval.low, -1.100_884_2, 1e-6, "lower end");
    near(result.interval.high, 1.767_550_9, 1e-6, "upper end");
    let mut options = CompareOptions::standard();
    options.design = Design::PairedBySeed;
    let comparison = compare(
        &[
            variant_ending_at("A", &with_lr(0.001), &a),
            variant_ending_at("B", &with_lr(0.003), &b),
        ],
        &options,
        &compare_limits(),
    )
    .unwrap();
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
fn by_hand_groups_of_different_size_and_spread() {
    // A = 1, 2, 3: mean 2, s^2 = 1. B = 3, 5, 7, 9: mean 6, s^2 = (9 + 1 + 1 + 9) / 3 =
    // 20/3. Parts s^2/n: 1/3 and 5/3, standard error sqrt(2), difference 4. Degrees of
    // freedom 2^2 / ((1/3)^2 / 2 + (5/3)^2 / 3) = 4 / (1/18 + 25/27) = 216/53 = 4.0754717.
    // t = 4 / sqrt(2) = 2.828, above t(0.975, 4) = 2.7764451, which is above the quantile at
    // 4.075 degrees: the interval lies above 0 and A has the lower loss.
    let result = welch(&[1.0, 2.0, 3.0], &[3.0, 5.0, 7.0, 9.0], 0.95).unwrap();
    near(result.difference, 4.0, 1e-15, "difference");
    near(
        result.standard_error,
        2.0_f64.sqrt(),
        1e-15,
        "standard error",
    );
    near(
        result.degrees_of_freedom,
        216.0 / 53.0,
        1e-12,
        "degrees of freedom",
    );
    assert!(result.interval.low > 4.0 - 2.776_445_1 * 2.0_f64.sqrt());
    assert!(result.interval.low > 0.0);
}

#[test]
fn by_hand_pairs_can_show_what_groups_cannot() {
    // A = 0, 10, 20 and B = 2, 13, 24 with the same seeds. Pairs: differences 2, 3, 4,
    // mean 3, s = 1, standard error 1/sqrt(3) = 0.5773503, t(0.975, 2) = 4.3026527, half
    // width 2.4841377: interval 0.5158623 to 5.4841377, above 0. As independent groups:
    // means 10 and 13, s^2 = 100 and 121, standard error sqrt(100/3 + 121/3) = 8.5829,
    // far wider than the difference 3: no difference shown.
    let (a, b) = ([0.0, 10.0, 20.0], [2.0, 13.0, 24.0]);
    let pairs = paired(&a, &b, 0.95).unwrap();
    near(pairs.difference, 3.0, 1e-15, "difference");
    near(
        pairs.standard_error,
        1.0 / 3.0_f64.sqrt(),
        1e-15,
        "standard error",
    );
    near(pairs.interval.low, 0.515_862_3, 1e-6, "lower end");
    near(pairs.interval.high, 5.484_137_7, 1e-6, "upper end");
    let groups = welch(&a, &b, 0.95).unwrap();
    near(
        groups.standard_error,
        (221.0_f64 / 3.0).sqrt(),
        1e-13,
        "standard error",
    );
    assert!(groups.interval.low < 0.0 && groups.interval.high > 0.0);
}

#[test]
fn by_hand_a_small_group_against_a_large_one() {
    // A = 0, 1, 2 (mean 1, s^2 = 1) against B = 100 copies of 1, 2, 3 (mean 2, s^2 =
    // 200/299). Parts 1/3 and 200/(299 * 300) = 2/897, standard error sqrt(301/897) =
    // 0.5792775. Degrees of freedom (301/897)^2 / ((1/3)^2 / 2 + (2/897)^2 / 299) =
    // 2.0268447. The 95% interval, -1.46106 to 3.46106, holds 0.
    let a = [0.0, 1.0, 2.0];
    let b = [1.0, 2.0, 3.0].repeat(100);
    let result = welch(&a, &b, 0.95).unwrap();
    near(result.difference, 1.0, 1e-14, "difference");
    near(
        result.standard_error,
        (301.0_f64 / 897.0).sqrt(),
        1e-14,
        "standard error",
    );
    let part_a = 1.0_f64 / 3.0;
    let part_b = 2.0_f64 / 897.0;
    let degrees = (part_a + part_b).powi(2) / (part_a * part_a / 2.0 + part_b * part_b / 299.0);
    near(
        result.degrees_of_freedom,
        degrees,
        1e-12,
        "degrees of freedom",
    );
    near(degrees, 2.026_844_7, 1e-6, "degrees of freedom by hand");
    near(result.interval.low, -1.46106, 1e-5, "lower end");
    near(result.interval.high, 3.46106, 1e-5, "upper end");
}

#[test]
fn by_hand_values_next_to_the_smallest_float() {
    // d = 2^-1074, the smallest positive float. A = 0, d, 2d and B = 3d, 4d, 5d: in units of
    // d this is 0, 1, 2 against 3, 4, 5, means 1 and 4, s = 1 each, standard error
    // sqrt(2/3), 4 degrees of freedom; t(0.975, 4) = 2.7764451, half width 2.2669 units,
    // interval 0.733 to 5.267 units: B is higher, A has the lower loss. The same holds
    // whether the units are d or 1.
    let d = f64::from_bits(1);
    let tiny = welch(&[0.0, d, 2.0 * d], &[3.0 * d, 4.0 * d, 5.0 * d], 0.95);
    let plain = welch(&[0.0, 1.0, 2.0], &[3.0, 4.0, 5.0], 0.95).unwrap();
    near(
        plain.interval.low,
        3.0 - 2.776_445_1 * (2.0_f64 / 3.0).sqrt(),
        1e-6,
        "lower end",
    );
    match tiny {
        // The interval in units of d: its ends round to whole multiples of d, never across 0.
        Ok(found) => {
            assert!(found.interval.low > 0.0, "{found:?}");
            assert_eq!(found.difference, 3.0 * d);
        }
        Err(error) => assert_eq!(
            error,
            CompareError::NotFiniteResult {
                what: "standard error"
            }
        ),
    }
}
