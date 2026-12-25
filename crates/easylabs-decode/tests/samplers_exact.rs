//! The filters at their borders, worked out by hand: a common shift of all logits changes
//! nothing, the borders of top-p and min-p hold on both sides, and a vocabulary of one token
//! or a token ruled out never breaks a choice.
//!
//! Definitions used: the repetition penalty of this crate divides the chance of every token
//! seen before by the penalty, which lowers its logit by `ln(penalty)` (see
//! `SamplerSettings`); top-p keeps the smallest set of most likely tokens whose shares reach
//! `p` (Holtzman et al., "The Curious Case of Neural Text Degeneration", ICLR 2020); min-p
//! keeps the tokens whose share is at least `min_p` times the share of the most likely one
//! (Nguyen et al., "Turning Up the Heat: Min-p Sampling for Creative and Coherent LLM
//! Outputs", 2024). Equal logits give exactly equal weights, so the borders below are exact.

mod common;

use common::{close, sample_rows};
use easylabs_api::{Ops, RefOps, Sampler};
use easylabs_decode::{ChainSampler, HISTORY_KEY, ParamRange, SamplerSettings, TokenDistribution};

fn off() -> SamplerSettings {
    SamplerSettings::default()
}

fn probabilities(distribution: &TokenDistribution, vocab: u32) -> Vec<f64> {
    (0..vocab).map(|id| distribution.probability(id)).collect()
}

fn assert_shares(settings: &SamplerSettings, logits: &[f32], history: &[u32], expected: &[f64]) {
    let distribution = settings.distribution(logits, history).unwrap();
    let found = probabilities(&distribution, logits.len() as u32);
    for (id, (found, wanted)) in found.iter().zip(expected).enumerate() {
        assert!(
            (found - wanted).abs() <= 1e-12,
            "{settings:?} on {logits:?}: id {id} has {found}, expected {wanted} (all {found:?})"
        );
    }
}

#[test]
fn the_penalty_survives_any_common_shift_of_the_logits() {
    // Three equal logits, token 0 seen, penalty 2: weights 1/2, 1, 1, so (1/5, 2/5, 2/5).
    // Top-k 2, top-p 1/2 (1 + 1 of 2.5 reaches 1.25) and min-p 0.6 (1/2 < 0.6) keep tokens 1
    // and 2 at 1/2 each; min-p 0.4 keeps all three. Greedy takes token 1, the first of the
    // best. A penalty of 1/2 favours token 0: weights 2, 1, 1, so (1/2, 1/4, 1/4). The same
    // must hold whatever the common value of the logits is.
    let penalty = SamplerSettings {
        repetition_penalty: 2.0,
        ..off()
    };
    for shift in [0.0, 1.0, -1.0, 1e-30, 1e20, -1e20, f32::MAX, f32::MIN] {
        let logits = [shift; 3];
        assert_shares(&penalty, &logits, &[0], &[0.2, 0.4, 0.4]);
        let greedy = SamplerSettings {
            temperature: 0.0,
            ..penalty
        };
        assert_shares(&greedy, &logits, &[0], &[0.0, 1.0, 0.0]);
        for filtered in [
            SamplerSettings {
                top_k: 2,
                ..penalty
            },
            SamplerSettings {
                top_p: 0.5,
                ..penalty
            },
            SamplerSettings {
                min_p: 0.6,
                ..penalty
            },
        ] {
            assert_shares(&filtered, &logits, &[0], &[0.0, 0.5, 0.5]);
        }
        let loose = SamplerSettings {
            min_p: 0.4,
            ..penalty
        };
        assert_shares(&loose, &logits, &[0], &[0.2, 0.4, 0.4]);
        let favour = SamplerSettings {
            repetition_penalty: 0.5,
            ..off()
        };
        assert_shares(&favour, &logits, &[0], &[0.5, 0.25, 0.25]);
        let favour_greedy = SamplerSettings {
            temperature: 0.0,
            ..favour
        };
        assert_shares(&favour_greedy, &logits, &[0], &[1.0, 0.0, 0.0]);
    }
}

#[test]
fn a_shift_of_different_logits_changes_nothing_either() {
    // Logits s and s + 1 at shifts s where f32 holds both exactly (whole numbers up to 2^24);
    // token 1 seen, penalty e: the weights e^s and e^(s + 1) / e are equal, so (1/2, 1/2).
    let settings = SamplerSettings {
        repetition_penalty: std::f64::consts::E,
        ..off()
    };
    for shift in [0.0_f32, 1000.0, -1000.0, 1_048_576.0] {
        let logits = [shift, shift + 1.0];
        assert_eq!(logits[1] - logits[0], 1.0, "{shift}");
        assert_shares(&settings, &logits, &[1], &[0.5, 0.5]);
    }
}

#[test]
fn top_p_keeps_the_token_that_reaches_the_border_and_no_more() {
    // Two equal logits: each has the share 1/2. A p of exactly 1/2 is reached by the first
    // token alone; any p above it, however little, needs the second.
    let at = |top_p: f64| SamplerSettings { top_p, ..off() };
    assert_shares(&at(0.5), &[0.0, 0.0], &[], &[1.0, 0.0]);
    assert_shares(&at(0.5_f64.next_up()), &[0.0, 0.0], &[], &[0.5, 0.5]);
    assert_shares(&at(0.500_000_000_000_25), &[0.0, 0.0], &[], &[0.5, 0.5]);
    assert_shares(&at(0.5_f64.next_down()), &[0.0, 0.0], &[], &[1.0, 0.0]);
    // Four equal logits: 3/4 is reached by three tokens exactly; just above it by four.
    let third = 1.0 / 3.0;
    let four = [7.0_f32; 4];
    assert_shares(&at(0.75), &four, &[], &[third, third, third, 0.0]);
    assert_shares(&at(0.75_f64.next_up()), &four, &[], &[0.25; 4]);
    assert_shares(
        &at(0.75_f64.next_down()),
        &four,
        &[],
        &[third, third, third, 0.0],
    );
    // The same at any common value of the logits.
    for shift in [1e20_f32, -1e20, f32::MAX] {
        assert_shares(&at(0.75), &[shift; 4], &[], &[third, third, third, 0.0]);
        assert_shares(&at(0.75_f64.next_up()), &[shift; 4], &[], &[0.25; 4]);
    }
}

#[test]
fn min_p_one_keeps_exactly_the_best_tokens() {
    // A share 5e-13 below the best one is below it: min-p 1 keeps the best token alone.
    let all_of_the_best = SamplerSettings {
        min_p: 1.0,
        ..off()
    };
    assert_shares(&all_of_the_best, &[0.0, -5e-13], &[], &[1.0, 0.0]);
    assert_shares(&all_of_the_best, &[-5e-13, 0.0], &[], &[0.0, 1.0]);
    // Equal best tokens all reach the share of the best.
    assert_shares(&all_of_the_best, &[3.0, 3.0, 1.0], &[], &[0.5, 0.5, 0.0]);
}

#[test]
fn min_p_holds_its_border_from_both_sides() {
    // The logits 0 and -ln 2 as f32 (-0.693147182464599609375): the second share is
    // exp(-0.693147182464599609375) = 0.499999999047672851... times the first. A min-p of
    // 0.4999999990476 keeps it, one of 0.4999999990477 does not.
    let second = -(2.0_f64.ln() as f32);
    assert_eq!(f64::from(second), -0.693_147_182_464_599_6);
    let keep = SamplerSettings {
        min_p: 0.499_999_999_047_6,
        ..off()
    };
    let share = 1.0 / (1.0 + f64::from(second).exp());
    assert_shares(&keep, &[0.0, second], &[], &[share, 1.0 - share]);
    let drop = SamplerSettings {
        min_p: 0.499_999_999_047_7,
        ..off()
    };
    assert_shares(&drop, &[0.0, second], &[], &[1.0, 0.0]);
}

#[test]
fn a_vocabulary_of_one_token_always_gives_that_token() {
    let all = [
        off(),
        SamplerSettings::greedy(),
        SamplerSettings {
            repetition_penalty: 3.0,
            temperature: 1e-300,
            top_k: 1,
            top_p: 1e-300,
            min_p: 1.0,
        },
        SamplerSettings {
            repetition_penalty: 1e-300,
            temperature: 1e300,
            top_k: 0,
            top_p: 1.0,
            min_p: 0.0,
        },
    ];
    for settings in all {
        for logit in [0.0, -1e30, 1e30, f32::MAX, f32::MIN] {
            for history in [&[][..], &[0]] {
                let distribution = settings.distribution(&[logit], history).unwrap();
                assert_eq!(distribution.candidates().len(), 1);
                assert_eq!(distribution.candidates()[0].id, 0);
                close(distribution.candidates()[0].probability, 1.0, 0.0);
                assert_eq!(distribution.choose(0.0).unwrap(), 0);
                assert_eq!(distribution.choose(0.999_999_94).unwrap(), 0);
            }
        }
        // A token ruled out is never chosen, and nothing is left to choose from.
        let error = settings
            .distribution(&[f32::NEG_INFINITY], &[])
            .unwrap_err();
        assert_eq!(error.code(), "EL-DECODE-003");
    }
}

#[test]
fn top_k_is_a_whole_number_that_an_integer_parameter_can_hold() {
    assert!(ParamRange::TOP_K.contains(0.0));
    assert!(ParamRange::TOP_K.contains(40.0));
    assert!(!ParamRange::TOP_K.contains(1.5));
    assert!(!ParamRange::TOP_K.contains(0.1));
    assert!(!ParamRange::TOP_K.contains(-1.0));
    // The block reads top-k as a signed 64-bit integer: 2^63 does not fit, the float
    // below it does.
    assert!(!ParamRange::TOP_K.contains(9_223_372_036_854_775_808.0));
    assert!(ParamRange::TOP_K.contains(9_223_372_036_854_774_784.0));
    assert!(ParamRange::TOP_K.describe().contains("whole"));
    // A whole number is asked of no other setting.
    assert!(ParamRange::TEMPERATURE.contains(0.5));
    assert!(ParamRange::TOP_P.contains(0.5));
}

#[test]
fn one_history_serves_one_sequence() {
    // The history of the penalty belongs to one sequence. Two rows of logits would need two
    // histories; with one shared list the penalty would hit tokens the other row has seen.
    let mut sampler = ChainSampler::new(SamplerSettings {
        repetition_penalty: 2.0,
        ..off()
    })
    .unwrap();
    let mut ops = RefOps::new(1);
    let history = ops.tensor_i64(&[2], &[0, 1]).unwrap();
    ops.set_state(HISTORY_KEY, history).unwrap();
    let logits = ops.tensor_f32(&[2, 2], &[0.0, 0.0, 0.0, 0.0]).unwrap();
    let error = sampler.sample(&mut ops, logits).unwrap_err();
    assert!(error.to_string().contains("EL-DECODE-006"), "{error}");
    // One row with the history is fine, and so are several rows without one, or with the
    // penalty off.
    let one = ops.tensor_f32(&[1, 2], &[0.0, 0.0]).unwrap();
    assert!(sampler.sample(&mut ops, one).is_ok());
    let mut plain = ChainSampler::new(off()).unwrap();
    assert!(plain.sample(&mut ops, logits).is_ok());
    let mut fresh = ChainSampler::new(SamplerSettings {
        repetition_penalty: 2.0,
        ..off()
    })
    .unwrap();
    let rows = vec![vec![0.0, 1.0], vec![1.0, 0.0]];
    assert_eq!(sample_rows(&mut fresh, &rows, 3).len(), 2);
}
