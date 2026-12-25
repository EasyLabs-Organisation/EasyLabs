//! What the copied report states: it says how its numbers came about, and the numbers are
//! right when worked out in another way.

mod common;

use common::*;
use easylabs_compare::{
    CompareOptions, Comparison, Design, Judgement, ReportOptions, Smoothing, Variant, compare,
    paired, student_t_critical, welch,
};

/// Runs of one variant with the given seeds, each ending at the given final loss.
fn variant(label: &str, lr: f64, runs: &[(u64, f64)]) -> Variant {
    Variant {
        label: label.into(),
        runs: runs
            .iter()
            .map(|(seed, last)| {
                let mut recipe = with_lr(lr);
                recipe.seed = *seed;
                record(
                    &format!("{label}-{seed}"),
                    &recipe,
                    &graph(),
                    &[4.0, 3.0, 2.0, *last],
                )
            })
            .collect(),
    }
}

fn with_options(variants: &[Variant], edit: impl FnOnce(&mut CompareOptions)) -> Comparison {
    let mut options = CompareOptions::standard();
    edit(&mut options);
    compare(variants, &options, &compare_limits()).unwrap()
}

fn report(comparison: &Comparison) -> String {
    comparison.to_markdown(&ReportOptions::standard())
}

/// The part of the report under the heading `### Variants`, up to the next heading.
fn variants_section(report: &str) -> &str {
    let start = report.find("### Variants").expect("the table of variants");
    let rest = &report[start + 4..];
    &rest[..rest.find("\n#").unwrap_or(rest.len())]
}

/// The table gives an interval of the mean of each variant: without its confidence a reader
/// could not tell a 90 % interval from a 99 % one.
#[test]
fn the_interval_of_a_variant_comes_with_its_confidence() {
    let variants = [
        variant("A", 0.001, &[(1, 1.0), (2, 1.1), (3, 0.9)]),
        variant("B", 0.003, &[(4, 2.0), (5, 2.2), (6, 2.1)]),
    ];
    let text = report(&with_options(&variants, |options| options.confidence = 0.9));
    let section = variants_section(&text);
    assert!(section.contains("90"), "{section}");
}

/// With smoothing every score of the report is a smoothed one: "Final loss 1.5" stands next
/// to "Last loss 1" of the same run, so the report has to say why.
#[test]
fn a_report_on_smoothed_losses_says_that_they_are_smoothed() {
    let variants = [
        variant("A", 0.001, &[(1, 1.0)]),
        variant("B", 0.003, &[(1, 0.5)]),
    ];
    let comparison = with_options(&variants, |options| {
        options.smoothing = Smoothing::MovingAverage { window: 2 };
    });
    let score = &comparison.results.as_ref().unwrap().run_scores[0];
    assert_eq!(score.final_loss, 1.5);
    let text = report(&comparison);
    assert!(
        text.contains("smoothed") || text.contains("moving average"),
        "{text}"
    );
}

/// The seeds of the two variants differ, so they do not differ only in the learning rate.
#[test]
fn the_report_does_not_hide_that_the_seeds_differ() {
    let variants = [
        variant("A", 0.001, &[(1, 1.0), (2, 1.1), (3, 0.9)]),
        variant("B", 0.003, &[(4, 2.0), (5, 2.2), (6, 2.1)]),
    ];
    let text = report(&with_options(&variants, |_| {}));
    let start = text.find("## What differs").unwrap();
    let end = text.find("## Numbers").unwrap();
    let section = &text[start..end];
    assert!(
        !section.contains("differ only in") || section.contains("seed"),
        "{section}"
    );
}

/// The scores are losses on training batches, which say nothing sure about new data.
#[test]
fn the_report_says_that_its_losses_are_training_losses() {
    let variants = [
        variant("A", 0.001, &[(1, 1.0), (2, 1.1), (3, 0.9)]),
        variant("B", 0.003, &[(4, 2.0), (5, 2.2), (6, 2.1)]),
    ];
    let text = report(&with_options(&variants, |_| {})).to_lowercase();
    assert!(
        text.contains("training loss") || text.contains("training batch"),
        "{text}"
    );
}

/// The probability that |T| stays below `t`, worked out without gamma or beta functions:
/// with x = sqrt(v) tan(a) the density of t becomes cos(a)^(v - 1), so the probability is a
/// ratio of two plain integrals, taken here with Simpson's rule after a second substitution
/// that keeps the integrand smooth at the right end.
fn inside(t: f64, v: f64) -> f64 {
    let integral = |end: f64| {
        // a = pi/2 - u^2 turns cos(a)^(v-1) da into 2 u sin(u^2)^(v-1) du.
        let (low, high) = (
            (std::f64::consts::FRAC_PI_2 - end).max(0.0).sqrt(),
            std::f64::consts::FRAC_PI_2.sqrt(),
        );
        let n = 200_000;
        let h = (high - low) / f64::from(n);
        let f = |u: f64| 2.0 * u * (u * u).sin().powf(v - 1.0);
        let mut sum = f(low) + f(high);
        for i in 1..n {
            sum += f(low + h * f64::from(i)) * if i % 2 == 1 { 4.0 } else { 2.0 };
        }
        sum * h / 3.0
    };
    integral((t / v.sqrt()).atan()) / integral(std::f64::consts::FRAC_PI_2)
}

#[test]
fn the_t_quantile_holds_the_probability_it_claims() {
    for confidence in [0.5, 0.9, 0.95, 0.99, 1.0 - 0.05 / 3.0] {
        for v in [1.0, 2.0, 2.5, 3.295_143_212, 4.0, 9.0, 27.3] {
            let t = student_t_critical(confidence, v).unwrap();
            let found = inside(t, v);
            assert!(
                (found - confidence).abs() < 1e-8,
                "{confidence} at {v}: t = {t} holds {found}"
            );
        }
    }
}

fn near(found: f64, expected: f64) {
    assert!(
        (found - expected).abs() < 2e-4 * expected.abs().max(1.0),
        "found {found}, expected {expected}"
    );
}

/// Worked out by hand with printed quantiles: t(0.975; 4) = 2.7764, t(0.975; 2) = 4.3027.
#[test]
fn the_intervals_match_a_calculation_by_hand() {
    let (a, b) = ([1.0, 1.1, 0.9], [2.0, 2.2, 2.1]);
    // Both spreads are 0.1: error 0.1 sqrt(2/3) = 0.081650, 4 degrees of freedom.
    let found = welch(&a, &b, 0.95).unwrap();
    near(found.difference, 1.1);
    near(found.degrees_of_freedom, 4.0);
    near(found.interval.low, 1.1 - 0.226_70);
    near(found.interval.high, 1.1 + 0.226_70);
    // The differences are 1.0, 1.1, 1.2: spread 0.1, error 0.057735, 2 degrees of freedom.
    let found = paired(&a, &b, 0.95).unwrap();
    near(found.interval.low, 1.1 - 0.248_41);
    near(found.interval.high, 1.1 + 0.248_41);
    // Unequal spreads and sizes: 1/3 and 26.667/4 give error sqrt(7) and 49 / (1/18 +
    // 400/27) = 3.2951 degrees of freedom.
    let found = welch(&[1.0, 2.0, 3.0], &[10.0, 14.0, 18.0, 22.0], 0.95).unwrap();
    near(found.standard_error, 7f64.sqrt());
    near(found.degrees_of_freedom, 3.295_14);
}

/// Three variants give three pairs; each is judged at 1 - 0.05 / 3. The printed Bonferroni
/// quantile for three comparisons and 4 degrees of freedom is 3.9608.
#[test]
fn three_pairs_share_the_risk() {
    let variants = [
        variant("A", 0.001, &[(1, 1.0), (2, 1.1), (3, 0.9)]),
        variant("B", 0.003, &[(4, 2.0), (5, 2.2), (6, 2.1)]),
        variant("C", 0.01, &[(7, 3.0), (8, 3.1), (9, 3.2)]),
    ];
    let comparison = with_options(&variants, |_| {});
    let Judgement::Different { interval, .. } = verdict_of(&comparison, 0) else {
        panic!("{:?}", verdict_of(&comparison, 0));
    };
    near(
        (interval.high - interval.low) / 2.0,
        3.9608 * 0.1 * (2f64 / 3.0).sqrt(),
    );
}

/// Two variants that do not differ at all, three runs each, normal scores: how often the
/// verdict is "different". At 95 % it may be about one in twenty, not more.
#[test]
fn equal_variants_are_called_different_no_more_often_than_promised() {
    let mut rng = Rng::new(20_261_221);
    let mut normal = || {
        let (u, v) = (1.0 - rng.unit(), rng.unit());
        (-2.0 * u.ln()).sqrt() * (std::f64::consts::TAU * v).cos()
    };
    for spread in [1.0, 5.0] {
        let trials = 40_000;
        let (mut by_welch, mut by_pairs) = (0, 0);
        for _ in 0..trials {
            let a = [normal(), normal(), normal()];
            let b = [normal() * spread, normal() * spread, normal() * spread];
            let outside = |low: f64, high: f64| i32::from(low > 0.0 || high < 0.0);
            let found = welch(&a, &b, 0.95).unwrap().interval;
            by_welch += outside(found.low, found.high);
            let found = paired(&a, &b, 0.95).unwrap().interval;
            by_pairs += outside(found.low, found.high);
        }
        let (welch, pairs) = (
            f64::from(by_welch) / f64::from(trials),
            f64::from(by_pairs) / f64::from(trials),
        );
        println!("spread {spread}: Welch {welch}, pairs {pairs}");
        assert!(welch < 0.065, "Welch {welch} at spread {spread}");
        assert!((pairs - 0.05).abs() < 0.006, "pairs {pairs}");
    }
}

/// One and two runs per variant are never judged with the standard options, whatever the
/// numbers look like.
#[test]
fn one_and_two_runs_get_no_verdict() {
    for n in [1_usize, 2] {
        for design in [Design::Independent, Design::PairedBySeed] {
            let runs = |base: f64| -> Vec<(u64, f64)> {
                (0..n)
                    .map(|i| (i as u64, base + 0.001 * i as f64))
                    .collect()
            };
            let variants = [
                variant("A", 0.001, &runs(0.1)),
                variant("B", 0.003, &runs(9.0)),
            ];
            let comparison = with_options(&variants, |options| options.design = design);
            assert!(matches!(
                verdict_of(&comparison, 0),
                Judgement::NotEstablished { .. }
            ));
        }
    }
}
