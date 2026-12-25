//! The edges of the numbers: masked tokens, extreme temperatures and shares, values that
//! are not numbers, and random numbers at the border of their range.

mod common;

use common::close;
use easylabs_api::{Ops, RefOps, Sampler};
use easylabs_decode::{ChainSampler, ParamRange, SamplerSettings, log_softmax};

fn off() -> SamplerSettings {
    SamplerSettings::default()
}

fn code_of(settings: &SamplerSettings, logits: &[f32]) -> &'static str {
    settings.distribution(logits, &[]).unwrap_err().code()
}

#[test]
fn logits_that_are_not_numbers_are_refused() {
    assert_eq!(code_of(&off(), &[0.0, f32::NAN]), "EL-DECODE-002");
    assert_eq!(code_of(&off(), &[0.0, f32::INFINITY]), "EL-DECODE-002");
    assert_eq!(
        code_of(&SamplerSettings::greedy(), &[f32::NAN, 1.0]),
        "EL-DECODE-002"
    );
    assert_eq!(
        log_softmax(&[1.0, f32::NAN]).unwrap_err().code(),
        "EL-DECODE-002"
    );
}

#[test]
fn a_row_without_any_possible_token_is_refused() {
    let masked = [f32::NEG_INFINITY; 3];
    assert_eq!(code_of(&off(), &masked), "EL-DECODE-003");
    assert_eq!(
        code_of(&SamplerSettings::greedy(), &masked),
        "EL-DECODE-003"
    );
    assert_eq!(log_softmax(&masked).unwrap_err().code(), "EL-DECODE-003");
    assert_eq!(code_of(&off(), &[]), "EL-DECODE-004");
}

#[test]
fn masked_tokens_get_no_share_and_cause_no_nan() {
    let logits = [f32::NEG_INFINITY, 0.0, f32::NEG_INFINITY, 0.0];
    for settings in [
        off(),
        SamplerSettings::greedy(),
        SamplerSettings { top_k: 3, ..off() },
        SamplerSettings {
            top_p: 0.4,
            ..off()
        },
        SamplerSettings {
            min_p: 0.5,
            ..off()
        },
        SamplerSettings {
            temperature: 1e-30,
            ..off()
        },
        SamplerSettings {
            repetition_penalty: 3.0,
            ..off()
        },
    ] {
        let distribution = settings.distribution(&logits, &[0, 2]).unwrap();
        assert_eq!(distribution.probability(0), 0.0, "{settings:?}");
        assert_eq!(distribution.probability(2), 0.0, "{settings:?}");
        for candidate in distribution.candidates() {
            assert!(candidate.probability.is_finite() && candidate.probability > 0.0);
            assert!(candidate.log_probability.is_finite());
            assert!(candidate.id == 1 || candidate.id == 3);
        }
    }
    let shares = log_softmax(&logits).unwrap();
    assert_eq!(shares[0], f64::NEG_INFINITY);
    close(shares[1], -(2f64.ln()), 1e-12);
}

#[test]
fn a_tiny_temperature_is_greedy_without_dividing_by_zero() {
    for temperature in [1e-30, f64::from(f32::MIN_POSITIVE), 5e-324] {
        let settings = SamplerSettings {
            temperature,
            ..off()
        };
        let distribution = settings.distribution(&[1.0, 1.0 + 1e-6, 0.5], &[]).unwrap();
        assert_eq!(distribution.candidates().len(), 1, "{temperature}");
        assert_eq!(distribution.probability(1), 1.0, "{temperature}");
    }
}

#[test]
fn a_huge_temperature_spreads_the_shares_evenly_over_possible_tokens() {
    let settings = SamplerSettings {
        temperature: 1e300,
        ..off()
    };
    let logits = [f32::MAX, f32::MIN, 0.0, f32::NEG_INFINITY];
    let distribution = settings.distribution(&logits, &[]).unwrap();
    for id in 0..3 {
        close(distribution.probability(id), 1.0 / 3.0, 1e-12);
    }
    assert_eq!(distribution.probability(3), 0.0);
}

#[test]
fn extreme_finite_logits_do_not_overflow() {
    let distribution = off().distribution(&[f32::MIN, f32::MAX], &[]).unwrap();
    assert_eq!(distribution.probability(1), 1.0);
    assert_eq!(distribution.probability(0), 0.0);
    let shares = log_softmax(&[f32::MAX, f32::MAX]).unwrap();
    close(shares[0], -(2f64.ln()), 1e-12);
}

#[test]
fn top_k_beyond_the_vocabulary_keeps_everything() {
    let logits = [0.5, -1.0, 2.0];
    let all = off().distribution(&logits, &[]).unwrap();
    for top_k in [3, 4, 1_000_000, usize::MAX] {
        let settings = SamplerSettings { top_k, ..off() };
        assert_eq!(settings.distribution(&logits, &[]).unwrap(), all, "{top_k}");
    }
    let one = SamplerSettings { top_k: 1, ..off() };
    assert_eq!(one.distribution(&logits, &[]).unwrap().probability(2), 1.0);
}

#[test]
fn top_p_one_keeps_even_the_smallest_share() {
    // e^-30 is about 9.4e-14; a cumulative sum could round past it, so p = 1 means off.
    let settings = SamplerSettings {
        top_p: 1.0,
        ..off()
    };
    let distribution = settings.distribution(&[0.0, -30.0], &[]).unwrap();
    close(
        distribution.probability(1),
        (-30f64).exp() / (1.0 + (-30f64).exp()),
        1e-25,
    );
}

#[test]
fn a_tiny_top_p_keeps_only_the_best_token() {
    for top_p in [1e-300, f64::MIN_POSITIVE, 1e-9] {
        let settings = SamplerSettings { top_p, ..off() };
        let distribution = settings.distribution(&[0.1, 0.3, 0.2], &[]).unwrap();
        assert_eq!(distribution.candidates().len(), 1);
        assert_eq!(distribution.probability(1), 1.0);
    }
}

#[test]
fn settings_outside_their_range_are_refused() {
    let refused = [
        SamplerSettings {
            temperature: -1.0,
            ..off()
        },
        SamplerSettings {
            temperature: f64::NAN,
            ..off()
        },
        SamplerSettings {
            temperature: f64::INFINITY,
            ..off()
        },
        SamplerSettings {
            top_p: 0.0,
            ..off()
        },
        SamplerSettings {
            top_p: 1.5,
            ..off()
        },
        SamplerSettings {
            top_p: f64::NAN,
            ..off()
        },
        SamplerSettings {
            min_p: -0.1,
            ..off()
        },
        SamplerSettings {
            min_p: 1.1,
            ..off()
        },
        SamplerSettings {
            repetition_penalty: 0.0,
            ..off()
        },
        SamplerSettings {
            repetition_penalty: -2.0,
            ..off()
        },
        SamplerSettings {
            repetition_penalty: f64::INFINITY,
            ..off()
        },
    ];
    for settings in refused {
        let error = settings.check().unwrap_err();
        assert_eq!(error.code(), "EL-DECODE-001", "{settings:?}");
        assert_eq!(code_of(&settings, &[0.0, 1.0]), "EL-DECODE-001");
        assert!(ChainSampler::new(settings).is_err());
    }
    assert!(off().check().is_ok());
}

#[test]
fn the_ranges_say_what_they_accept() {
    assert!(ParamRange::TEMPERATURE.contains(0.0));
    assert!(!ParamRange::TEMPERATURE.contains(-0.1));
    assert!(!ParamRange::TEMPERATURE.contains(f64::INFINITY));
    assert!(!ParamRange::TOP_P.contains(0.0));
    assert!(ParamRange::TOP_P.contains(1.0));
    assert!(ParamRange::MIN_P.contains(0.0) && ParamRange::MIN_P.contains(1.0));
    assert!(!ParamRange::REPETITION_PENALTY.contains(0.0));
    assert!(ParamRange::TOP_K.contains(0.0) && !ParamRange::TOP_K.contains(-1.0));
    for range in ParamRange::ALL {
        assert!(!range.describe().is_empty());
        assert!(!range.contains(f64::NAN), "{}", range.name);
    }
}

#[test]
fn a_random_number_at_the_border_of_its_range_still_chooses_a_candidate() {
    // A generator that rounds up can hand out the excluded bound 1; the choice then falls
    // on the last candidate in id order.
    let distribution = off()
        .distribution(&[0.0, f32::NEG_INFINITY, 0.0, f32::NEG_INFINITY], &[])
        .unwrap();
    assert_eq!(distribution.choose(1.0).unwrap(), 2);
    assert_eq!(distribution.choose(7.5).unwrap(), 2);
    assert_eq!(distribution.choose(-0.5).unwrap(), 0);
    assert_eq!(
        distribution.choose(f32::NAN).unwrap_err().code(),
        "EL-DECODE-005"
    );
    assert_eq!(
        distribution.choose(f32::INFINITY).unwrap_err().code(),
        "EL-DECODE-005"
    );
}

#[test]
fn the_sampler_refuses_tensors_it_cannot_read_as_logits() {
    let mut sampler = ChainSampler::new(off()).unwrap();
    let mut ops = RefOps::new(0);
    let ids = ops.tensor_i64(&[2], &[0, 1]).unwrap();
    assert!(sampler.sample(&mut ops, ids).is_err());
    let scalar = ops.scalar(1.0).unwrap();
    assert!(sampler.sample(&mut ops, scalar).is_err());
    let empty_vocabulary = ops.tensor_f32(&[2, 0], &[]).unwrap();
    assert!(sampler.sample(&mut ops, empty_vocabulary).is_err());
    let not_a_number = ops.tensor_f32(&[2], &[0.0, f32::NAN]).unwrap();
    let error = sampler.sample(&mut ops, not_a_number).unwrap_err();
    assert!(error.to_string().contains("EL-DECODE-002"), "{error}");
}

#[test]
fn no_positions_give_no_tokens() {
    let mut sampler = ChainSampler::new(off()).unwrap();
    let mut ops = RefOps::new(0);
    let logits = ops.tensor_f32(&[0, 4], &[]).unwrap();
    let chosen = sampler.sample(&mut ops, logits).unwrap();
    assert_eq!(ops.shape(chosen).unwrap(), [0]);
}

#[test]
fn a_single_row_without_leading_axes_gives_a_tensor_without_axes() {
    let mut sampler = ChainSampler::new(SamplerSettings::greedy()).unwrap();
    let mut ops = RefOps::new(0);
    let logits = ops.tensor_f32(&[3], &[0.0, 2.0, 1.0]).unwrap();
    let chosen = sampler.sample(&mut ops, logits).unwrap();
    assert_eq!(ops.shape(chosen).unwrap(), Vec::<usize>::new());
    assert_eq!(ops.item(chosen).unwrap(), 1.0);
}
