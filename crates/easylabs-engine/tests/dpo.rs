//! Training on preference pairs with Direct Preference Optimization: loss and gradients
//! against a second computation in `f64`, the start at exactly ln 2, a reference that never
//! changes and needs no copy of the model, masks, refusals, adapters and continuing a run.

mod common;

use common::{
    CONTEXT, Scratch, Setup, VOCAB, bits, checked, features,
    llama_small::{self, small},
    lora::{Tensors, is_adapter, model_part, spec},
    parameters_of,
    preference::{Second, Sizes, gated_model, pair, random_pairs, refused_with, widened},
};
use easylabs_api::{
    Generator, PairReference, PreferenceMeasures, PreferencePair, PreferenceReference,
    PreferenceStepReport, Session,
};
use easylabs_ir::{ParamValue, PreferenceSpec};
use std::f32::consts::LN_2;

/// A session for `setup` on the processor that is a run on preference pairs with `beta`.
fn preferring(setup: &Setup, beta: f64) -> Box<dyn Session> {
    let mut session = setup.cpu();
    session.prefer(&PreferenceSpec { beta }).unwrap();
    session
}

/// The setup of the small gated model, with plain SGD at a learning rate of 0.5.
fn gated(sizes: Sizes, seed: u64) -> Setup {
    let mut setup = Setup::new(gated_model(sizes.vocabulary, sizes.width, sizes.hidden, 12));
    setup.seed = seed;
    setup
}

/// The gradient a step of plain SGD with a learning rate of 0.5 took, from the tensors
/// before and after it.
fn gradient_of_step(before: &Tensors, after: &Tensors) -> Tensors {
    before
        .iter()
        .map(|(name, (shape, values))| {
            let after = &after[name].1;
            let gradient = values
                .iter()
                .zip(after)
                .map(|(old, new)| (old - new) / 0.5)
                .collect();
            (name.clone(), (shape.clone(), gradient))
        })
        .collect()
}

/// The largest difference between a gradient of the engine and one of the second
/// computation.
fn largest_difference(engine: &Tensors, second: &common::preference::Weights) -> f64 {
    let mut worst: f64 = 0.0;
    for (name, (_, values)) in engine {
        for (found, expected) in values.iter().zip(&second[name]) {
            worst = worst.max((f64::from(*found) - expected).abs());
        }
    }
    worst
}

#[test]
fn the_second_computation_agrees_with_central_differences() {
    let sizes = Sizes {
        vocabulary: 5,
        width: 3,
        hidden: 4,
    };
    let session = gated(sizes, 3).cpu();
    let mut weights = widened(&parameters_of(session.as_ref()));
    // The bias starts as zeros; other values test its derivative better.
    let mut generator = Generator::for_name(3, "bias");
    for value in weights.get_mut("out/bias").unwrap() {
        *value = f64::from(generator.uniform(-0.5, 0.5));
    }
    let pairs = random_pairs(5, 4, sizes.vocabulary, 3, 4);
    let reference: Vec<(f64, f64)> = (0..pairs.len())
        .map(|_| {
            (
                f64::from(generator.uniform(-9.0, -1.0)),
                f64::from(generator.uniform(-9.0, -1.0)),
            )
        })
        .collect();
    let beta = 0.7;
    let (_, gradient) = Second {
        sizes,
        weights: &weights,
    }
    .loss(&pairs, &reference, beta);
    let step = 1e-6;
    let mut worst: f64 = 0.0;
    let names: Vec<String> = weights.keys().cloned().collect();
    for name in names {
        for (at, expected) in gradient[&name].iter().enumerate() {
            let mut moved = weights.clone();
            moved.get_mut(&name).unwrap()[at] += step;
            let up = Second {
                sizes,
                weights: &moved,
            }
            .loss(&pairs, &reference, beta)
            .0;
            moved.get_mut(&name).unwrap()[at] -= 2.0 * step;
            let down = Second {
                sizes,
                weights: &moved,
            }
            .loss(&pairs, &reference, beta)
            .0;
            let difference = (up - down) / (2.0 * step);
            worst = worst.max((difference - expected).abs());
        }
    }
    eprintln!("second computation against central differences: {worst:e}");
    assert!(worst < 1e-8, "{worst}");
}

#[test]
fn loss_and_gradients_agree_with_a_second_computation_in_f64() {
    let mut worst = (0.0_f64, 0.0_f64, 0.0_f64);
    for (sizes, seed, count, prompt, answer, beta) in [
        (
            Sizes {
                vocabulary: 7,
                width: 4,
                hidden: 6,
            },
            1,
            3,
            3,
            4,
            0.5,
        ),
        (
            Sizes {
                vocabulary: 11,
                width: 6,
                hidden: 5,
            },
            2,
            5,
            5,
            6,
            1.5,
        ),
        (
            Sizes {
                vocabulary: 5,
                width: 3,
                hidden: 8,
            },
            3,
            2,
            1,
            7,
            0.1,
        ),
        (
            Sizes {
                vocabulary: 9,
                width: 5,
                hidden: 4,
            },
            4,
            4,
            6,
            2,
            4.0,
        ),
    ] {
        let pairs = random_pairs(seed, count, sizes.vocabulary, prompt, answer);
        let mut session = preferring(&gated(sizes, seed), beta);
        let start = parameters_of(session.as_ref());
        let reference = session.preference_reference(&pairs).unwrap();
        let start_weights = widened(&start);
        let second_start = Second {
            sizes,
            weights: &start_weights,
        };
        // The reference against the second computation.
        for (entry, (chosen, rejected)) in
            reference.pairs.iter().zip(second_start.log_probs(&pairs))
        {
            for (found, expected) in [(entry.chosen, chosen), (entry.rejected, rejected)] {
                worst.0 = worst
                    .0
                    .max((f64::from(found) - expected).abs() / expected.abs().max(1.0));
            }
        }
        let reference_f64 = second_start.log_probs(&pairs);

        // Step 1 at the reference, where every margin is 0; step 2 away from it.
        let mut before = start.clone();
        for step in 0..2 {
            let weights = widened(&before);
            let (expected_loss, expected_gradient) = Second {
                sizes,
                weights: &weights,
            }
            .loss(&pairs, &reference_f64, beta);
            let report = session.train_preferences(&pairs, &reference).unwrap();
            assert_eq!(report.step, step);
            let after = parameters_of(session.as_ref());
            worst.1 = worst.1.max((f64::from(report.loss) - expected_loss).abs());
            worst.2 = worst.2.max(largest_difference(
                &gradient_of_step(&before, &after),
                &expected_gradient,
            ));
            if step == 0 {
                assert_eq!(report.loss.to_bits(), LN_2.to_bits());
            }
            before = after;
        }
    }
    eprintln!(
        "against f64: log-probabilities {:e}, loss {:e}, gradient {:e}",
        worst.0, worst.1, worst.2
    );
    // Log-probabilities: sums of up to a dozen logarithms of shares, each correct to a few
    // units of f32 (1.2e-7) relative.
    assert!(worst.0 < 2e-6, "log-probabilities {}", worst.0);
    // The loss: margins of up to 4 * a dozen terms, each a few 1e-7 off.
    assert!(worst.1 < 1e-5, "loss {}", worst.1);
    // The gradient read back from a step of 0.5: the rounding of the new values (about
    // 6e-8 for values below 1) doubled, plus the f32 computation.
    assert!(worst.2 < 2e-6, "gradient {}", worst.2);
}

/// Pairs for the small Llama models of the tests.
fn llama_pairs(seed: u64, count: usize) -> Vec<PreferencePair> {
    random_pairs(seed, count, VOCAB, 5, 6)
}

#[test]
fn the_loss_starts_at_exactly_ln_2_for_every_model_pair_and_beta() {
    let mut setups: Vec<Setup> = llama_small::shapes()
        .iter()
        .map(llama_small::setup)
        .collect();
    setups.push(Setup::new(common::transformer_block()));
    setups.push(Setup::new(common::mlp()));
    for (index, setup) in setups.iter().enumerate() {
        for (beta, count) in [(1e-3, 1), (0.1, 3), (1.0, 5), (10.0, 6), (1e30, 7)] {
            let pairs = llama_pairs(index as u64 * 10 + count as u64, count);
            let mut session = preferring(setup, beta);
            let reference = session.preference_reference(&pairs).unwrap();
            let evaluation = session.eval_preferences(&pairs, Some(&reference)).unwrap();
            let reward = evaluation.reward.unwrap();
            assert_eq!(
                reward.loss.to_bits(),
                LN_2.to_bits(),
                "model {index}, beta {beta}"
            );
            assert_eq!((reward.accuracy, reward.mean_margin), (0.0, 0.0));
            let report = session.train_preferences(&pairs, &reference).unwrap();
            assert_eq!(
                report.loss.to_bits(),
                LN_2.to_bits(),
                "model {index}, beta {beta}"
            );
            assert_eq!(report.reward.loss.to_bits(), LN_2.to_bits());
            assert_eq!(
                (report.reward.accuracy, report.reward.mean_margin),
                (0.0, 0.0)
            );
        }
    }
}

/// The steps of a run on `batches` of `pairs` (positions), each with the reference that
/// `reference` gives it.
fn run(
    session: &mut dyn Session,
    pairs: &[PreferencePair],
    batches: &[Vec<usize>],
    mut reference: impl FnMut(&[PreferencePair], &[usize]) -> PreferenceReference,
) -> Vec<PreferenceStepReport> {
    batches
        .iter()
        .map(|batch| {
            let chosen: Vec<PreferencePair> = batch.iter().map(|at| pairs[*at].clone()).collect();
            let reference = reference(&chosen, batch);
            session.train_preferences(&chosen, &reference).unwrap()
        })
        .collect()
}

fn same_tensors(left: &Tensors, right: &Tensors) {
    assert_eq!(left.len(), right.len());
    for (name, (_, values)) in right {
        assert_eq!(bits(&left[name].1), bits(values), "{name}");
    }
}

fn report_bits(reports: &[PreferenceStepReport]) -> Vec<u32> {
    reports.iter().map(|report| report.loss.to_bits()).collect()
}

#[test]
fn the_reference_is_computed_once_never_changes_and_equals_a_frozen_copy() {
    let shape = small(true, false, 2);
    let setup = llama_small::setup(&shape).with_adamw();
    let pairs = llama_pairs(31, 12);
    let batches: Vec<Vec<usize>> = vec![
        vec![0, 1, 2, 3],
        vec![4, 5, 6, 7],
        vec![8, 9, 10, 11],
        vec![3, 7, 11, 0],
        vec![1, 5, 9, 2],
        vec![10, 6, 4, 8],
    ];

    // Computed once, before the first step, for the batches as they will be taken.
    let mut session = preferring(&setup, 0.2);
    let computed: Vec<PreferenceReference> = batches
        .iter()
        .map(|batch| {
            let chosen: Vec<_> = batch.iter().map(|at| pairs[*at].clone()).collect();
            session.preference_reference(&chosen).unwrap()
        })
        .collect();
    let kept = computed.clone();
    let mut step = 0;
    let once = run(session.as_mut(), &pairs, &batches, |_, _| {
        step += 1;
        computed[step - 1].clone()
    });
    // Once a step is taken, the model is no longer its reference.
    let error = session.preference_reference(&pairs[..2]).unwrap_err();
    refused_with(&error, "EL-API-406", "EL-ENGINE-507");

    // A frozen copy of the model that computes the reference alongside every step.
    let mut copy = preferring(&setup, 0.2);
    let mut alongside = preferring(&setup, 0.2);
    let mut from_copy = Vec::new();
    let with_copy = run(alongside.as_mut(), &pairs, &batches, |chosen, _| {
        let reference = copy.preference_reference(chosen).unwrap();
        from_copy.push(reference.clone());
        reference
    });
    assert_eq!(from_copy, kept);
    assert_eq!(report_bits(&with_copy), report_bits(&once));
    same_tensors(
        &parameters_of(alongside.as_ref()),
        &parameters_of(session.as_ref()),
    );
    // The copy took no step and is still the model the run started with.
    assert_eq!(copy.steps_done(), 0);
    assert!(once.iter().all(|report| report.loss.is_finite()));
    assert_ne!(once[5].loss.to_bits(), LN_2.to_bits());

    // After all the steps, the reference is what a new session at the start computes,
    // bit for bit: nothing the steps did reached it.
    let mut fresh = preferring(&setup, 0.2);
    for (batch, reference) in batches.iter().zip(&kept) {
        let chosen: Vec<_> = batch.iter().map(|at| pairs[*at].clone()).collect();
        assert_eq!(&fresh.preference_reference(&chosen).unwrap(), reference);
    }
}

#[test]
fn a_run_on_pairs_adds_no_number_to_the_model_and_fits_where_the_model_fits() {
    let shape = small(false, true, 1);
    let mut setup = llama_small::setup(&shape);
    let count = setup.cpu().parameter_count().unwrap();
    // The safety profile allows exactly the numbers of the model: there is no room for a
    // second copy, and none is needed.
    setup.limits.training.max_parameters = count.total();
    let mut session = setup.cpu();
    session.prefer(&PreferenceSpec { beta: 0.1 }).unwrap();
    assert_eq!(session.parameter_count().unwrap(), count);
    let pairs = llama_pairs(7, 4);
    let reference = session.preference_reference(&pairs).unwrap();
    session.train_preferences(&pairs, &reference).unwrap();
    assert_eq!(session.parameter_count().unwrap(), count);
    // The reference of a pair is two numbers and the checksum of the pair.
    assert_eq!(reference.pairs.len(), pairs.len());
    assert!(reference.pairs.iter().all(|entry| entry.pair.len() == 64));
}

#[test]
fn pairs_of_different_lengths_in_one_batch_are_scored_apart() {
    for shape in llama_small::shapes() {
        let setup = llama_small::setup(&shape);
        let mut session = preferring(&setup, 0.1);
        let short = pair(&[3], &[4], &[9]);
        let long = pair(
            &[1, 2, 3, 4, 5, 6, 7],
            &[8, 9, 10, 11, 12, 13, 14, 15, 16, 17],
            &[20],
        );
        let middle = pair(&[30, 31], &[0, 1, 2], &[5, 6, 7, 8]);
        let alone = session
            .eval_preferences(std::slice::from_ref(&short), None)
            .unwrap();
        let mut worst: f32 = 0.0;
        let mut exact = true;
        for list in [
            vec![short.clone(), long.clone()],
            vec![long.clone(), middle.clone(), short.clone()],
            vec![middle.clone(), short.clone(), short.clone()],
        ] {
            let evaluation = session.eval_preferences(&list, None).unwrap();
            let at = list.iter().position(|p| *p == short).unwrap();
            for (found, expected) in [
                (evaluation.chosen[at], alone.chosen[0]),
                (evaluation.rejected[at], alone.rejected[0]),
            ] {
                worst = worst.max((found - expected).abs());
                exact &= found.to_bits() == expected.to_bits();
            }
            // Each pair is scored as if alone: every other pair as well.
            for (index, pair) in list.iter().enumerate() {
                let single = session
                    .eval_preferences(std::slice::from_ref(pair), None)
                    .unwrap();
                worst = worst.max((evaluation.chosen[index] - single.chosen[0]).abs());
                worst = worst.max((evaluation.rejected[index] - single.rejected[0]).abs());
                exact &= evaluation.chosen[index].to_bits() == single.chosen[0].to_bits();
            }
        }
        eprintln!(
            "filling and neighbours change a log-probability by at most {worst:e}, exact: {exact}"
        );
        // Rows of different length are summed in a different order inside the matrix
        // products of the attention: a few units of f32 in sums of size up to 30.
        assert!(worst <= 2e-5, "{worst}");
    }
}

#[test]
fn senseless_requests_are_refused_with_a_clear_message_and_change_nothing() {
    let shape = small(true, false, 2);
    let setup = llama_small::setup(&shape);
    let mut session = setup.cpu();
    for beta in [0.0, -0.1, f64::NAN, f64::INFINITY, 1e39, 1e-50] {
        let error = session.prefer(&PreferenceSpec { beta }).unwrap_err();
        refused_with(&error, "EL-API-408", "EL-ENGINE-501");
    }
    // Before the run on pairs started.
    let pairs = llama_pairs(3, 2);
    let error = session.preference_reference(&pairs).unwrap_err();
    refused_with(&error, "EL-API-406", "EL-ENGINE-504");
    let error = session.eval_preferences(&pairs, None).unwrap_err();
    refused_with(&error, "EL-API-406", "EL-ENGINE-504");

    session.prefer(&PreferenceSpec { beta: 0.1 }).unwrap();
    let error = session.prefer(&PreferenceSpec { beta: 0.1 }).unwrap_err();
    refused_with(&error, "EL-API-408", "EL-ENGINE-503");
    let error = session
        .train_step(&common::Task::new(1).next_batch())
        .unwrap_err();
    refused_with(&error, "EL-API-406", "EL-ENGINE-505");
    let error = session
        .adapt(&spec(2, 4.0, &["l*_attn/query"]))
        .unwrap_err();
    refused_with(&error, "EL-API-408", "EL-ENGINE-506");
    let (_, weights) = llama_small::random_weights(&shape, 5);
    let mut source = weights;
    let error = session
        .load_weights(&mut source, &shape.weight_plan())
        .unwrap_err();
    refused_with(&error, "EL-API-408", "EL-ENGINE-506");

    let good = pair(&[1, 2], &[3, 4], &[5]);
    let longest = pair(&[1; 10], &[2; 7], &[3]);
    let cases: Vec<(Vec<PreferencePair>, &str, &str)> = vec![
        (Vec::new(), "EL-ENGINE-508", "no pair"),
        (
            vec![good.clone(), pair(&[1], &[], &[2])],
            "EL-ENGINE-509",
            "chosen answer of pair 1",
        ),
        (
            vec![pair(&[1], &[2], &[])],
            "EL-ENGINE-509",
            "rejected answer of pair 0",
        ),
        (
            vec![pair(&[], &[2], &[3])],
            "EL-ENGINE-509",
            "prompt of pair 0",
        ),
        (
            vec![pair(&[1], &[2, 3], &[2, 3])],
            "EL-ENGINE-510",
            "pair 0",
        ),
        (
            vec![good.clone(), pair(&[1], &[32], &[2])],
            "EL-ENGINE-511",
            "token 32",
        ),
        (vec![pair(&[-1], &[2], &[3])], "EL-ENGINE-511", "token -1"),
        (
            vec![pair(&[1; 10], &[2; 8], &[3])],
            "EL-ENGINE-512",
            "18 tokens",
        ),
        (
            vec![good.clone(), pair(&[1; 17], &[2], &[3])],
            "EL-ENGINE-512",
            "pair 1",
        ),
    ];
    for (pairs, code, words) in &cases {
        for error in [
            session.preference_reference(pairs).unwrap_err(),
            session.eval_preferences(pairs, None).unwrap_err(),
        ] {
            refused_with(&error, "EL-API-402", code);
            assert!(error.to_string().contains(words), "{error}");
        }
    }
    // Exactly as long as the context allows.
    session
        .preference_reference(std::slice::from_ref(&longest))
        .unwrap();
    assert_eq!(CONTEXT, 16);

    // The session took nothing of it: it trains as a new one does.
    let mut new = preferring(&setup, 0.1);
    let reference = session.preference_reference(&pairs).unwrap();
    assert_eq!(new.preference_reference(&pairs).unwrap(), reference);
    for (pairs, _, _) in &cases {
        if !pairs.is_empty() {
            let error = session.train_preferences(pairs, &reference).unwrap_err();
            assert_eq!(error.code(), "EL-API-402", "{error}");
        }
    }
    assert_eq!(session.steps_done(), 0);
    let left = session.train_preferences(&pairs, &reference).unwrap();
    let right = new.train_preferences(&pairs, &reference).unwrap();
    assert_eq!(left, right);

    // A started run on pairs cannot start again, and a session that took a plain step
    // cannot become one.
    let mut plain = setup.cpu();
    plain
        .train_step(&common::Task::new(2).next_batch())
        .unwrap();
    let error = plain.prefer(&PreferenceSpec { beta: 0.1 }).unwrap_err();
    refused_with(&error, "EL-API-408", "EL-ENGINE-301");
}

#[test]
fn a_graph_that_is_no_language_model_is_refused() {
    let graph = features::graph(&[("l1", "std.linear", &[("width", ParamValue::Int(3))])]);
    let setup = features::setup(graph, 4);
    let mut session = setup.cpu();
    let error = session.prefer(&PreferenceSpec { beta: 0.1 }).unwrap_err();
    refused_with(&error, "EL-API-408", "EL-ENGINE-502");
    assert!(error.to_string().contains("token ids"), "{error}");
}

#[test]
fn a_reference_of_another_model_or_other_pairs_is_refused() {
    let shape = small(true, false, 2);
    let setup = llama_small::setup(&shape);
    let pairs = llama_pairs(4, 3);
    let mut session = preferring(&setup, 0.1);
    let reference = session.preference_reference(&pairs).unwrap();

    let mut other_setup = llama_small::setup(&shape);
    other_setup.seed = 99;
    let other = preferring(&other_setup, 0.1)
        .preference_reference(&pairs)
        .unwrap();
    let mut reordered = reference.clone();
    reordered.pairs.swap(0, 1);
    let mut not_finite = reference.clone();
    not_finite.pairs[2].rejected = f32::NEG_INFINITY;
    let mut forged = reference.clone();
    forged.pairs[1] = PairReference {
        pair: pairs[0].identity(),
        ..forged.pairs[1].clone()
    };
    for (bad, words) in [
        (other, "another model"),
        (reordered, "entry 0 belongs to another pair"),
        (reference.select(&[0, 1]).unwrap(), "2 entries for 3 pairs"),
        (not_finite, "entry 2"),
        (forged, "entry 1 belongs to another pair"),
    ] {
        for error in [
            session.train_preferences(&pairs, &bad).unwrap_err(),
            session.eval_preferences(&pairs, Some(&bad)).unwrap_err(),
        ] {
            refused_with(&error, "EL-API-402", "EL-ENGINE-514");
            assert!(error.to_string().contains(words), "{error}");
        }
    }
    assert_eq!(session.steps_done(), 0);
    session.train_preferences(&pairs, &reference).unwrap();
}

#[test]
fn with_an_adapter_only_the_adapter_learns_and_the_reference_is_the_model_under_it() {
    let shape = small(false, true, 1);
    let setup = llama_small::setup(&shape).with_adamw();
    let pairs = llama_pairs(8, 6);
    let adapter = spec(2, 4.0, &["l*_attn/query", "l*_attn/value"]);

    let mut plain = preferring(&setup, 0.5);
    let base_reference = plain.preference_reference(&pairs).unwrap();

    let mut session = setup.cpu();
    session.adapt(&adapter).unwrap();
    session.prefer(&PreferenceSpec { beta: 0.5 }).unwrap();
    let reference = session.preference_reference(&pairs).unwrap();
    // The model with its new adapter computes exactly as the model under it.
    assert_eq!(
        reference
            .pairs
            .iter()
            .map(|entry| (entry.chosen.to_bits(), entry.rejected.to_bits()))
            .collect::<Vec<_>>(),
        base_reference
            .pairs
            .iter()
            .map(|entry| (entry.chosen.to_bits(), entry.rejected.to_bits()))
            .collect::<Vec<_>>()
    );
    // It is another start, though: the reference of one run does not belong to the other.
    assert_ne!(reference.model, base_reference.model);

    let before = parameters_of(session.as_ref());
    let reports: Vec<_> = (0..4)
        .map(|_| session.train_preferences(&pairs, &reference).unwrap())
        .collect();
    assert_eq!(reports[0].loss.to_bits(), LN_2.to_bits());
    assert!(reports[3].loss < reports[0].loss, "{reports:?}");
    let after = parameters_of(session.as_ref());
    same_tensors(&model_part(&after), &model_part(&before));
    let changed = after
        .iter()
        .filter(|(name, (_, values))| bits(values) != bits(&before[*name].1))
        .map(|(name, _)| name.clone())
        .collect::<Vec<_>>();
    assert!(!changed.is_empty());
    assert!(changed.iter().all(|name| is_adapter(name)), "{changed:?}");
}

#[test]
fn a_run_on_pairs_continues_bit_for_bit_and_only_as_the_same_run() {
    let scratch = Scratch::new("dpo-continue");
    for with_adapter in [false, true] {
        let shape = small(true, false, 2);
        let setup = llama_small::setup(&shape).with_adamw();
        let adapter = spec(2, 4.0, &["l*_attn/query", "l*_mlp/down"]);
        let start = |beta: f64| {
            let mut session = setup.cpu();
            if with_adapter {
                session.adapt(&adapter).unwrap();
            }
            session.prefer(&PreferenceSpec { beta }).unwrap();
            session
        };
        let pairs = llama_pairs(12, 8);
        let batches: Vec<Vec<usize>> = vec![
            vec![0, 1, 2],
            vec![3, 4, 5],
            vec![6, 7, 0],
            vec![1, 3, 5],
            vec![2, 4, 6],
        ];
        let mut original = start(0.3);
        let all = original.preference_reference(&pairs).unwrap();
        let by_batch = |_: &[PreferencePair], batch: &[usize]| all.select(batch).unwrap();
        run(original.as_mut(), &pairs, &batches[..2], by_batch);
        let path = scratch.file(&format!("two-{with_adapter}"));
        original.save(&path).unwrap();
        let expected = run(original.as_mut(), &pairs, &batches[2..], by_batch);

        let mut resumed = start(0.3);
        resumed.load(checked(&path)).unwrap();
        assert_eq!(resumed.steps_done(), 2);
        let reports = run(resumed.as_mut(), &pairs, &batches[2..], by_batch);
        assert_eq!(reports, expected);
        same_tensors(
            &parameters_of(resumed.as_ref()),
            &parameters_of(original.as_ref()),
        );

        // Another beta, another start or no run on pairs: another run.
        let mut other_beta = start(0.4);
        let error = other_beta.load(checked(&path)).unwrap_err();
        refused_with(&error, "EL-API-405", "EL-ENGINE-013");
        let mut plain = setup.cpu();
        if with_adapter {
            plain.adapt(&adapter).unwrap();
        }
        let error = plain.load(checked(&path)).unwrap_err();
        refused_with(&error, "EL-API-405", "EL-ENGINE-013");
        let mut other_setup = llama_small::setup(&shape).with_adamw();
        other_setup.seed = 18;
        let mut other_start = other_setup.cpu();
        if with_adapter {
            other_start.adapt(&adapter).unwrap();
        }
        other_start.prefer(&PreferenceSpec { beta: 0.3 }).unwrap();
        let error = other_start.load(checked(&path)).unwrap_err();
        refused_with(&error, "EL-API-405", "EL-ENGINE-013");
    }
}

/// How a model with these log-probabilities judges pairs, computed here.
fn measured(chosen: &[f32], rejected: &[f32]) -> PreferenceMeasures {
    let count = chosen.len() as f64;
    PreferenceMeasures {
        pairs: chosen.len(),
        preferred: chosen.iter().zip(rejected).filter(|(c, r)| c > r).count() as f64 / count,
        mean_margin: chosen
            .iter()
            .zip(rejected)
            .map(|(c, r)| f64::from(*c) - f64::from(*r))
            .sum::<f64>()
            / count,
    }
}

#[test]
fn every_step_and_evaluation_reports_what_the_model_prefers_and_how_far_it_moved() {
    let shape = small(true, false, 2);
    let setup = llama_small::setup(&shape).with_adamw();
    let pairs = llama_pairs(21, 6);
    let beta = 0.25_f32;
    let mut session = preferring(&setup, f64::from(beta));
    let reference = session.preference_reference(&pairs).unwrap();
    for _ in 0..4 {
        let before = session.eval_preferences(&pairs, Some(&reference)).unwrap();
        assert_eq!(before.measures, measured(&before.chosen, &before.rejected));
        let report = session.train_preferences(&pairs, &reference).unwrap();
        // The step reports the pairs as the model judged them before it.
        assert_eq!(report.measures, before.measures);
        let reward = before.reward.unwrap();
        assert_eq!(report.reward, reward);
        assert_eq!(report.loss, reward.loss);
        let margins: Vec<f64> = (0..pairs.len())
            .map(|at| {
                let entry = &reference.pairs[at];
                f64::from(beta)
                    * ((f64::from(before.chosen[at]) - f64::from(entry.chosen))
                        - (f64::from(before.rejected[at]) - f64::from(entry.rejected)))
            })
            .collect();
        let count = margins.len() as f64;
        assert_eq!(
            reward.accuracy,
            margins.iter().filter(|m| **m > 0.0).count() as f64 / count
        );
        assert!((reward.mean_margin - margins.iter().sum::<f64>() / count).abs() < 1e-12);
    }
    let after = session.eval_preferences(&pairs, Some(&reference)).unwrap();
    // On the pairs it learned from, the model has moved towards the chosen answers.
    let reward = after.reward.unwrap();
    assert!(reward.mean_margin > 0.0, "{reward:?}");
    assert!(reward.loss < LN_2, "{reward:?}");
    // Without a reference there is nothing to measure the move against.
    assert_eq!(session.eval_preferences(&pairs, None).unwrap().reward, None);
}

#[test]
fn a_huge_beta_gives_finite_losses_or_a_clear_refusal() {
    let shape = small(true, false, 2);
    for beta in [1e10, 1e30, 3.4e38] {
        let setup = llama_small::setup(&shape).with_adamw();
        let pairs = llama_pairs(41, 4);
        let mut session = preferring(&setup, beta);
        let reference = session.preference_reference(&pairs).unwrap();
        for _ in 0..4 {
            match session.train_preferences(&pairs, &reference) {
                Ok(report) => {
                    assert!(report.loss.is_finite(), "beta {beta}: {report:?}");
                    assert!(report.reward.mean_margin.is_finite(), "beta {beta}");
                }
                Err(error) => {
                    // A gradient beyond f32 is refused as a step that is not applied.
                    let steps = session.steps_done();
                    assert!(
                        error.to_string().contains("not finite"),
                        "beta {beta}: {error}"
                    );
                    assert_eq!(session.steps_done(), steps);
                    break;
                }
            }
        }
        let evaluation = session.eval_preferences(&pairs, Some(&reference)).unwrap();
        assert!(evaluation.reward.unwrap().loss.is_finite(), "beta {beta}");
    }
}

#[test]
fn a_session_of_identical_pairs_learns_nothing_wrong_from_their_order() {
    // The same pairs in another order give the same loss up to the order of a sum, and the
    // measures count every pair once.
    let shape = small(true, false, 2);
    let setup = llama_small::setup(&shape);
    let pairs = llama_pairs(51, 5);
    let mut session = preferring(&setup, 0.1);
    let reference = session.preference_reference(&pairs).unwrap();
    let order = [4, 2, 0, 3, 1];
    let reordered: Vec<_> = order.iter().map(|at| pairs[*at].clone()).collect();
    let selected = reference.select(&order).unwrap();
    let left = session.eval_preferences(&pairs, Some(&reference)).unwrap();
    let right = session
        .eval_preferences(&reordered, Some(&selected))
        .unwrap();
    for (at, original) in order.iter().enumerate() {
        assert!((left.chosen[*original] - right.chosen[at]).abs() <= 2e-5);
    }
    assert_eq!(left.measures.pairs, right.measures.pairs);
    assert_eq!(left.measures.preferred, right.measures.preferred);
}
