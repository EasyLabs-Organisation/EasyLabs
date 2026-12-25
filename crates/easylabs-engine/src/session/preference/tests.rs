//! The pairs as a batch, the masks, and the loss of preference pairs on given scores:
//! against a second computation in `f64`, at the start, and at extreme values.

use super::*;
use crate::{ops::BurnOps, tensor::Budget};
use burn::tensor::Device;
use easylabs_api::Generator;
use std::f32::consts::LN_2;

fn ops() -> BurnOps {
    BurnOps::new(Device::flex(), 0, Budget::unbounded())
}

fn pair(prompt: &[i64], chosen: &[i64], rejected: &[i64]) -> PreferencePair {
    PreferencePair {
        prompt: prompt.to_vec(),
        chosen: chosen.to_vec(),
        rejected: rejected.to_vec(),
    }
}

fn model(vocabulary: usize, context: Option<usize>) -> LanguageModel {
    LanguageModel {
        field: "ids".to_owned(),
        vocabulary,
        context,
        rows: None,
        length: None,
    }
}

fn ids(prepared: &Prepared) -> Vec<i64> {
    match prepared.batch["ids"].values() {
        easylabs_api::HostValues::I64(values) => values.clone(),
        easylabs_api::HostValues::F32(_) => panic!("token ids are whole numbers"),
    }
}

#[test]
fn pairs_become_rows_whose_answer_positions_alone_count() {
    let pairs = [pair(&[5, 6], &[7], &[8, 9, 1]), pair(&[2], &[3, 4], &[0])];
    let prepared = prepare(&model(10, Some(8)), 0.5, &pairs).unwrap();
    assert_eq!(prepared.pairs, 2);
    // The longest row, prompt [5, 6] and rejected [8, 9, 1], is read without its last token.
    assert_eq!(prepared.length, 4);
    assert_eq!(prepared.batch["ids"].shape(), [4, 4]);
    #[rustfmt::skip]
    assert_eq!(ids(&prepared), [
        5, 6, 0, 0, // prompt and chosen answer of pair 0
        2, 3, 0, 0, // prompt and chosen answer of pair 1
        5, 6, 8, 9, // prompt and rejected answer of pair 0
        2, 0, 0, 0, // prompt and rejected answer of pair 1
    ]);
    #[rustfmt::skip]
    assert_eq!(prepared.targets, [
        6, 7, 0, 0,
        3, 4, 0, 0,
        6, 8, 9, 1,
        0, 0, 0, 0,
    ]);
    #[rustfmt::skip]
    assert_eq!(prepared.mask, [
        0.0, 1.0, 0.0, 0.0,
        1.0, 1.0, 0.0, 0.0,
        0.0, 1.0, 1.0, 1.0,
        1.0, 0.0, 0.0, 0.0,
    ]);
    assert_eq!(prepared.beta, 0.5);
    assert_eq!(prepared.reference, None);

    // A graph that reads sequences of a fixed length gets rows of that length.
    let fixed = LanguageModel {
        length: Some(6),
        ..model(10, Some(6))
    };
    let prepared = prepare(&fixed, 0.5, &pairs).unwrap();
    assert_eq!(prepared.batch["ids"].shape(), [4, 6]);
    assert_eq!(&ids(&prepared)[12..18], [5, 6, 8, 9, 0, 0]);
}

#[test]
fn pairs_that_do_not_fit_are_refused_with_the_pair_and_the_reason() {
    let language = model(10, Some(4));
    let good = || pair(&[1], &[2], &[3]);
    let cases: Vec<(Vec<PreferencePair>, PreferenceError)> = vec![
        (Vec::new(), PreferenceError::NoPairs),
        (
            vec![good(), pair(&[], &[2], &[3])],
            PreferenceError::EmptyPart {
                pair: 1,
                part: PROMPT,
            },
        ),
        (
            vec![pair(&[1], &[], &[3])],
            PreferenceError::EmptyPart {
                pair: 0,
                part: CHOSEN,
            },
        ),
        (
            vec![pair(&[1], &[2], &[])],
            PreferenceError::EmptyPart {
                pair: 0,
                part: REJECTED,
            },
        ),
        (
            vec![good(), good(), pair(&[1], &[2, 3], &[2, 3])],
            PreferenceError::SameAnswers { pair: 2 },
        ),
        (
            vec![pair(&[10], &[2], &[3])],
            PreferenceError::TokenOutside {
                pair: 0,
                part: PROMPT,
                token: 10,
                vocabulary: 10,
            },
        ),
        (
            vec![pair(&[1], &[2, -1], &[3])],
            PreferenceError::TokenOutside {
                pair: 0,
                part: CHOSEN,
                token: -1,
                vocabulary: 10,
            },
        ),
        (
            vec![pair(&[1], &[2], &[3, i64::MAX])],
            PreferenceError::TokenOutside {
                pair: 0,
                part: REJECTED,
                token: i64::MAX,
                vocabulary: 10,
            },
        ),
        (
            vec![pair(&[1, 2], &[3, 4, 5, 6], &[3])],
            PreferenceError::TooLong {
                pair: 0,
                answer: CHOSEN,
                tokens: 6,
                context: 4,
            },
        ),
        (
            vec![good(), pair(&[1, 2, 3], &[4], &[5, 6, 7])],
            PreferenceError::TooLong {
                pair: 1,
                answer: REJECTED,
                tokens: 6,
                context: 4,
            },
        ),
    ];
    for (pairs, expected) in cases {
        let error = prepare(&language, 1.0, &pairs).err();
        assert_eq!(error, Some(expected.clone()), "{expected}");
    }
    // Exactly as long as the context allows, one token more than it reads, is taken.
    prepare(&language, 1.0, &[pair(&[1, 2], &[3, 4, 5], &[3])]).unwrap();
    // A graph that reads a fixed number of sequences takes exactly half as many pairs.
    let fixed = LanguageModel {
        rows: Some(4),
        ..model(10, None)
    };
    assert_eq!(
        prepare(&fixed, 1.0, &[good()]).err(),
        Some(PreferenceError::PairCount { pairs: 1, rows: 4 })
    );
    prepare(&fixed, 1.0, &[good(), good()]).unwrap();
    // Without a known context, any length is taken here; the model itself decides.
    prepare(&model(10, None), 1.0, &[pair(&[1; 40], &[2; 40], &[3])]).unwrap();
}

#[test]
fn beta_is_a_finite_number_above_zero_that_f32_holds() {
    for refused in [
        0.0,
        -0.0,
        -1.0,
        f64::NAN,
        f64::INFINITY,
        f64::NEG_INFINITY,
        1e39,
        f64::MAX,
        1e-46,
        f64::MIN_POSITIVE,
    ] {
        match beta(&PreferenceSpec { beta: refused }) {
            Err(PreferenceError::Beta { beta }) => {
                assert_eq!(beta.to_bits(), refused.to_bits());
            }
            other => panic!("{refused}: {other:?}"),
        }
    }
    for taken in [1e-45, 1e-30, 0.1, 1.0, 1e30, 3.4e38] {
        let value = beta(&PreferenceSpec { beta: taken }).unwrap();
        assert!(value.is_finite() && value > 0.0, "{taken}");
    }
}

/// Scores, token ids and reference of a random case: `pairs` pairs of random lengths over
/// a vocabulary of `vocabulary` tokens.
struct Case {
    prepared: Prepared,
    vocabulary: usize,
    logits: Vec<f32>,
}

fn case(seed: u64, pairs: usize, vocabulary: usize, beta: f32) -> Case {
    let mut generator = Generator::for_name(seed, "preference case");
    let mut tokens = |count: usize| -> Vec<i64> {
        (0..count)
            .map(|_| (generator.next_u64() % vocabulary as u64) as i64)
            .collect()
    };
    let mut lengths = Generator::for_name(seed, "lengths");
    let mut length = |most: u64| 1 + (lengths.next_u64() % most) as usize;
    let list: Vec<PreferencePair> = (0..pairs)
        .map(|_| {
            let (p, c, r) = (length(4), length(5), length(5));
            let prompt = tokens(p);
            let chosen = tokens(c);
            let mut rejected = tokens(r);
            if rejected == chosen {
                rejected.push(0);
            }
            PreferencePair {
                prompt,
                chosen,
                rejected,
            }
        })
        .collect();
    let mut values = Generator::for_name(seed, "values");
    let reference_chosen = (0..pairs).map(|_| values.uniform(-12.0, -1.0)).collect();
    let reference_rejected = (0..pairs).map(|_| values.uniform(-12.0, -1.0)).collect();
    let prepared = prepare(&model(vocabulary, None), beta, &list)
        .unwrap()
        .with_reference(reference_chosen, reference_rejected);
    let cells = pairs * 2 * prepared.length * vocabulary;
    let logits = (0..cells).map(|_| values.uniform(-3.0, 3.0)).collect();
    Case {
        prepared,
        vocabulary,
        logits,
    }
}

impl Case {
    fn shape(&self) -> [usize; 3] {
        [
            self.prepared.pairs * 2,
            self.prepared.length,
            self.vocabulary,
        ]
    }
}

/// What the engine gives a case: the log-probability of every row, the loss and its
/// gradient with respect to the scores.
fn engine(case: &Case) -> (Vec<f32>, f32, Vec<f32>) {
    let mut ops = ops();
    let logits = ops.tensor_f32(&case.shape(), &case.logits).unwrap();
    let logits = ops.watch(logits).unwrap();
    let inputs = case.prepared.inputs(&mut ops).unwrap();
    let scored = score(&mut ops, logits, &inputs).unwrap();
    let loss = scored.loss.unwrap();
    let log_probs = ops.read(scored.log_probs).unwrap();
    let value = ops.item(loss).unwrap();
    let gradient = ops.gradients(loss, &[logits]).unwrap()[0];
    (log_probs, value, ops.read(gradient).unwrap())
}

/// `ln(1 + e^x)` in `f64`, without overflow.
fn softplus(x: f64) -> f64 {
    if x > 0.0 {
        x + (-x).exp().ln_1p()
    } else {
        x.exp().ln_1p()
    }
}

/// `1 / (1 + e^-x)` in `f64`.
fn sigmoid(x: f64) -> f64 {
    if x >= 0.0 {
        1.0 / (1.0 + (-x).exp())
    } else {
        let e = x.exp();
        e / (1.0 + e)
    }
}

/// The second computation of a case in `f64`, at the scores `logits`: the log-probability
/// of every row, the loss and its gradient with respect to the scores, from the formula.
fn second(case: &Case, logits: &[f64]) -> (Vec<f64>, f64, Vec<f64>) {
    second_at(case, logits, None)
}

/// The same with every `z` set to `at`, if given: for the start, where the model is its own
/// reference and `z` is 0 exactly, which a second computation in another precision does not
/// reproduce.
fn second_at(case: &Case, logits: &[f64], at: Option<f64>) -> (Vec<f64>, f64, Vec<f64>) {
    let [rows, length, vocabulary] = case.shape();
    let pairs = case.prepared.pairs;
    let beta = f64::from(case.prepared.beta);
    let (reference_chosen, reference_rejected) = case.prepared.reference.as_ref().unwrap();
    let mut shares = vec![0.0; logits.len()];
    let mut log_probs = vec![0.0; rows];
    for (row, log_prob) in log_probs.iter_mut().enumerate() {
        for position in 0..length {
            let cell = row * length + position;
            let line = &logits[cell * vocabulary..(cell + 1) * vocabulary];
            let largest = line.iter().copied().fold(f64::NEG_INFINITY, f64::max);
            let total: f64 = line.iter().map(|value| (value - largest).exp()).sum();
            let log_total = largest + total.ln();
            for (token, value) in line.iter().enumerate() {
                shares[cell * vocabulary + token] = (value - log_total).exp();
            }
            if case.prepared.mask[cell] == 1.0 {
                let target = case.prepared.targets[cell] as usize;
                *log_prob += line[target] - log_total;
            }
        }
    }
    let mut loss = 0.0;
    let mut gradient = vec![0.0; logits.len()];
    let references = reference_chosen.iter().zip(reference_rejected);
    for (pair, (chosen_reference, rejected_reference)) in references.enumerate() {
        let z = at.unwrap_or(
            beta * ((log_probs[pair] - f64::from(*chosen_reference))
                - (log_probs[pair + pairs] - f64::from(*rejected_reference))),
        );
        loss += softplus(-z) / pairs as f64;
        // d loss / d z = -sigmoid(-z) / pairs; d z / d log p = +beta (chosen), -beta.
        let slope = -sigmoid(-z) / pairs as f64 * beta;
        for (row, sign) in [(pair, 1.0), (pair + pairs, -1.0)] {
            for position in 0..length {
                let cell = row * length + position;
                if case.prepared.mask[cell] != 1.0 {
                    continue;
                }
                let target = case.prepared.targets[cell] as usize;
                for token in 0..vocabulary {
                    let at = cell * vocabulary + token;
                    let picked = if token == target { 1.0 } else { 0.0 };
                    gradient[at] += sign * slope * (picked - shares[at]);
                }
            }
        }
    }
    (log_probs, loss, gradient)
}

#[test]
fn the_second_computation_agrees_with_central_differences() {
    for (seed, pairs, vocabulary, beta) in [(1, 2, 5, 0.5), (2, 3, 4, 2.0), (3, 1, 7, 0.1)] {
        let case = case(seed, pairs, vocabulary, beta);
        let logits: Vec<f64> = case.logits.iter().copied().map(f64::from).collect();
        let (_, _, gradient) = second(&case, &logits);
        let step = 1e-6;
        let mut worst: f64 = 0.0;
        for at in 0..logits.len() {
            let mut moved = logits.clone();
            moved[at] += step;
            let up = second(&case, &moved).1;
            moved[at] -= 2.0 * step;
            let down = second(&case, &moved).1;
            worst = worst.max(((up - down) / (2.0 * step) - gradient[at]).abs());
        }
        assert!(worst < 1e-8, "seed {seed}: {worst}");
    }
}

#[test]
fn loss_and_gradient_agree_with_the_second_computation_in_f64() {
    let mut worst = (0.0_f64, 0.0_f64, 0.0_f64);
    for (seed, pairs, vocabulary, beta) in [
        (1, 1, 3, 0.1),
        (2, 2, 5, 0.5),
        (3, 4, 8, 1.0),
        (4, 3, 16, 4.0),
        (5, 7, 6, 0.05),
        (6, 5, 11, 2.5),
    ] {
        let case = case(seed, pairs, vocabulary, beta);
        let (log_probs, loss, gradient) = engine(&case);
        let logits: Vec<f64> = case.logits.iter().copied().map(f64::from).collect();
        let (expected_log_probs, expected_loss, expected_gradient) = second(&case, &logits);
        for (found, expected) in log_probs.iter().zip(&expected_log_probs) {
            worst.0 = worst
                .0
                .max((f64::from(*found) - expected).abs() / expected.abs().max(1.0));
        }
        worst.1 = worst.1.max((f64::from(loss) - expected_loss).abs());
        for (found, expected) in gradient.iter().zip(&expected_gradient) {
            worst.2 = worst.2.max((f64::from(*found) - expected).abs());
        }
    }
    // Sums of at most a few dozen terms of size up to 10 in f32: a few units of 1e-7
    // relative; the loss and its gradient inherit that, scaled by beta (at most 4).
    assert!(worst.0 < 2e-6, "log-probabilities: {}", worst.0);
    assert!(worst.1 < 1e-5, "loss: {}", worst.1);
    assert!(worst.2 < 1e-6, "gradient: {}", worst.2);
}

#[test]
fn the_loss_is_exactly_ln_2_when_the_model_is_its_reference() {
    for (seed, pairs, beta) in [
        (1, 1, 0.1),
        (2, 3, 1.0),
        (3, 5, 1e-30),
        (4, 7, 3.4e38),
        (5, 6, 0.5),
        (6, 11, 1e-45),
    ] {
        let mut case = case(seed, pairs, 6, beta);
        let (log_probs, _, _) = engine(&case);
        let (chosen, rejected) = log_probs.split_at(pairs);
        case.prepared.reference = Some((chosen.to_vec(), rejected.to_vec()));
        let (again, loss, gradient) = engine(&case);
        assert_eq!(again, log_probs);
        assert_eq!(loss.to_bits(), LN_2.to_bits(), "seed {seed}: {loss}");
        // The gradient is that of -log sigmoid at 0, -beta / 2 per pair and answer.
        let logits: Vec<f64> = case.logits.iter().copied().map(f64::from).collect();
        let (_, expected_loss, expected) = second_at(&case, &logits, Some(0.0));
        assert!((expected_loss - std::f64::consts::LN_2).abs() < 1e-12);
        let scale = f64::from(beta).max(1.0);
        for (found, expected) in gradient.iter().zip(&expected) {
            assert!(
                (f64::from(*found) - expected).abs() <= 1e-6 * scale,
                "seed {seed}: {found} instead of {expected}"
            );
        }
    }
}

#[test]
fn the_loss_is_exactly_ln_2_at_the_start_for_any_number_of_pairs() {
    // A mean of equal numbers taken as a sum divided by the count is not always that
    // number in f32; the loss has to be ln 2 for every count.
    for pairs in 1..=48 {
        let mut case = case(100 + pairs as u64, pairs, 4, 0.3);
        let (log_probs, _, _) = engine(&case);
        let (chosen, rejected) = log_probs.split_at(pairs);
        case.prepared.reference = Some((chosen.to_vec(), rejected.to_vec()));
        let (_, loss, _) = engine(&case);
        assert_eq!(loss.to_bits(), LN_2.to_bits(), "{pairs} pairs: {loss}");
    }
}

#[test]
fn prompt_and_filling_do_not_change_the_loss_whatever_their_scores() {
    let mut case = case(7, 4, 6, 0.7);
    // A reference near the model, so that every pair has a loss of moderate size and every
    // position that counts shows in it.
    let (start, _, _) = engine(&case);
    let (chosen, rejected) = start.split_at(4);
    let near = |values: &[f32], by: f32| values.iter().map(|value| value + by).collect();
    case.prepared.reference = Some((near(chosen, 0.3), near(rejected, -0.2)));
    let (log_probs, loss, gradient) = engine(&case);
    let vocabulary = case.vocabulary;
    for disturbance in [
        1e30,
        -1e30,
        f32::MAX,
        f32::INFINITY,
        f32::NEG_INFINITY,
        f32::NAN,
        0.0,
    ] {
        let mut disturbed = Case {
            prepared: Prepared {
                batch: case.prepared.batch.clone(),
                targets: case.prepared.targets.clone(),
                mask: case.prepared.mask.clone(),
                reference: case.prepared.reference.clone(),
                ..case.prepared
            },
            vocabulary,
            logits: case.logits.clone(),
        };
        for (cell, counts) in case.prepared.mask.iter().enumerate() {
            if *counts == 0.0 {
                for token in 0..vocabulary {
                    disturbed.logits[cell * vocabulary + token] = disturbance;
                }
            }
        }
        let (found_log_probs, found_loss, found_gradient) = engine(&disturbed);
        assert_eq!(found_log_probs, log_probs, "{disturbance}");
        assert_eq!(found_loss.to_bits(), loss.to_bits(), "{disturbance}");
        // The gradient of a position that does not count is 0, and every other is the same.
        // Scores that are not finite give no gradient back through a softmax, so the
        // gradient is compared for finite disturbances only.
        if disturbance.is_finite() {
            for (cell, counts) in case.prepared.mask.iter().enumerate() {
                for token in 0..vocabulary {
                    let at = cell * vocabulary + token;
                    match *counts == 0.0 {
                        true => assert_eq!(found_gradient[at], 0.0, "{disturbance}"),
                        false => assert_eq!(found_gradient[at], gradient[at], "{disturbance}"),
                    }
                }
            }
        }
    }
    // A position that counts does change it.
    let mut changed = Case {
        prepared: Prepared {
            batch: case.prepared.batch.clone(),
            targets: case.prepared.targets.clone(),
            mask: case.prepared.mask.clone(),
            reference: case.prepared.reference.clone(),
            ..case.prepared
        },
        vocabulary,
        logits: case.logits.clone(),
    };
    let counted = case.prepared.mask.iter().position(|m| *m == 1.0).unwrap();
    changed.logits[counted * vocabulary] += 1.0;
    assert_ne!(engine(&changed).1.to_bits(), loss.to_bits());
}

#[test]
fn a_very_large_margin_gives_a_finite_loss_and_gradient() {
    let base = case(8, 3, 5, 1.0);
    let (log_probs, _, _) = engine(&base);
    for beta in [1e10, 1e30, 3.4e38] {
        for shift in [-50.0_f32, 50.0] {
            let mut case = case(8, 3, 5, beta);
            let (chosen, rejected) = log_probs.split_at(3);
            // The reference of the chosen answers lies `shift` away: margin = -shift.
            let chosen = chosen.iter().map(|value| value + shift).collect();
            case.prepared.reference = Some((chosen, rejected.to_vec()));
            let (_, loss, gradient) = engine(&case);
            assert!(loss.is_finite(), "beta {beta}, shift {shift}: {loss}");
            assert!(
                gradient.iter().all(|value| value.is_finite()),
                "beta {beta}, shift {shift}"
            );
            match shift > 0.0 {
                // The model is far below its reference on the chosen answers: the loss is
                // -z = 50 * beta, at most the limit.
                true => {
                    let expected = (50.0 * f64::from(beta)).min(f64::from(LIMIT));
                    let found = f64::from(loss);
                    assert!(
                        (found - expected).abs() <= 1e-5 * expected,
                        "beta {beta}: {loss} instead of {expected}"
                    );
                }
                // Far above: the loss vanishes.
                false => assert_eq!(loss, 0.0, "beta {beta}: {loss}"),
            }
        }
    }
}

#[test]
fn a_margin_that_is_not_a_number_stays_one() {
    let mut ops = ops();
    for (value, expected) in [
        (f32::NAN, None),
        (f32::INFINITY, Some(LIMIT)),
        (f32::NEG_INFINITY, Some(-LIMIT)),
        (2e30, Some(LIMIT)),
        (-2e30, Some(-LIMIT)),
        (5.0, Some(5.0)),
        (-0.0, Some(-0.0)),
    ] {
        let z = ops.tensor_f32(&[1], &[value]).unwrap();
        let held = within_limit(&mut ops, z).unwrap();
        let found = ops.read(held).unwrap()[0];
        match expected {
            None => assert!(found.is_nan(), "{value}: {found}"),
            Some(expected) => assert_eq!(found.to_bits(), expected.to_bits(), "{value}"),
        }
    }
}

#[test]
fn the_measures_count_pairs_and_margins() {
    let chosen = [-1.0, -5.0, -2.0, -3.0];
    let rejected = [-2.0, -1.0, -2.0, -4.0];
    let judged = measures(&chosen, &rejected);
    assert_eq!(judged.pairs, 4);
    // Pairs 0 and 3 are preferred; pair 2 is a tie and does not count.
    assert_eq!(judged.preferred, 0.5);
    assert_eq!(judged.mean_margin, (1.0 - 4.0 + 0.0 + 1.0) / 4.0);
    let reference = (vec![-1.0, -4.0, -2.0, -3.0], vec![-1.0, -1.0, -3.0, -4.0]);
    let moved = rewards(&chosen, &rejected, &reference, 0.5, 0.25);
    assert_eq!(moved.loss, 0.25);
    // Margins: 0.5 * ((0) - (-1)) = 0.5; 0.5 * ((-1) - 0) = -0.5; 0.5 * (0 - 1) = -0.5; 0.
    assert_eq!(moved.accuracy, 0.25);
    assert_eq!(moved.mean_margin, (0.5 - 0.5 - 0.5 + 0.0) / 4.0);
    let start = rewards(
        &chosen,
        &rejected,
        &(chosen.to_vec(), rejected.to_vec()),
        0.5,
        0.0,
    );
    assert_eq!(start.accuracy, 0.0);
    assert_eq!(start.mean_margin, 0.0);
}

#[test]
fn split_refuses_a_log_probability_that_is_not_finite() {
    assert_eq!(
        split(&[-1.0, -2.0, -3.0, -4.0], 2),
        Ok((vec![-1.0, -2.0], vec![-3.0, -4.0]))
    );
    assert_eq!(
        split(&[-1.0, -2.0, f32::NEG_INFINITY, -4.0], 2),
        Err(PreferenceError::NotFinite {
            pair: 0,
            answer: REJECTED,
            value: f32::NEG_INFINITY
        })
    );
    assert!(matches!(
        split(&[-1.0, f32::NAN], 1),
        Err(PreferenceError::NotFinite {
            pair: 0,
            answer: REJECTED,
            ..
        })
    ));
}
