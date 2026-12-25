//! Every filter against a distribution worked out by hand on a small vocabulary.
//!
//! The logits are `f32`, so probabilities that come from logarithms of decimal fractions
//! carry the rounding of `f32` (a relative error of about 6e-8); the tolerance of those
//! comparisons is 1e-6. Logits that are whole numbers are exact, and their expectations
//! are computed here in `f64` from the formula, not taken from the code under test.

mod common;

use common::{close, ln};
use easylabs_decode::{SamplerSettings, TokenDistribution};

fn off() -> SamplerSettings {
    SamplerSettings::default()
}

/// The probabilities of the distribution, by id, with 0 for ids that are not candidates.
fn probabilities(distribution: &TokenDistribution, vocab: u32) -> Vec<f64> {
    (0..vocab).map(|id| distribution.probability(id)).collect()
}

fn assert_probabilities(found: &[f64], expected: &[f64], tolerance: f64) {
    assert_eq!(found.len(), expected.len());
    for (id, (found, expected)) in found.iter().zip(expected).enumerate() {
        assert!(
            (found - expected).abs() <= tolerance,
            "id {id}: found {found}, expected {expected} (all: {found:?})"
        );
    }
}

#[test]
fn the_settings_that_switch_everything_off_keep_the_softmax() {
    // softmax(ln 0.5, ln 0.3, ln 0.2) is (0.5, 0.3, 0.2).
    let logits = [ln(0.5), ln(0.3), ln(0.2)];
    let distribution = off().distribution(&logits, &[]).unwrap();
    assert_probabilities(&probabilities(&distribution, 3), &[0.5, 0.3, 0.2], 1e-6);
    let total: f64 = distribution
        .candidates()
        .iter()
        .map(|c| c.probability)
        .sum();
    close(total, 1.0, 1e-12);
    for candidate in distribution.candidates() {
        close(candidate.log_probability, candidate.probability.ln(), 1e-12);
    }
}

#[test]
fn temperature_divides_the_logits() {
    // Temperature 2 on (0, 2 ln 2): exp(0/2) = 1 and exp(ln 2) = 2, so (1/3, 2/3).
    let warm = SamplerSettings {
        temperature: 2.0,
        ..off()
    };
    let distribution = warm.distribution(&[0.0, ln(4.0)], &[]).unwrap();
    assert_probabilities(
        &probabilities(&distribution, 2),
        &[1.0 / 3.0, 2.0 / 3.0],
        1e-6,
    );

    // Temperature 0.5 on (0, ln 2): exp(0) = 1 and exp(2 ln 2) = 4, so (0.2, 0.8).
    let cold = SamplerSettings {
        temperature: 0.5,
        ..off()
    };
    let distribution = cold.distribution(&[0.0, ln(2.0)], &[]).unwrap();
    assert_probabilities(&probabilities(&distribution, 2), &[0.2, 0.8], 1e-6);
}

#[test]
fn temperature_zero_is_greedy_and_breaks_ties_towards_the_lower_id() {
    let greedy = SamplerSettings::greedy();
    assert!(!greedy.needs_random());
    let distribution = greedy.distribution(&[1.0, 3.0, 3.0, 2.0], &[]).unwrap();
    assert_eq!(probabilities(&distribution, 4), [0.0, 1.0, 0.0, 0.0]);
    assert_eq!(distribution.choose(0.999).unwrap(), 1);
    assert!(off().needs_random());
}

#[test]
fn top_k_keeps_the_k_highest_logits() {
    // Logits (3, 1, 2, 0), k = 2: ids 0 and 2 stay, in the ratio e^3 : e^2 = e : 1.
    let settings = SamplerSettings { top_k: 2, ..off() };
    let distribution = settings.distribution(&[3.0, 1.0, 2.0, 0.0], &[]).unwrap();
    let e = std::f64::consts::E;
    assert_probabilities(
        &probabilities(&distribution, 4),
        &[e / (e + 1.0), 0.0, 1.0 / (e + 1.0), 0.0],
        1e-12,
    );
}

#[test]
fn top_k_breaks_ties_at_its_border_towards_the_lower_id() {
    // Three equal logits, k = 2: ids 0 and 1 stay, each with 1/2.
    let settings = SamplerSettings { top_k: 2, ..off() };
    let distribution = settings.distribution(&[5.0, 5.0, 5.0], &[]).unwrap();
    assert_probabilities(&probabilities(&distribution, 3), &[0.5, 0.5, 0.0], 1e-12);
}

#[test]
fn top_p_keeps_the_smallest_set_that_reaches_the_share() {
    // (0.5, 0.3, 0.2) and p = 0.75: 0.5 is short of it, 0.5 + 0.3 reaches it. The two stay
    // and are scaled to 0.5/0.8 = 0.625 and 0.3/0.8 = 0.375.
    let settings = SamplerSettings {
        top_p: 0.75,
        ..off()
    };
    let distribution = settings
        .distribution(&[ln(0.5), ln(0.3), ln(0.2)], &[])
        .unwrap();
    assert_probabilities(&probabilities(&distribution, 3), &[0.625, 0.375, 0.0], 1e-6);
}

#[test]
fn top_p_includes_the_candidate_that_reaches_the_share_exactly_and_breaks_ties_by_id() {
    // Four equal logits, p = 0.5: ids 0 and 1 reach exactly one half; they stay with 1/2
    // each, ids 2 and 3 with the same logit do not.
    let settings = SamplerSettings {
        top_p: 0.5,
        ..off()
    };
    let distribution = settings.distribution(&[0.0; 4], &[]).unwrap();
    assert_probabilities(
        &probabilities(&distribution, 4),
        &[0.5, 0.5, 0.0, 0.0],
        1e-12,
    );
}

#[test]
fn min_p_keeps_what_reaches_a_share_of_the_best_candidate() {
    // Logits (0, -1, -2, -3), min_p = e^-1.5: a candidate stays if its logit is at least
    // -1.5 below the best one. Ids 0 and 1 stay, in the ratio 1 : e^-1.
    let settings = SamplerSettings {
        min_p: (-1.5f64).exp(),
        ..off()
    };
    let distribution = settings
        .distribution(&[0.0, -1.0, -2.0, -3.0], &[])
        .unwrap();
    let rest = (-1.0f64).exp();
    assert_probabilities(
        &probabilities(&distribution, 4),
        &[1.0 / (1.0 + rest), rest / (1.0 + rest), 0.0, 0.0],
        1e-12,
    );
}

#[test]
fn min_p_one_keeps_only_the_candidates_tied_with_the_best() {
    let settings = SamplerSettings {
        min_p: 1.0,
        ..off()
    };
    let distribution = settings.distribution(&[2.0, 2.0, 1.0], &[]).unwrap();
    assert_probabilities(&probabilities(&distribution, 3), &[0.5, 0.5, 0.0], 1e-12);
}

#[test]
fn the_repetition_penalty_divides_the_chance_of_every_token_seen_before() {
    // Two equal logits, token 0 was seen, penalty 2: weights 1/2 and 1, so (1/3, 2/3). A
    // token seen three times is penalised once.
    let settings = SamplerSettings {
        repetition_penalty: 2.0,
        ..off()
    };
    for history in [&[0u32][..], &[0, 0, 0]] {
        let distribution = settings.distribution(&[0.0, 0.0], history).unwrap();
        assert_probabilities(
            &probabilities(&distribution, 2),
            &[1.0 / 3.0, 2.0 / 3.0],
            1e-12,
        );
    }
    // The penalty depends on the chance, not on the sign of the logit: adding 100 to every
    // logit changes nothing.
    let shifted = settings.distribution(&[100.0, 100.0], &[0]).unwrap();
    assert_probabilities(&probabilities(&shifted, 2), &[1.0 / 3.0, 2.0 / 3.0], 1e-12);
}

#[test]
fn the_repetition_penalty_applies_before_a_greedy_choice() {
    // ln 2 = 0.693: logit 1 of the seen token 0 falls to 0.307, below 0.9.
    let settings = SamplerSettings {
        repetition_penalty: 2.0,
        ..SamplerSettings::greedy()
    };
    let distribution = settings.distribution(&[1.0, 0.9], &[0]).unwrap();
    assert_eq!(probabilities(&distribution, 2), [0.0, 1.0]);
}

#[test]
fn the_filters_run_in_their_documented_order() {
    // Logits (2, 1, 0, -1), token 0 seen. Worked out step by step:
    // 1. penalty 4:      (2 - ln 4, 1, 0, -1)
    // 2. temperature 0.5, measured from the best logit 1:
    //                    w = ((1 - ln 4)/0.5, 0, -2, -4)  [w0 = -0.7726]
    // 3. top-k 3:        ids 1, 0, 2 stay (ranked by w)
    // 4. top-p 0.9:      shares 1 : e^w0 : e^-2 = 0.626, 0.289, 0.085; 0.626 + 0.289 >= 0.9,
    //                    so ids 1 and 0 stay
    // 5. min-p 0.4:      e^w0 = 0.462 >= 0.4, both stay
    // Result: id 1 with 1/(1 + e^w0), id 0 with e^w0/(1 + e^w0).
    let settings = SamplerSettings {
        repetition_penalty: 4.0,
        temperature: 0.5,
        top_k: 3,
        top_p: 0.9,
        min_p: 0.4,
    };
    let distribution = settings.distribution(&[2.0, 1.0, 0.0, -1.0], &[0]).unwrap();
    let w0 = ((2.0 - 4f64.ln()) - 1.0) / 0.5;
    let rest = w0.exp();
    assert_probabilities(
        &probabilities(&distribution, 4),
        &[rest / (1.0 + rest), 1.0 / (1.0 + rest), 0.0, 0.0],
        1e-12,
    );

    // With min-p 0.5 the same chain keeps id 1 alone: 0.462 < 0.5.
    let stricter = SamplerSettings {
        min_p: 0.5,
        ..settings
    };
    let distribution = stricter.distribution(&[2.0, 1.0, 0.0, -1.0], &[0]).unwrap();
    assert_eq!(probabilities(&distribution, 4), [0.0, 1.0, 0.0, 0.0]);
}

#[test]
fn neighbouring_filters_give_another_result_in_the_other_order() {
    // Temperature before top-p. Temperature 0.5 squares (0.5, 0.3, 0.2) to 0.25, 0.09, 0.04,
    // that is 0.658, 0.237, 0.105; top-p 0.6 then keeps id 0 alone. The other way round,
    // top-p 0.6 would keep 0.5 + 0.3 and two tokens would stay.
    let settings = SamplerSettings {
        temperature: 0.5,
        top_p: 0.6,
        ..off()
    };
    let distribution = settings
        .distribution(&[ln(0.5), ln(0.3), ln(0.2)], &[])
        .unwrap();
    assert_eq!(probabilities(&distribution, 3), [1.0, 0.0, 0.0]);

    // Top-k before top-p. Four equal logits, top-k 2 leaves ids 0 and 1 with 1/2 each;
    // top-p 0.5 then keeps id 0 alone. The other way round, top-p 0.5 would keep ids 0 and
    // 1 (1/4 each) and top-k 2 both of them.
    let settings = SamplerSettings {
        top_k: 2,
        top_p: 0.5,
        ..off()
    };
    let distribution = settings.distribution(&[0.0; 4], &[]).unwrap();
    assert_eq!(probabilities(&distribution, 4), [1.0, 0.0, 0.0, 0.0]);

    // Top-p before min-p. (0.4, 0.35, 0.25): top-p 0.5 keeps 0.4 + 0.35; min-p 0.7 asks for
    // 0.28 and keeps both, scaled by 1/0.75. The other way round, min-p 0.7 would leave
    // 0.4 and 0.35 (0.533, 0.467), and top-p 0.5 then id 0 alone.
    let settings = SamplerSettings {
        top_p: 0.5,
        min_p: 0.7,
        ..off()
    };
    let distribution = settings
        .distribution(&[ln(0.4), ln(0.35), ln(0.25)], &[])
        .unwrap();
    assert_probabilities(
        &probabilities(&distribution, 3),
        &[0.4 / 0.75, 0.35 / 0.75, 0.0],
        1e-6,
    );
}

#[test]
fn choosing_walks_the_cumulative_shares_in_id_order() {
    // (0.5, 0.3, 0.2): [0, 0.5) gives 0, [0.5, 0.8) gives 1, [0.8, 1) gives 2.
    let distribution = off()
        .distribution(&[ln(0.5), ln(0.3), ln(0.2)], &[])
        .unwrap();
    for (uniform, expected) in [
        (0.0, 0),
        (0.49, 0),
        (0.51, 1),
        (0.79, 1),
        (0.81, 2),
        (0.999_999_9, 2),
    ] {
        assert_eq!(distribution.choose(uniform).unwrap(), expected, "{uniform}");
    }
}
