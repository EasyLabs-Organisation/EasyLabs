//! The t quantile against the closed forms of Student's t distribution for whole degrees
//! of freedom ([`common::student`]), for every confidence a float can state, between whole
//! degrees of freedom, below the normal floats, and in a verdict.

mod common;

use common::{student::quantile, *};
use easylabs_compare::{
    CompareOptions, Design, Judgement, ScoreKind, Variant, compare, student_t_critical,
};

/// The quantile from the closed forms, started near what the crate found.
fn reference(confidence: f64, v: u32) -> f64 {
    quantile(
        confidence,
        v,
        student_t_critical(confidence, f64::from(v)).unwrap(),
    )
}
fn confidences(rng: &mut Rng) -> Vec<f64> {
    let mut all = vec![
        f64::MIN_POSITIVE,
        1e-300,
        1e-200,
        1e-100,
        1e-50,
        1e-20,
        1e-12,
        1e-8,
        1e-4,
        0.01,
        0.1,
        0.3,
        0.4999,
        0.5,
        0.8,
        0.9,
        0.95,
        0.99,
        0.999,
        0.9999,
        1.0 - 1e-6,
        1.0 - 1e-9,
        1.0 - 1e-12,
        1.0 - 2f64.powi(-52),
        1.0 - 2f64.powi(-53),
    ];
    for _ in 0..12 {
        all.push(rng.unit().max(1e-3));
        all.push(10f64.powf(-rng.between(0.0, 300.0)));
        all.push(1.0 - 10f64.powf(-rng.between(3.0, 15.0)));
    }
    all
}

#[test]
fn the_t_quantile_matches_the_closed_forms_for_every_confidence() {
    let mut rng = Rng::new(41);
    let mut checked = 0;
    for v in [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 15, 30, 31, 100, 1000] {
        for confidence in confidences(&mut rng) {
            let found = student_t_critical(confidence, f64::from(v)).unwrap();
            let expected = reference(confidence, v);
            assert!(
                (found - expected).abs() <= 1e-10 * expected,
                "{confidence:e} at {v}: {found:e} against {expected:e}"
            );
            checked += 1;
        }
    }
    // Around the switch to the expansion in 1 / v, inside only: the series of the outside
    // converges too slowly there for a test.
    for v in [9_999, 10_000, 20_000] {
        for confidence in confidences(&mut rng)
            .into_iter()
            .filter(|confidence| *confidence <= 0.999)
        {
            let found = student_t_critical(confidence, f64::from(v)).unwrap();
            let expected = reference(confidence, v);
            assert!(
                (found - expected).abs() <= 1e-10 * expected,
                "{confidence:e} at {v}: {found:e} against {expected:e}"
            );
            checked += 1;
        }
    }
    assert!(checked > 1000, "{checked}");
}

#[test]
fn between_whole_degrees_of_freedom_the_quantile_lies_between_theirs() {
    let mut rng = Rng::new(42);
    for whole in [1u32, 2, 3, 5, 8, 13, 40, 9_999] {
        for confidence in confidences(&mut rng)
            .into_iter()
            .filter(|confidence| whole < 9_999 || *confidence <= 0.999)
        {
            let (upper, lower) = (
                reference(confidence, whole),
                reference(confidence, whole + 1),
            );
            for fraction in [0.125, 0.25, 0.5, 0.75, 0.999] {
                let found = student_t_critical(confidence, f64::from(whole) + fraction).unwrap();
                assert!(
                    found <= upper * (1.0 + 1e-10) && found >= lower * (1.0 - 1e-10),
                    "{confidence:e} at {whole} + {fraction}: {found:e} not in [{lower:e}, \
                     {upper:e}]"
                );
            }
        }
    }
}

#[test]
fn below_the_normal_floats_the_quantile_stays_in_its_bounds() {
    // The density of |T| at 0 lies between 2 / pi (one degree of freedom) and sqrt(2 /
    // pi) (infinitely many), so the quantile lies between c * sqrt(pi / 2) and c * pi / 2.
    // Both factors are rounded outwards in their fifth digit: sqrt(pi / 2) = 1.253 31… down
    // to 1.2533 and pi / 2 = 1.570 79… up to 1.5708, not a constant written out.
    #[allow(clippy::approx_constant)]
    let (low, high) = (1.2533, 1.5708);
    for v in [1.0, 2.5, 30.0, 1e5] {
        let mut previous = 0.0;
        for bits in [1u64, 2, 3, 1000, 1 << 40, (1 << 52) - 1] {
            let confidence = f64::from_bits(bits);
            let found = student_t_critical(confidence, v).unwrap();
            let tiny = f64::from_bits(1);
            assert!(
                found >= confidence * low - 2.0 * tiny && found <= confidence * high + 2.0 * tiny,
                "{confidence:e} at {v}: {found:e}"
            );
            assert!(found >= previous, "{confidence:e} at {v}");
            previous = found;
        }
    }
}

fn final_losses(label: &str, lr: f64, finals: &[f64]) -> Variant {
    let mut recipe = with_lr(lr);
    recipe.steps = 4;
    Variant {
        label: label.into(),
        runs: finals
            .iter()
            .enumerate()
            .map(|(index, last)| {
                let mut recipe = recipe.clone();
                recipe.seed = index as u64 + 1;
                let id = format!("{label}-{}", recipe.seed);
                easylabs_compare::RunRecord::new(
                    pinned_manifest(&id, &recipe, &graph()),
                    recipe,
                    graph(),
                    &raw_log(complete_events(&id, &[1.0, 1.0, 1.0, *last])),
                    &learning_limits(),
                    &compare_limits(),
                )
                .unwrap()
            })
            .collect(),
    }
}

#[test]
fn a_tiny_confidence_puts_the_border_where_the_closed_form_does() {
    // Two pairs, differences -1 and 1 + j u: one degree of freedom, and the interval at
    // confidence c holds 0 exactly while (j u / 2) / (1 + j u / 2) < tan(pi c / 2).
    let u = f64::EPSILON;
    let confidence = 1e-12;
    let border = (std::f64::consts::FRAC_PI_2 * confidence).tan();
    for j in [14_140.0, 14_147.0, 14_148.0, 14_149.0, 14_150.0, 14_160.0] {
        let ratio = (j * u / 2.0) / (1.0 + j * u / 2.0);
        let variants = [
            final_losses("A", 0.001, &[0.0, 0.0]),
            final_losses("B", 0.002, &[-1.0, 1.0 + j * u]),
        ];
        let mut options = CompareOptions::standard();
        options.design = Design::PairedBySeed;
        options.score = ScoreKind::FinalLoss;
        options.min_runs_per_variant = 2;
        options.confidence = confidence;
        let comparison = compare(&variants, &options, &compare_limits()).unwrap();
        let judgement = &comparison.results.as_ref().unwrap().verdicts[0].judgement;
        if ratio < border * (1.0 - 1e-6) {
            assert!(
                matches!(judgement, Judgement::NoDifferenceShown { .. }),
                "{j}: {judgement:?}"
            );
        } else if ratio > border * (1.0 + 1e-6) {
            assert!(
                matches!(judgement, Judgement::Different { better, .. } if better == "A"),
                "{j}: {judgement:?}"
            );
        } else {
            panic!("{j} lies too close to the border for this test");
        }
    }
}
