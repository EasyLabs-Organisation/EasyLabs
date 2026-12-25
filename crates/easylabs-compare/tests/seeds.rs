//! The summary of a group of runs that differ only in their seed, checked against hand
//! calculations, against an independent computation with other formulas, and against a
//! printed table of Student's t distribution; and the comparison of two such groups.

mod common;

use common::{compare_limits, recipe, variant_ending_at, with_lr};
use easylabs_compare::{
    CompareError, CompareLimits, CompareOptions, Design, Judgement, LeftOutReason,
    MIN_RUNS_FOR_INTERVAL, NotEstablishedReason, SeedGroupComparison, SeedNoInterval,
    SeedNotJudged, SeedOutcome, SeedRun, SeedRunState, SeedSummary, compare, compare_seed_groups,
    design_for_seed_groups, paired, student_t_critical, summarize_seeds, welch,
};
use easylabs_ir::{BlockId, BlockUse, LossMeasure, ParamValue};
use std::collections::{BTreeMap, BTreeSet};

fn close(found: f64, expected: f64, tolerance: f64) {
    assert!(
        (found - expected).abs() <= tolerance,
        "found {found}, expected {expected} (tolerance {tolerance})"
    );
}

fn measured(seed: u64, value: f64) -> SeedRun {
    SeedRun {
        seed,
        run_id: format!("run-{seed}"),
        outcome: SeedOutcome::Measured { value },
    }
}

/// Runs with the seeds 1, 2, 3, ... and the given values.
fn group(values: &[f64]) -> Vec<SeedRun> {
    values
        .iter()
        .enumerate()
        .map(|(index, value)| measured(index as u64 + 1, *value))
        .collect()
}

fn summary(values: &[f64]) -> SeedSummary {
    summarize_seeds(&group(values), 0.95, &compare_limits()).unwrap()
}

/// The loss of a run, as every value here is measured unless a test says otherwise.
fn loss_measure() -> LossMeasure {
    LossMeasure {
        loss: Some(BlockUse {
            id: BlockId::new("std.cross_entropy"),
            params: BTreeMap::new(),
        }),
        loss_sha256: None,
        from_pairs: false,
        data_sha256: "a".repeat(64),
    }
}

/// Compares two groups whose values were measured in the same way.
fn compared_groups(
    a: &SeedSummary,
    b: &SeedSummary,
    confidence: f64,
) -> Result<SeedGroupComparison, CompareError> {
    compare_seed_groups(a, b, &[loss_measure(), loss_measure()], confidence)
}

/// Two-sided critical values of Student's t distribution, from the table "Critical values of
/// the Student's t distribution" of the NIST/SEMATECH e-Handbook of Statistical Methods,
/// section 1.3.6.7.2 (columns 0.025 and 0.005 of the upper tail, that is confidence 0.95
/// and 0.99), printed to three decimals.
const NIST_T_95: [f64; 30] = [
    12.706, 4.303, 3.182, 2.776, 2.571, 2.447, 2.365, 2.306, 2.262, 2.228, 2.201, 2.179, 2.160,
    2.145, 2.131, 2.120, 2.110, 2.101, 2.093, 2.086, 2.080, 2.074, 2.069, 2.064, 2.060, 2.056,
    2.052, 2.048, 2.045, 2.042,
];
const NIST_T_99: [f64; 10] = [
    63.657, 9.925, 5.841, 4.604, 4.032, 3.707, 3.499, 3.355, 3.250, 3.169,
];

#[test]
fn the_t_quantiles_of_the_intervals_match_the_printed_table() {
    for (index, expected) in NIST_T_95.iter().enumerate() {
        let degrees = index as f64 + 1.0;
        close(student_t_critical(0.95, degrees).unwrap(), *expected, 5e-4);
    }
    for (index, expected) in NIST_T_99.iter().enumerate() {
        let degrees = index as f64 + 1.0;
        close(student_t_critical(0.99, degrees).unwrap(), *expected, 5e-4);
    }
}

#[test]
fn three_losses_give_the_mean_the_spread_and_the_interval_by_hand() {
    // 2.1, 2.3, 2.2: mean 2.2; deviations -0.1, 0.1, 0; s^2 = 0.02 / 2 = 0.01, s = 0.1;
    // half width t(0.95, 2) * s / sqrt(3) = 4.302653 * 0.057735027 = 0.248414.
    let found = summary(&[2.1, 2.3, 2.2]);
    assert_eq!(found.runs, 3);
    assert!(found.is_complete());
    close(found.mean.unwrap(), 2.2, 1e-15);
    close(found.std_dev.unwrap(), 0.1, 1e-15);
    let interval = found.interval.unwrap();
    close(interval.low, 2.2 - 0.248_414, 1e-6);
    close(interval.high, 2.2 + 0.248_414, 1e-6);
    close(found.half_width().unwrap(), 0.248_414, 1e-6);
    assert_eq!(found.no_interval, None);
    assert_eq!(found.min, Some(2.1));
    assert_eq!(found.max, Some(2.3));
}

#[test]
fn five_values_give_the_interval_by_hand() {
    // 1..5: mean 3, s^2 = 10 / 4 = 2.5, s / sqrt(5) = sqrt(0.5); t(0.95, 4) = 2.776445.
    let found = summary(&[4.0, 1.0, 5.0, 2.0, 3.0]);
    close(found.mean.unwrap(), 3.0, 0.0);
    close(found.std_dev.unwrap(), 2.5_f64.sqrt(), 1e-15);
    close(
        found.half_width().unwrap(),
        2.776_445 * 0.5_f64.sqrt(),
        1e-6,
    );
}

/// A sequence of numbers from a fixed linear congruential generator, between `low` and
/// `high`; the test needs many different values, not good random numbers.
fn numbers(count: usize, low: f64, high: f64, mut state: u64) -> Vec<f64> {
    (0..count)
        .map(|_| {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            let unit = (state >> 11) as f64 / (1_u64 << 53) as f64;
            low + (high - low) * unit
        })
        .collect()
}

#[test]
fn the_summary_matches_an_independent_computation_with_other_formulas() {
    for (count, low, high, state) in [
        (3, 1.0, 3.0, 1),
        (5, 0.5, 0.6, 2),
        (10, 2.0, 2.000_001, 3),
        (32, 1e-6, 2e-6, 4),
        (50, 100.0, 1e6, 5),
    ] {
        let values = numbers(count, low, high, state);
        let found = summary(&values);
        // The mean, summed from the back.
        let n = count as f64;
        let mean = values.iter().rev().sum::<f64>() / n;
        // The variance as the mean of the squared differences of all pairs:
        // s^2 = sum over i < j of (x_i - x_j)^2 / (n (n - 1)), which needs no mean at all.
        let mut pairs = 0.0;
        for (index, first) in values.iter().enumerate() {
            for second in &values[index + 1..] {
                pairs += (first - second) * (first - second);
            }
        }
        let deviation = (pairs / (n * (n - 1.0))).sqrt();
        let t = student_t_critical(0.95, n - 1.0).unwrap();
        let half = t * deviation / n.sqrt();
        let scale = high.abs().max(low.abs());
        close(found.mean.unwrap(), mean, 1e-13 * scale);
        close(found.std_dev.unwrap(), deviation, 1e-9 * deviation);
        // The ends of the interval are rounded to the precision of the mean, so half their
        // distance is as exact as the ends, not as the spread.
        close(found.half_width().unwrap(), half, 1e-12 * scale);
        let interval = found.interval.unwrap();
        close(interval.low, mean - half, 1e-12 * scale);
        close(interval.high, mean + half, 1e-12 * scale);
    }
}

#[test]
fn the_order_of_the_runs_does_not_change_a_single_bit() {
    let values = numbers(9, 1.0, 4.0, 11);
    let forward = group(&values);
    let mut backward = forward.clone();
    backward.reverse();
    let limits = compare_limits();
    assert_eq!(
        summarize_seeds(&forward, 0.95, &limits).unwrap(),
        summarize_seeds(&backward, 0.95, &limits).unwrap()
    );
}

#[test]
fn a_single_run_has_no_spread_rather_than_a_spread_of_zero() {
    let found = summary(&[2.5]);
    assert_eq!(found.mean, Some(2.5));
    assert_eq!(found.std_dev, None);
    assert_eq!(found.interval, None);
    assert_eq!(found.no_interval, Some(SeedNoInterval::SingleRun));
}

#[test]
fn two_runs_have_a_spread_but_no_interval() {
    let found = summary(&[2.0, 3.0]);
    close(found.std_dev.unwrap(), 0.5_f64.sqrt(), 1e-15);
    assert_eq!(found.interval, None);
    assert_eq!(found.half_width(), None);
    assert_eq!(
        found.no_interval,
        Some(SeedNoInterval::TooFewRuns {
            counted: 2,
            needed: MIN_RUNS_FOR_INTERVAL
        })
    );
    assert_eq!(MIN_RUNS_FOR_INTERVAL, 3);
}

#[test]
fn equal_values_have_a_spread_of_zero_and_no_interval() {
    let found = summary(&[1.25, 1.25, 1.25, 1.25]);
    assert_eq!(found.std_dev, Some(0.0));
    assert_eq!(found.interval, None);
    assert_eq!(found.no_interval, Some(SeedNoInterval::NoSpread));
}

#[test]
fn runs_without_a_value_are_named_and_never_counted() {
    let runs = vec![
        measured(5, 2.0),
        SeedRun {
            seed: 1,
            run_id: "run-1".into(),
            outcome: SeedOutcome::NotFinished {
                state: SeedRunState::Cancelled,
            },
        },
        measured(3, f64::NAN),
        measured(4, 3.0),
        SeedRun {
            seed: 2,
            run_id: String::new(),
            outcome: SeedOutcome::NotFinished {
                state: SeedRunState::NotStarted,
            },
        },
        measured(6, f64::INFINITY),
        SeedRun {
            seed: 7,
            run_id: "run-7".into(),
            outcome: SeedOutcome::NotMeasured {
                code: "EL-WORKER-012".into(),
            },
        },
        SeedRun {
            seed: 8,
            run_id: "run-8".into(),
            outcome: SeedOutcome::NotFinished {
                state: SeedRunState::Failed,
            },
        },
        measured(9, f64::NEG_INFINITY),
        measured(10, 4.0),
    ];
    let found = summarize_seeds(&runs, 0.95, &compare_limits()).unwrap();
    assert_eq!(found.runs, 10);
    assert!(!found.is_complete());
    let counted: Vec<u64> = found.counted.iter().map(|run| run.seed).collect();
    assert_eq!(counted, [4, 5, 10]);
    close(found.mean.unwrap(), 3.0, 0.0);
    let left: Vec<(u64, LeftOutReason)> = found
        .left_out
        .iter()
        .map(|run| (run.seed, run.reason.clone()))
        .collect();
    let not_finished = |state| LeftOutReason::NotFinished { state };
    let not_finite = |value: &str| LeftOutReason::NotFinite {
        value: value.to_owned(),
    };
    assert_eq!(
        left,
        [
            (1, not_finished(SeedRunState::Cancelled)),
            (2, not_finished(SeedRunState::NotStarted)),
            (3, not_finite("NaN")),
            (6, not_finite("inf")),
            (
                7,
                LeftOutReason::NotMeasured {
                    code: "EL-WORKER-012".into()
                }
            ),
            (8, not_finished(SeedRunState::Failed)),
            (9, not_finite("-inf")),
        ]
    );
    assert_eq!(found.seeds().len(), 10);
    // The summary can be written and read back: no number in it is NaN or infinite.
    let json = serde_json::to_string(&found).unwrap();
    assert_eq!(serde_json::from_str::<SeedSummary>(&json).unwrap(), found);
}

#[test]
fn a_group_where_no_run_counts_has_no_numbers() {
    let runs = vec![SeedRun {
        seed: 1,
        run_id: String::new(),
        outcome: SeedOutcome::NotFinished {
            state: SeedRunState::NotStarted,
        },
    }];
    let found = summarize_seeds(&runs, 0.95, &compare_limits()).unwrap();
    assert_eq!(found.mean, None);
    assert_eq!(found.std_dev, None);
    assert_eq!(found.no_interval, Some(SeedNoInterval::NoRuns));
    assert_eq!(found.left_out.len(), 1);
}

#[test]
fn a_group_that_makes_no_sense_is_refused_with_its_code() {
    let limits = compare_limits();
    let empty = summarize_seeds(&[], 0.95, &limits).unwrap_err();
    assert_eq!(empty, CompareError::EmptySeedGroup);
    assert_eq!(empty.code(), "EL-CMP-031");
    let twice = summarize_seeds(&[measured(4, 1.0), measured(4, 2.0)], 0.95, &limits).unwrap_err();
    assert_eq!(twice, CompareError::DuplicateSeed { seed: 4 });
    assert_eq!(twice.code(), "EL-CMP-032");
    let mut same_name = measured(5, 2.0);
    same_name.run_id = "run-4".into();
    let named = summarize_seeds(&[measured(4, 1.0), same_name], 0.95, &limits).unwrap_err();
    assert_eq!(named.code(), "EL-CMP-023");
    let small = CompareLimits {
        max_runs: 2,
        ..limits
    };
    let many = summarize_seeds(&group(&[1.0, 2.0, 3.0]), 0.95, &small).unwrap_err();
    assert_eq!(
        many,
        CompareError::TooManyRuns {
            found: 3,
            maximum: 2
        }
    );
    for confidence in [0.0, 1.0, f64::NAN] {
        let refused = summarize_seeds(&group(&[1.0]), confidence, &limits).unwrap_err();
        assert_eq!(refused.code(), "EL-CMP-017");
    }
    // Two runs that were not started yet have no name; that is not a repeated name.
    let waiting = |seed| SeedRun {
        seed,
        run_id: String::new(),
        outcome: SeedOutcome::NotFinished {
            state: SeedRunState::NotStarted,
        },
    };
    assert!(summarize_seeds(&[waiting(1), waiting(2)], 0.95, &limits).is_ok());
}

#[test]
fn groups_with_the_same_seeds_are_compared_in_pairs_by_hand() {
    // Differences 1, 1.5, 1.5: mean 4/3, s^2 = (1/9 + 1/36 + 1/36) / 2 = 1/12,
    // standard error sqrt(1/12) / sqrt(3) = 1/6, half width 4.302653 / 6 = 0.717109.
    let a = summary(&[1.0, 2.0, 3.0]);
    let b = summary(&[2.0, 3.5, 4.5]);
    let found = compared_groups(&a, &b, 0.95).unwrap();
    assert_eq!(found.design, Design::PairedBySeed);
    let difference = found.difference.unwrap();
    close(difference.difference, 4.0 / 3.0, 1e-15);
    close(difference.standard_error, 1.0 / 6.0, 1e-15);
    close(difference.interval.low, 4.0 / 3.0 - 0.717_109, 1e-6);
    close(difference.interval.high, 4.0 / 3.0 + 0.717_109, 1e-6);
    assert_eq!(difference.degrees_of_freedom, 2.0);
    assert_eq!(found.differ, Some(true));
    assert_eq!(found.not_judged, None);
    assert_eq!(
        difference,
        paired(&[1.0, 2.0, 3.0], &[2.0, 3.5, 4.5], 0.95).unwrap()
    );
}

#[test]
fn pairs_are_formed_by_seed_whatever_the_order_of_the_runs() {
    let a = summarize_seeds(
        &[measured(9, 3.0), measured(2, 1.0), measured(5, 2.0)],
        0.95,
        &compare_limits(),
    )
    .unwrap();
    let b = summarize_seeds(
        &[measured(5, 3.5), measured(9, 4.5), measured(2, 2.0)],
        0.95,
        &compare_limits(),
    )
    .unwrap();
    let found = compared_groups(&a, &b, 0.95).unwrap();
    assert_eq!(
        found.difference.unwrap(),
        paired(&[1.0, 2.0, 3.0], &[2.0, 3.5, 4.5], 0.95).unwrap()
    );
}

#[test]
fn groups_without_a_shared_seed_are_compared_as_independent_groups() {
    let a = summary(&[1.0, 2.0, 3.0]);
    let b = summarize_seeds(
        &[measured(11, 1.5), measured(12, 2.0), measured(13, 4.0)],
        0.95,
        &compare_limits(),
    )
    .unwrap();
    let found = compared_groups(&a, &b, 0.95).unwrap();
    assert_eq!(found.design, Design::Independent);
    assert_eq!(
        found.difference.unwrap(),
        welch(&[1.0, 2.0, 3.0], &[1.5, 2.0, 4.0], 0.95).unwrap()
    );
    assert_eq!(found.differ, Some(false));
}

#[test]
fn groups_are_not_judged_on_an_unsure_basis() {
    let full = summary(&[1.0, 2.0, 3.0]);
    // Some seeds shared, some not.
    let partly = summarize_seeds(
        &[measured(1, 1.0), measured(2, 2.0), measured(7, 3.0)],
        0.95,
        &compare_limits(),
    )
    .unwrap();
    let found = compared_groups(&full, &partly, 0.95).unwrap();
    assert_eq!(found.not_judged, Some(SeedNotJudged::PartlySharedSeeds));
    assert_eq!(found.difference, None);
    assert_eq!(found.differ, None);
    // A run left out.
    let mut runs = group(&[1.0, 2.0, 3.0]);
    runs[1].outcome = SeedOutcome::NotFinished {
        state: SeedRunState::Interrupted,
    };
    let incomplete = summarize_seeds(&runs, 0.95, &compare_limits()).unwrap();
    let found = compared_groups(&full, &incomplete, 0.95).unwrap();
    assert_eq!(found.not_judged, Some(SeedNotJudged::Incomplete));
    // Too few runs.
    let found = compared_groups(&summary(&[1.0, 2.0]), &summary(&[2.0, 3.0]), 0.95).unwrap();
    assert_eq!(
        found.not_judged,
        Some(SeedNotJudged::TooFewRuns {
            counted: 2,
            needed: 3
        })
    );
    // Differences of the pairs without spread.
    let found = compared_groups(&full, &summary(&[2.0, 3.0, 4.0]), 0.95).unwrap();
    assert_eq!(found.not_judged, Some(SeedNotJudged::NoSpread));
    assert!(compared_groups(&full, &full, 1.5).is_err());
}

#[test]
fn values_that_were_measured_in_different_ways_are_not_judged() {
    let (a, b) = (summary(&[1.0, 2.0, 3.0]), summary(&[2.0, 3.5, 4.5]));
    let mut other_block = loss_measure();
    other_block.loss.as_mut().unwrap().id = BlockId::new("std.mean_squared_error");
    let mut other_settings = loss_measure();
    let settings = &mut other_settings.loss.as_mut().unwrap().params;
    settings.insert("label_smoothing".to_owned(), ParamValue::Float(0.1));
    let other_version = LossMeasure {
        loss_sha256: Some("b".repeat(64)),
        ..loss_measure()
    };
    let other_data = LossMeasure {
        data_sha256: "b".repeat(64),
        ..loss_measure()
    };
    let from_pairs = LossMeasure {
        from_pairs: true,
        ..loss_measure()
    };
    for (other, reason) in [
        (other_block, SeedNotJudged::DifferentLoss),
        (other_settings, SeedNotJudged::DifferentLoss),
        (other_version, SeedNotJudged::DifferentLoss),
        (other_data, SeedNotJudged::DifferentData),
        (from_pairs, SeedNotJudged::PairsAndLoss),
    ] {
        // Whichever run it is that was measured in another way.
        let measures = [loss_measure(), loss_measure(), other];
        let found = compare_seed_groups(&a, &b, &measures, 0.95).unwrap();
        assert_eq!(found.not_judged, Some(reason), "{measures:?}");
        assert_eq!((found.differ, found.difference), (None, None));
    }
    assert_eq!(compared_groups(&a, &b, 0.95).unwrap().differ, Some(true));
}

#[test]
fn the_design_for_two_groups_follows_their_seeds() {
    let set = |seeds: &[u64]| seeds.iter().copied().collect::<BTreeSet<u64>>();
    assert_eq!(
        design_for_seed_groups(&set(&[1, 2, 3]), &set(&[3, 2, 1])),
        Design::PairedBySeed
    );
    assert_eq!(
        design_for_seed_groups(&set(&[1, 2, 3]), &set(&[4, 5, 6])),
        Design::Independent
    );
    assert_eq!(
        design_for_seed_groups(&set(&[1, 2, 3]), &set(&[3, 4, 5])),
        Design::Unstated
    );
    assert_eq!(
        design_for_seed_groups(&set(&[1, 2]), &set(&[1, 2, 3])),
        Design::Unstated
    );
}

/// The comparison of loss curves judges two groups with the same seeds only once it is
/// told how they relate; the design for seed groups tells it, and the pairs are then formed
/// by seed.
#[test]
fn the_curve_comparison_pairs_two_seed_groups_with_the_design_for_seed_groups() {
    let a = variant_ending_at("a", &recipe(), &[1.0, 1.2, 1.1, 1.3]);
    let b = variant_ending_at("b", &with_lr(0.5), &[0.8, 1.05, 0.9, 1.2]);
    let seeds = |variant: &easylabs_compare::Variant| -> BTreeSet<u64> {
        variant.runs.iter().map(|run| run.recipe().seed).collect()
    };
    let variants = [a.clone(), b.clone()];
    let unstated = compare(&variants, &CompareOptions::standard(), &compare_limits()).unwrap();
    let verdict = &unstated.results.as_ref().unwrap().verdicts[0];
    assert!(matches!(
        verdict.judgement,
        Judgement::NotEstablished {
            reason: NotEstablishedReason::DesignNotStated { .. }
        }
    ));
    let mut options = CompareOptions::standard();
    options.design = design_for_seed_groups(&seeds(&a), &seeds(&b));
    assert_eq!(options.design, Design::PairedBySeed);
    let judged = compare(&variants, &options, &compare_limits()).unwrap();
    let verdict = &judged.results.as_ref().unwrap().verdicts[0];
    assert_eq!(verdict.design, Design::PairedBySeed);
    assert_eq!(verdict.pairs, Some(4));
    // Differences 0.2, 0.15, 0.2, 0.1 all below zero for b: b is lower in every pair.
    assert!(
        matches!(&verdict.judgement, Judgement::Different { better, .. } if better == "b"),
        "{:?}",
        verdict.judgement
    );
}

#[test]
fn an_interval_that_ends_at_zero_gives_no_verdict_on_two_groups() {
    // The differences of the pairs are m - 1, m, m + 1: their mean is m, their spread 1, so
    // the interval ends at 0 where m is t / sqrt(3) with 2 degrees of freedom.
    let border = student_t_critical(0.95, 2.0).unwrap() / 3.0_f64.sqrt();
    let compared = |m: f64| {
        compared_groups(
            &summary(&[0.0, 0.0, 0.0]),
            &summary(&[m - 1.0, m, m + 1.0]),
            0.95,
        )
        .unwrap()
    };
    for sign in [1.0, -1.0] {
        let at = compared(sign * border);
        assert_eq!(at.design, Design::PairedBySeed);
        assert_eq!(at.differ, None, "{at:?}");
        assert_eq!(at.not_judged, Some(SeedNotJudged::AtTheBorder));
        // The interval itself is shown.
        assert!(at.difference.is_some());
        let clear = compared(sign * border * (1.0 + 1e-6));
        assert_eq!((clear.differ, clear.not_judged), (Some(true), None));
        let inside = compared(sign * border * (1.0 - 1e-6));
        assert_eq!((inside.differ, inside.not_judged), (Some(false), None));
    }
}
