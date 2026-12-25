//! The verdict on pairs of variants: when it is withheld, when it is given, and at what level.

mod common;

use common::*;
use easylabs_compare::{
    Caveat, CompareOptions, Correction, Estimate, Judgement, Method, NotEstablishedReason,
    RunRecord, compare, student_t_critical, welch,
};
#[test]
fn one_run_per_variant_shows_the_difference_but_does_not_claim_it() {
    // A ends at 1.0 and B at 0.5: B looks better, from one run each.
    let a = single("A", &with_lr(0.001), &[4.0, 3.0, 2.0, 1.0]);
    let b = single("B", &with_lr(0.003), &[4.0, 2.0, 1.0, 0.5]);
    let comparison = run_compare(&[a, b]);
    assert!(comparison.blockers.is_empty());
    let results = comparison.results.as_ref().unwrap();
    assert_eq!(
        (results.first_common_step, results.last_common_step),
        (1, 4)
    );
    let verdict = &results.verdicts[0];
    assert_eq!((verdict.a.as_str(), verdict.b.as_str()), ("A", "B"));
    assert_eq!((verdict.n_a, verdict.n_b), (1, 1));
    assert_eq!((verdict.mean_a, verdict.mean_b), (1.0, 0.5));
    assert_eq!(verdict.observed_difference, -0.5);
    assert_eq!(
        verdict.judgement,
        Judgement::NotEstablished {
            reason: NotEstablishedReason::TooFewRuns { needed: 3 }
        }
    );
}

#[test]
fn clearly_separated_groups_are_told_apart() {
    // Final losses A = 1.0, 1.1, 0.9 and B = 2.0, 2.2, 1.8 (hand calculation in tests/stats.rs):
    // difference 1.0, standard error sqrt(1/60), 50/17 degrees of freedom.
    let a = variant_ending_at("A", &with_lr(0.001), &[1.0, 1.1, 0.9]);
    let b = variant_ending_at("B", &with_lr(0.003), &[2.0, 2.2, 1.8]);
    let comparison = compare_independent(&[a, b]);
    let Judgement::Different {
        better,
        interval,
        confidence,
        degrees_of_freedom,
        method,
    } = verdict_of(&comparison, 0).clone()
    else {
        panic!("expected a difference: {:?}", verdict_of(&comparison, 0));
    };
    assert_eq!(better, "A");
    assert_eq!(
        method,
        Method::of(Estimate::WelchDifference, Correction::None)
    );
    assert_eq!(confidence, 0.95);
    close(degrees_of_freedom, 50.0 / 17.0);
    // The quantile at 50/17 degrees of freedom is in no table; it is found here by
    // integrating the density, which shares nothing with the crate's own way.
    let t = t_quantile_by_integration(0.95, 50.0 / 17.0);
    assert!(t > 3.1824463 && t < 3.40);
    let found = student_t_critical(0.95, 50.0 / 17.0).unwrap();
    assert!((found - t).abs() <= 1e-9, "{found} against {t}");
    let se = (1.0_f64 / 60.0).sqrt();
    close(interval.low, 1.0 - t * se);
    close(interval.high, 1.0 + t * se);
    assert!(interval.low > 0.0);
    let results = comparison.results.as_ref().unwrap();
    close(results.verdicts[0].mean_a, 1.0);
    close(results.verdicts[0].mean_b, 2.0);
    // The group of A as a whole.
    let stats = comparison.variants[0].score.as_ref().unwrap();
    assert_eq!(stats.n, 3);
    close(stats.mean, 1.0);
    close(stats.std_dev.unwrap(), 0.1);
}

#[test]
fn overlapping_groups_are_not_told_apart() {
    // A = 1.0, 1.2, 0.8 and B = 1.1, 1.3, 0.9: difference 0.1, standard error sqrt(.08 / 3),
    // 4 degrees of freedom, t = 2.7764451: the interval is -0.353 to 0.553 and holds 0.
    let a = variant_ending_at("A", &with_lr(0.001), &[1.0, 1.2, 0.8]);
    let b = variant_ending_at("B", &with_lr(0.003), &[1.1, 1.3, 0.9]);
    let comparison = compare_independent(&[a, b]);
    let Judgement::NoDifferenceShown {
        interval,
        degrees_of_freedom,
        ..
    } = verdict_of(&comparison, 0).clone()
    else {
        panic!("expected no difference: {:?}", verdict_of(&comparison, 0));
    };
    close(degrees_of_freedom, 4.0);
    let half = 2.7764451 * (0.08_f64 / 3.0).sqrt();
    assert!((interval.low - (0.1 - half)).abs() < 1e-5);
    assert!((interval.high - (0.1 + half)).abs() < 1e-5);
    assert!(interval.low < 0.0 && interval.high > 0.0);
}

#[test]
fn the_number_of_runs_needed_is_the_callers_choice() {
    let a = || variant_ending_at("A", &with_lr(0.001), &[1.0, 1.2]);
    let b = || variant_ending_at("B", &with_lr(0.003), &[3.0, 3.2]);
    // Two runs each are too few for the standard rule.
    let comparison = run_compare(&[a(), b()]);
    assert_eq!(
        verdict_of(&comparison, 0),
        &Judgement::NotEstablished {
            reason: NotEstablishedReason::TooFewRuns { needed: 3 }
        }
    );
    // Allowed by the caller: variances .02 and .02, variance of each mean .01, standard
    // error sqrt(.02), 2 degrees of freedom, t = 4.3026527, difference 2.0.
    let mut options = independent();
    options.min_runs_per_variant = 2;
    let comparison = compare(&[a(), b()], &options, &compare_limits()).unwrap();
    let Judgement::Different {
        interval,
        degrees_of_freedom,
        ..
    } = verdict_of(&comparison, 0).clone()
    else {
        panic!("expected a difference");
    };
    close(degrees_of_freedom, 2.0);
    let half = 4.3026527 * 0.02_f64.sqrt();
    assert!((interval.low - (2.0 - half)).abs() < 1e-5);
    assert!((interval.high - (2.0 + half)).abs() < 1e-5);
    // The other variant being short is enough to stop the verdict.
    let c = variant_ending_at("C", &with_lr(0.003), &[3.0, 3.2, 3.1]);
    let comparison = compare(&[a(), c], &CompareOptions::standard(), &compare_limits()).unwrap();
    assert!(matches!(
        verdict_of(&comparison, 0),
        Judgement::NotEstablished {
            reason: NotEstablishedReason::TooFewRuns { .. }
        }
    ));
}

#[test]
fn repeating_a_seed_is_not_a_second_run() {
    let mut a = variant_ending_at("A", &with_lr(0.001), &[1.0, 1.0, 1.0]);
    for run in &mut a.runs[1..] {
        let mut recipe = run.recipe().clone();
        recipe.seed = 1;
        let manifest = pinned_manifest(run.run_id(), &recipe, &graph());
        let events = complete_events(run.run_id(), &[4.0, 3.0, 2.0, 1.0]);
        *run = RunRecord::new(
            manifest,
            recipe,
            graph(),
            &log(events),
            &learning_limits(),
            &compare_limits(),
        )
        .unwrap();
    }
    let b = variant_ending_at("B", &with_lr(0.003), &[2.0, 2.2, 1.8]);
    let comparison = run_compare(&[a, b]);
    assert_eq!(
        verdict_of(&comparison, 0),
        &Judgement::NotEstablished {
            reason: NotEstablishedReason::RepeatedSeeds {
                variant: "A".into()
            }
        }
    );
}

#[test]
fn groups_without_any_spread_are_not_decided_but_flagged() {
    // The difference 1 is real, but with no spread Welch's interval is not defined, so the
    // verdict is withheld and says why.
    let a = variant_ending_at("A", &with_lr(0.001), &[1.0, 1.0, 1.0]);
    let b = variant_ending_at("B", &with_lr(0.003), &[2.0, 2.0, 2.0]);
    let comparison = compare_independent(&[a, b]);
    assert_eq!(
        verdict_of(&comparison, 0),
        &Judgement::NotEstablished {
            reason: NotEstablishedReason::NoSpread {
                variants: vec!["A".into(), "B".into()]
            }
        }
    );
    assert_eq!(
        comparison.results.as_ref().unwrap().verdicts[0].observed_difference,
        1.0
    );
    assert!(
        comparison
            .caveats
            .iter()
            .any(|caveat| matches!(caveat, Caveat::NoSpread { .. }))
    );
    // One variant without spread is enough to withhold the verdict.
    let a = variant_ending_at("A", &with_lr(0.001), &[1.0, 1.0, 1.0]);
    let b = variant_ending_at("B", &with_lr(0.003), &[2.0, 2.2, 1.8]);
    assert_eq!(
        verdict_of(&compare_independent(&[a, b]), 0),
        &Judgement::NotEstablished {
            reason: NotEstablishedReason::NoSpread {
                variants: vec!["A".into()]
            }
        }
    );
}

#[test]
fn three_variants_get_a_stricter_level_for_each_pair() {
    let a = variant_ending_at("A", &with_lr(0.001), &[1.0, 1.1, 0.9]);
    let b = variant_ending_at("B", &with_lr(0.003), &[2.0, 2.2, 1.8]);
    let c = variant_ending_at("C", &with_lr(0.002), &[1.0, 1.2, 0.8]);
    let comparison = compare_independent(&[a, b, c]);
    let results = comparison.results.as_ref().unwrap();
    // Three pairs share the 5 % risk: each is judged at 1 - 0.05 / 3.
    let level = 1.0 - 0.05 / 3.0;
    close(results.adjusted_confidence, level);
    let pairs: Vec<(&str, &str)> = results
        .verdicts
        .iter()
        .map(|verdict| (verdict.a.as_str(), verdict.b.as_str()))
        .collect();
    assert_eq!(pairs, [("A", "B"), ("A", "C"), ("B", "C")]);
    let Judgement::Different {
        interval,
        confidence,
        ..
    } = verdict_of(&comparison, 0).clone()
    else {
        panic!("expected a difference");
    };
    close(confidence, level);
    let reference = welch(&[1.0, 1.1, 0.9], &[2.0, 2.2, 1.8], level).unwrap();
    close(interval.low, reference.interval.low);
    close(interval.high, reference.interval.high);
    let narrow = welch(&[1.0, 1.1, 0.9], &[2.0, 2.2, 1.8], 0.95).unwrap();
    assert!(interval.low < narrow.interval.low);
    // A and C have the same mean: nothing to tell apart.
    assert!(matches!(
        verdict_of(&comparison, 1),
        Judgement::NoDifferenceShown { .. }
    ));
}

#[test]
fn the_level_is_the_callers_choice() {
    let a = variant_ending_at("A", &with_lr(0.001), &[1.0, 1.2, 0.8]);
    let b = variant_ending_at("B", &with_lr(0.003), &[1.1, 1.3, 0.9]);
    let mut options = independent();
    options.confidence = 0.5;
    let comparison = compare(&[a, b], &options, &compare_limits()).unwrap();
    // At 50 % the interval of the difference 0.1 is narrow enough to exclude 0 only if the
    // t quantile is small; check against the reference rather than assume.
    let reference = welch(&[1.0, 1.2, 0.8], &[1.1, 1.3, 0.9], 0.5).unwrap();
    let excludes_zero = reference.interval.low > 0.0 || reference.interval.high < 0.0;
    assert_eq!(
        matches!(verdict_of(&comparison, 0), Judgement::Different { .. }),
        excludes_zero
    );
    assert_eq!(
        comparison.results.as_ref().unwrap().adjusted_confidence,
        0.5
    );
}

/// The natural log of the gamma function for `x >= 0.5`, by the Lanczos approximation
/// (C. Lanczos, SIAM J. Numer. Anal. B 1, 1964) with the common coefficients for g = 7 and
/// nine terms, good to about 1e-15.
fn ln_gamma(x: f64) -> f64 {
    const COEFFICIENTS: [f64; 9] = [
        0.999_999_999_999_809_9,
        676.520_368_121_885_1,
        -1_259.139_216_722_402_8,
        771.323_428_777_653_1,
        -176.615_029_162_140_6,
        12.507_343_278_686_905,
        -0.138_571_095_265_720_12,
        9.984_369_578_019_572e-6,
        1.505_632_735_149_311_6e-7,
    ];
    let x = x - 1.0;
    let mut sum = COEFFICIENTS[0];
    for (index, coefficient) in COEFFICIENTS.iter().enumerate().skip(1) {
        sum += coefficient / (x + index as f64);
    }
    let t = x + 7.5;
    0.5 * (2.0 * std::f64::consts::PI).ln() + (x + 0.5) * t.ln() - t + sum.ln()
}

/// The probability that Student's t with `v` degrees of freedom lies between 0 and `t`:
/// the density `Gamma((v+1)/2) / (sqrt(v pi) Gamma(v/2)) (1 + x^2/v)^(-(v+1)/2)`
/// integrated by Simpson's rule over 20 000 strips.
fn t_central_mass(t: f64, v: f64) -> f64 {
    let scale =
        (ln_gamma((v + 1.0) / 2.0) - ln_gamma(v / 2.0)).exp() / (v * std::f64::consts::PI).sqrt();
    let density = |x: f64| scale * (1.0 + x * x / v).powf(-(v + 1.0) / 2.0);
    let strips = 20_000;
    let width = t / strips as f64;
    let mut sum = density(0.0) + density(t);
    for index in 1..strips {
        let weight = if index % 2 == 1 { 4.0 } else { 2.0 };
        sum += weight * density(index as f64 * width);
    }
    sum * width / 3.0
}

/// The two-sided critical value of Student's t: the `t` with `confidence / 2` of the mass
/// between 0 and `t`, found by halving an interval.
fn t_quantile_by_integration(confidence: f64, v: f64) -> f64 {
    let (mut low, mut high) = (0.0_f64, 100.0_f64);
    for _ in 0..60 {
        let middle = 0.5 * (low + high);
        if t_central_mass(middle, v) < confidence / 2.0 {
            low = middle;
        } else {
            high = middle;
        }
    }
    0.5 * (low + high)
}

#[test]
fn the_reference_quantile_matches_the_exact_values() {
    // Gamma(1/2) = sqrt(pi), Gamma(5) = 24.
    assert!((ln_gamma(0.5) - std::f64::consts::PI.sqrt().ln()).abs() < 1e-13);
    assert!((ln_gamma(5.0) - 24.0_f64.ln()).abs() < 1e-13);
    // For 1, 2 and 4 degrees of freedom the quantile has a closed form (W. T. Shaw,
    // "Sampling Student's T distribution - use of the inverse cumulative distribution
    // function", Journal of Computational Finance 9(4), 2006). With p = 0.975:
    //   v = 1: tan(pi (p - 1/2));  v = 2: (2p - 1) / sqrt(2p (1 - p));
    //   v = 4: 2 sqrt(q - 1) with q = cos(acos(sqrt(a)) / 3) / sqrt(a), a = 4p (1 - p).
    let p = 0.975_f64;
    let one = (std::f64::consts::PI * (p - 0.5)).tan();
    let two = (2.0 * p - 1.0) / (2.0 * p * (1.0 - p)).sqrt();
    let a = 4.0 * p * (1.0 - p);
    let four = 2.0 * ((a.sqrt().acos() / 3.0).cos() / a.sqrt() - 1.0).sqrt();
    for (v, exact) in [(1.0, one), (2.0, two), (4.0, four)] {
        let found = t_quantile_by_integration(0.95, v);
        assert!((found - exact).abs() < 1e-9, "{v}: {found} against {exact}");
    }
    // The seven-digit values the tests of this crate quote, in tests/stats.rs,
    // tests/exactness.rs, tests/design.rs and here.
    let quoted = [
        (0.95, 1.0, 12.7062047),
        (0.95, 2.0, 4.3026527),
        (0.95, 3.0, 3.1824463),
        (0.95, 4.0, 2.7764451),
        (0.95, 5.0, 2.5705818),
        (0.95, 9.0, 2.2621572),
        (0.95, 10.0, 2.2281389),
        (0.95, 30.0, 2.0422725),
        (0.95, 120.0, 1.9799304),
        (0.95, 1000.0, 1.9623391),
        (0.95, 1e4, 1.9602012),
        (0.99, 5.0, 4.0321430),
        (0.99, 10.0, 3.1692727),
        (0.90, 10.0, 1.8124611),
    ];
    for (confidence, v, value) in quoted {
        let found = t_quantile_by_integration(confidence, v);
        assert!((found - value).abs() < 1e-7, "{confidence} {v}: {found}");
    }
    // The normal quantiles quoted in tests/exactness.rs: the standard normal density
    // integrated from 0 to z holds half the confidence.
    let normal = [
        (0.95, 1.959_963_984_540_054),
        (0.99, 2.575_829_303_548_901),
        (0.90, 1.644_853_626_951_472_2),
    ];
    for (confidence, z) in normal {
        let density = |x: f64| (-x * x / 2.0).exp() / (2.0 * std::f64::consts::PI).sqrt();
        let strips = 20_000;
        let width = z / strips as f64;
        let mut sum = density(0.0) + density(z);
        for index in 1..strips {
            let weight = if index % 2 == 1 { 4.0 } else { 2.0 };
            sum += weight * density(index as f64 * width);
        }
        let mass = sum * width / 3.0;
        assert!((mass - confidence / 2.0).abs() < 1e-13, "{z}: {mass}");
    }
}
