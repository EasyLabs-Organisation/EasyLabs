//! Low-rank adapters (LoRA): the model starts out exactly as it was, only the adapter
//! trains, outputs and derivatives agree with a second computation in `f64`, a merged
//! model computes exactly as the adapted one, the count of trainable numbers splits, and
//! senseless adapters are refused without changing anything.

mod common;

use common::{
    Setup, Task, bits,
    features::{self, uniform},
    llama_small::{self, random_weights, scores, task_rows},
    lora::{Tensors, is_adapter, model_part, refused_with, same_names, source, spec},
    mlp, parameters_of, train,
};
use easylabs_api::{ParameterCount, Session};
use easylabs_engine::BurnEngine;
use easylabs_ir::{BlockId, DeviceChoice, LoraSpec, LoraTarget, ParamValue};

/// The matrices of the small Llama models the tests adapt: two projections of every
/// attention, the last matrix of every feed-forward part and the table of the embedding,
/// which the tied model shares with its output head.
fn llama_targets() -> LoraSpec {
    spec(
        4,
        8.0,
        &[
            "l*_attn/query",
            "l*_attn/value",
            "l*_mlp/down",
            "embed/weight",
        ],
    )
}

/// A session of `shape` with random weights of `seed` under the published names.
fn llama_session(shape: &easylabs_engine::LlamaShape, seed: u64, adamw: bool) -> Box<dyn Session> {
    let mut setup = llama_small::setup(shape);
    if adamw {
        setup = setup.with_adamw();
    }
    let mut session = setup.cpu();
    let (_, mut weights) = random_weights(shape, seed);
    session
        .load_weights(&mut weights, &shape.weight_plan())
        .unwrap();
    session
}

#[test]
fn an_adapter_starts_with_exactly_the_outputs_of_the_model() {
    for shape in llama_small::shapes() {
        let mut session = llama_session(&shape, 3, false);
        let rows = task_rows(11);
        let before = scores(session.as_mut(), &rows);
        let parameters = parameters_of(session.as_ref());
        session.adapt(&llama_targets()).unwrap();
        assert_eq!(bits(&scores(session.as_mut(), &rows)), bits(&before));
        let after = parameters_of(session.as_ref());
        assert_eq!(model_part(&after), parameters);
        for (name, (_, values)) in &after {
            if name.ends_with(":b") {
                assert!(values.iter().all(|value| value.to_bits() == 0), "{name}");
            } else if name.ends_with(":a") {
                assert!(values.iter().any(|value| *value != 0.0), "{name}");
            }
        }
    }
}

#[test]
fn negative_zeros_of_the_model_stay_negative_zeros_under_a_new_adapter() {
    let mut session = Setup::new(mlp()).cpu();
    let mut parameters = parameters_of(session.as_ref());
    for name in ["emb/weight", "l1/weight", "out/weight"] {
        let (_, values) = parameters.get_mut(name).unwrap();
        for value in values.iter_mut().step_by(3) {
            *value = -0.0;
        }
    }
    session
        .load_weights(&mut source(&parameters), &same_names(parameters.keys()))
        .unwrap();
    let mut task = Task::new(4);
    let batch = task.next_batch();
    let outputs = |session: &mut dyn Session| -> Vec<u32> {
        let report = session.eval(&batch).unwrap();
        match report.outputs[0].values() {
            easylabs_api::HostValues::F32(values) => bits(values),
            easylabs_api::HostValues::I64(_) => panic!("scores expected"),
        }
    };
    let before = outputs(session.as_mut());
    session
        .adapt(&spec(2, 4.0, &["emb/weight", "l1/weight", "out/weight"]))
        .unwrap();
    assert_eq!(outputs(session.as_mut()), before);

    // A model that gives out the rows of its table as they are: a -0 of the table that
    // turned into +0 would show in its output, where a sum would hide it.
    let mut graph = mlp();
    graph.nodes.truncate(2);
    graph.outputs[0].node = "emb".into();
    let mut table_only = Setup::new(graph).cpu();
    let table = parameters.get_key_value("emb/weight").unwrap();
    let table = Tensors::from([(table.0.clone(), table.1.clone())]);
    table_only
        .load_weights(&mut source(&table), &same_names(table.keys()))
        .unwrap();
    let rows = outputs(table_only.as_mut());
    assert!(rows.contains(&(-0.0_f32).to_bits()));
    table_only.adapt(&spec(2, 4.0, &["emb/weight"])).unwrap();
    assert_eq!(outputs(table_only.as_mut()), rows);

    let merged = session.merged_weights().unwrap();
    let mut plain = Setup::new(mlp()).cpu();
    let mut merged_source = merged;
    plain
        .load_weights(&mut merged_source, &same_names(parameters.keys()))
        .unwrap();
    assert_eq!(parameters_of(plain.as_ref()), parameters);
    for name in ["emb/weight", "l1/weight", "out/weight"] {
        let (_, values) = &parameters_of(plain.as_ref())[name];
        assert!(
            values
                .iter()
                .step_by(3)
                .all(|value| value.to_bits() == (-0.0_f32).to_bits()),
            "{name}"
        );
    }
}

#[test]
fn training_changes_the_adapter_and_not_a_single_bit_of_the_model() {
    for shape in llama_small::shapes() {
        let mut session = llama_session(&shape, 5, true);
        let model = parameters_of(session.as_ref());
        session.adapt(&llama_targets()).unwrap();
        let started = parameters_of(session.as_ref());
        train(session.as_mut(), &mut Task::new(6), 6);
        let scratch = common::Scratch::new("lora-train");
        let saved =
            common::saved_tensors(&common::saved_bytes(session.as_ref(), &scratch, "after"));
        let after: Tensors = saved
            .iter()
            .filter(|(name, _)| !name.starts_with("state:"))
            .map(|(name, tensor)| (name.clone(), tensor.clone()))
            .collect();
        // Every tensor of the model, norms, embedding, the shared table and the adapted
        // matrices among them, keeps every bit.
        assert_eq!(model_part(&after).len(), model.len());
        for (name, (shape, values)) in &model {
            let (saved_shape, saved_values) = &after[name];
            assert_eq!(saved_shape, shape, "{name}");
            assert_eq!(bits(saved_values), bits(values), "{name}");
        }
        // Every tensor of the adapter has changed.
        let adapter: Vec<&String> = after.keys().filter(|name| is_adapter(name)).collect();
        assert_eq!(adapter.len(), 2 * (2 * 2 + 2 + 1));
        for name in adapter {
            assert_ne!(bits(&after[name].1), bits(&started[name].1), "{name}");
        }
        // The optimizer keeps state for the adapter alone.
        for key in saved
            .keys()
            .filter(|key| key.starts_with("state:optimizer:"))
        {
            let tensor = key.split_once('/').map(|(_, name)| name).unwrap();
            assert!(is_adapter(tensor), "{key}");
        }
    }
}

/// The second computation of the model of [`outputs_and_derivatives_agree_with_a_second_computation`]
/// in `f64`: two linear layers, each matrix with its adapter, and cross entropy.
struct Reference<'t> {
    tensors: &'t Tensors,
    scale: f64,
    rank: usize,
}

/// The sizes of that model: features, hidden width, classes and examples.
const INPUTS: usize = 4;
const HIDDEN: usize = 6;
const CLASSES: usize = 5;
const ROWS: usize = 8;

impl Reference<'_> {
    fn values(&self, name: &str) -> Vec<f64> {
        self.tensors[name]
            .1
            .iter()
            .map(|value| f64::from(*value))
            .collect()
    }

    /// `W + s * A * B` of the layer `layer`, `[rows, columns]`, with `A` and `B` replaced
    /// where given.
    fn effective(
        &self,
        layer: &str,
        rows: usize,
        columns: usize,
        down: &[f64],
        up: &[f64],
    ) -> Vec<f64> {
        let weight = self.values(&format!("{layer}/weight"));
        let mut effective = weight;
        for row in 0..rows {
            for column in 0..columns {
                let added: f64 = (0..self.rank)
                    .map(|k| down[row * self.rank + k] * up[k * columns + column])
                    .sum();
                effective[row * columns + column] += self.scale * added;
            }
        }
        effective
    }

    /// The scores and the loss for `features` and `classes`, with the tensors of the
    /// adapters given in the order `l1:a`, `l1:b`, `out:a`, `out:b`.
    fn run(&self, features: &[f64], classes: &[i64], adapters: &[Vec<f64>; 4]) -> (Vec<f64>, f64) {
        let first = self.effective("l1", INPUTS, HIDDEN, &adapters[0], &adapters[1]);
        let second = self.effective("out", HIDDEN, CLASSES, &adapters[2], &adapters[3]);
        let (first_bias, second_bias) = (self.values("l1/bias"), self.values("out/bias"));
        let mut scores = vec![0.0; ROWS * CLASSES];
        let mut loss = 0.0;
        for row in 0..ROWS {
            let hidden: Vec<f64> = (0..HIDDEN)
                .map(|j| {
                    first_bias[j]
                        + (0..INPUTS)
                            .map(|i| features[row * INPUTS + i] * first[i * HIDDEN + j])
                            .sum::<f64>()
                })
                .collect();
            for class in 0..CLASSES {
                scores[row * CLASSES + class] = second_bias[class]
                    + (0..HIDDEN)
                        .map(|j| hidden[j] * second[j * CLASSES + class])
                        .sum::<f64>();
            }
            let row_scores = &scores[row * CLASSES..(row + 1) * CLASSES];
            let largest = row_scores.iter().copied().fold(f64::NEG_INFINITY, f64::max);
            let sum: f64 = row_scores.iter().map(|score| (score - largest).exp()).sum();
            loss += largest + sum.ln() - row_scores[classes[row] as usize];
        }
        (scores, loss / ROWS as f64)
    }

    /// The derivatives of the loss by the four tensors of the adapters, worked out by hand.
    fn derivatives(
        &self,
        features: &[f64],
        classes: &[i64],
        adapters: &[Vec<f64>; 4],
    ) -> [Vec<f64>; 4] {
        let first = self.effective("l1", INPUTS, HIDDEN, &adapters[0], &adapters[1]);
        let second = self.effective("out", HIDDEN, CLASSES, &adapters[2], &adapters[3]);
        let first_bias = self.values("l1/bias");
        let (scores, _) = self.run(features, classes, adapters);
        let mut d_first = vec![0.0; INPUTS * HIDDEN];
        let mut d_second = vec![0.0; HIDDEN * CLASSES];
        for row in 0..ROWS {
            let hidden: Vec<f64> = (0..HIDDEN)
                .map(|j| {
                    first_bias[j]
                        + (0..INPUTS)
                            .map(|i| features[row * INPUTS + i] * first[i * HIDDEN + j])
                            .sum::<f64>()
                })
                .collect();
            let row_scores = &scores[row * CLASSES..(row + 1) * CLASSES];
            let largest = row_scores.iter().copied().fold(f64::NEG_INFINITY, f64::max);
            let sum: f64 = row_scores.iter().map(|score| (score - largest).exp()).sum();
            let d_scores: Vec<f64> = (0..CLASSES)
                .map(|class| {
                    let share = (row_scores[class] - largest).exp() / sum;
                    let right = f64::from(u8::from(classes[row] as usize == class));
                    (share - right) / ROWS as f64
                })
                .collect();
            for j in 0..HIDDEN {
                for class in 0..CLASSES {
                    d_second[j * CLASSES + class] += hidden[j] * d_scores[class];
                }
            }
            for j in 0..HIDDEN {
                let d_hidden: f64 = (0..CLASSES)
                    .map(|class| d_scores[class] * second[j * CLASSES + class])
                    .sum();
                for i in 0..INPUTS {
                    d_first[i * HIDDEN + j] += features[row * INPUTS + i] * d_hidden;
                }
            }
        }
        let through = |d_weight: &[f64], down: &[f64], up: &[f64], rows: usize, columns: usize| {
            let rank = self.rank;
            let mut d_down = vec![0.0; rows * rank];
            let mut d_up = vec![0.0; rank * columns];
            for row in 0..rows {
                for column in 0..columns {
                    let d = d_weight[row * columns + column] * self.scale;
                    for k in 0..rank {
                        d_down[row * rank + k] += d * up[k * columns + column];
                        d_up[k * columns + column] += d * down[row * rank + k];
                    }
                }
            }
            (d_down, d_up)
        };
        let (a1, b1) = through(&d_first, &adapters[0], &adapters[1], INPUTS, HIDDEN);
        let (a2, b2) = through(&d_second, &adapters[2], &adapters[3], HIDDEN, CLASSES);
        [a1, b1, a2, b2]
    }
}

#[test]
fn outputs_and_derivatives_agree_with_a_second_computation_in_f64() {
    let graph = features::graph(&[
        (
            "l1",
            "std.linear",
            &[("width", ParamValue::Int(HIDDEN as i64))],
        ),
        (
            "out",
            "std.linear",
            &[("width", ParamValue::Int(CLASSES as i64))],
        ),
    ]);
    let setup = features::setup(graph, INPUTS);
    let mut session = setup.cpu();
    let adapter = spec(2, 3.0, &["l1/weight", "out/weight"]);
    session.adapt(&adapter).unwrap();
    let inputs = uniform(7, "features", ROWS * INPUTS);
    let classes: Vec<i64> = (0..ROWS).map(|row| (row * 3 % CLASSES) as i64).collect();
    let batch = features::batch(ROWS, &inputs, Some(&classes));
    // A few steps first, so that `B` is no longer zero and `A` gets derivatives too.
    for _ in 0..3 {
        session.train_step(&batch).unwrap();
    }
    let before = parameters_of(session.as_ref());
    let names = [
        "lora:l1/weight:a",
        "lora:l1/weight:b",
        "lora:out/weight:a",
        "lora:out/weight:b",
    ];
    let reference = Reference {
        tensors: &before,
        scale: 1.5,
        rank: 2,
    };
    let adapters: [Vec<f64>; 4] = names.map(|name| reference.values(name));
    let features: Vec<f64> = inputs.iter().map(|value| f64::from(*value)).collect();
    let (expected_scores, expected_loss) = reference.run(&features, &classes, &adapters);

    let computed = features::scores(session.as_mut(), ROWS, &inputs);
    let worst_score = computed
        .iter()
        .zip(&expected_scores)
        .map(|(computed, expected)| (f64::from(*computed) - expected).abs())
        .fold(0.0, f64::max);
    eprintln!("largest difference of a score to the second computation: {worst_score:e}");
    assert!(worst_score < 1e-5, "{worst_score}");

    // Plain SGD with a learning rate of 0.5: the step is minus half the derivative.
    let report = session.train_step(&batch).unwrap();
    assert!(
        (f64::from(report.loss) - expected_loss).abs() < 1e-5,
        "{} {expected_loss}",
        report.loss
    );
    let after = parameters_of(session.as_ref());
    assert_eq!(model_part(&after), model_part(&before));
    let by_hand = reference.derivatives(&features, &classes, &adapters);
    let mut worst_derivative = 0.0_f64;
    let mut worst_difference = 0.0_f64;
    for (index, name) in names.iter().enumerate() {
        let (old, new) = (&before[*name].1, &after[*name].1);
        for (position, (old, new)) in old.iter().zip(new).enumerate() {
            let engine = (f64::from(*old) - f64::from(*new)) / 0.5;
            let expected = by_hand[index][position];
            worst_derivative = worst_derivative.max((engine - expected).abs());
            // The derivative by hand against a central difference of the second computation.
            let step = 1e-6;
            let mut shifted = adapters.clone();
            shifted[index][position] += step;
            let (_, up) = reference.run(&features, &classes, &shifted);
            shifted[index][position] -= 2.0 * step;
            let (_, down) = reference.run(&features, &classes, &shifted);
            let numeric = (up - down) / (2.0 * step);
            worst_difference = worst_difference.max((numeric - expected).abs());
        }
    }
    eprintln!(
        "largest difference of a derivative of the engine to the one by hand: \
         {worst_derivative:e}; of the one by hand to the central difference: {worst_difference:e}"
    );
    assert!(worst_derivative < 2e-6, "{worst_derivative}");
    assert!(worst_difference < 1e-8, "{worst_difference}");
    // The derivatives are not all zero: the check compares something.
    assert!(by_hand.iter().flatten().any(|value| value.abs() > 1e-3));
}

#[test]
fn a_merged_model_computes_exactly_as_the_adapted_one_and_the_original_stays() {
    for shape in llama_small::shapes() {
        let adapter = llama_targets();
        let mut session = llama_session(&shape, 8, true);
        session.adapt(&adapter).unwrap();
        let mut twin = llama_session(&shape, 8, true);
        twin.adapt(&adapter).unwrap();
        let mut task = Task::new(9);
        for _ in 0..4 {
            let batch = task.next_batch();
            session.train_step(&batch).unwrap();
            twin.train_step(&batch).unwrap();
        }
        let rows = task_rows(12);
        let adapted = scores(session.as_mut(), &rows);
        let parameters = parameters_of(session.as_ref());

        let mut merged = session.merged_weights().unwrap();
        // Merging is a step of its own: the session keeps every bit and trains on exactly
        // as its twin that never merged.
        assert_eq!(parameters_of(session.as_ref()), parameters);
        assert_eq!(bits(&scores(session.as_mut(), &rows)), bits(&adapted));
        let next = task.next_batch();
        assert_eq!(
            session.train_step(&next).unwrap().loss.to_bits(),
            twin.train_step(&next).unwrap().loss.to_bits()
        );

        let model = model_part(&parameters);
        let mut plain = llama_small::setup(&shape).cpu();
        plain
            .load_weights(&mut merged, &same_names(model.keys()))
            .unwrap();
        assert_eq!(plain.parameter_count().unwrap().frozen, 0);
        // The merged matrices are the matrices a step computes with, so the model without an
        // adapter gives the same scores to the bit.
        assert_eq!(bits(&scores(plain.as_mut(), &rows)), bits(&adapted));

        // Against `W + (alpha / r) * B * A` worked out in `f64`, every merged number is off
        // by little more than the rounding of one `f32`.
        let merged_values = parameters_of(plain.as_ref());
        let mut worst = 0.0_f64;
        for (name, (shape, values)) in &model {
            let merged = &merged_values[name].1;
            let down = format!("lora:{name}:a");
            if !parameters.contains_key(&down) {
                assert_eq!(bits(merged), bits(values), "{name}");
                continue;
            }
            let (rows, columns) = (shape[0], shape[1]);
            let a = &parameters[&down].1;
            let b = &parameters[&format!("lora:{name}:b")].1;
            for row in 0..rows {
                for column in 0..columns {
                    let added: f64 = (0..4)
                        .map(|k| f64::from(a[row * 4 + k]) * f64::from(b[k * columns + column]))
                        .sum();
                    let expected = f64::from(values[row * columns + column]) + 2.0 * added;
                    let found = f64::from(merged[row * columns + column]);
                    // In units of the last place of the larger of `W` and `s * A * B`.
                    let larger = f64::from(values[row * columns + column])
                        .abs()
                        .max((2.0 * added).abs())
                        .max(f64::from(f32::MIN_POSITIVE));
                    let ulp = f64::from(f32::EPSILON) * larger;
                    worst = worst.max((found - expected).abs() / ulp);
                }
            }
        }
        eprintln!(
            "largest difference of a merged number to f64, in units of the last place: {worst}"
        );
        assert!(worst <= 4.0, "{worst}");
    }
}

#[test]
fn the_count_splits_trainable_and_frozen_numbers_as_the_formula_says() {
    // 32 * 32 + (32 * 64 + 64) + (64 * 32 + 32) + (32 * 32 + 32)
    const MODEL: u64 = 6272;
    let mut session = Setup::new(mlp()).cpu();
    let all = ParameterCount {
        trainable: MODEL,
        frozen: 0,
    };
    assert_eq!(session.parameter_count().unwrap(), all);
    for rank in [1_u32, 3, 32] {
        let mut session = Setup::new(mlp()).cpu();
        session.adapt(&spec(rank, 1.0, &["l*/weight"])).unwrap();
        // r * (d_in + d_out) for l1 [32, 64] and l2 [64, 32].
        let expected = u64::from(rank) * (32 + 64) * 2;
        assert_eq!(
            session.parameter_count().unwrap(),
            ParameterCount {
                trainable: expected,
                frozen: MODEL,
            }
        );
    }
    session.freeze(&["emb/weight".to_owned()]).unwrap();
    assert_eq!(
        session.parameter_count().unwrap(),
        ParameterCount {
            trainable: MODEL - 1024,
            frozen: 1024,
        }
    );
}

#[test]
fn a_target_can_choose_by_block() {
    let by_block = |tensor: &str, block: &str| LoraSpec {
        rank: 2,
        alpha: 2.0,
        targets: vec![LoraTarget {
            tensor: tensor.to_owned(),
            block: Some(BlockId::new(block)),
        }],
    };
    let mut session = Setup::new(mlp()).cpu();
    session.adapt(&by_block("*/weight", "std.linear")).unwrap();
    assert_eq!(session.parameter_count().unwrap().trainable, 2 * 96 * 2);
    let names: Vec<String> = parameters_of(session.as_ref())
        .into_keys()
        .filter(|name| is_adapter(name))
        .collect();
    assert_eq!(
        names,
        [
            "lora:l1/weight:a",
            "lora:l1/weight:b",
            "lora:l2/weight:a",
            "lora:l2/weight:b"
        ]
    );
    let mut session = Setup::new(mlp()).cpu();
    session.adapt(&by_block("*", "std.embedding")).unwrap();
    assert_eq!(session.parameter_count().unwrap().trainable, 2 * 64);
    let mut session = Setup::new(mlp()).cpu();
    let error = session
        .adapt(&by_block("*/weight", "std.attention"))
        .unwrap_err();
    refused_with(&error, "EL-API-408", "EL-ENGINE-405");
}

#[test]
fn senseless_adapters_are_refused_with_a_clear_message_and_change_nothing() {
    let refusals: Vec<(LoraSpec, &str, &str)> = vec![
        (spec(0, 1.0, &["l1/weight"]), "EL-ENGINE-401", "rank 0"),
        (
            spec(33, 1.0, &["l1/weight"]),
            "EL-ENGINE-402",
            "\"l1/weight\"",
        ),
        (spec(1, 0.0, &["l1/weight"]), "EL-ENGINE-403", "alpha = 0"),
        (spec(1, -1.0, &["l1/weight"]), "EL-ENGINE-403", "alpha = -1"),
        (
            spec(1, f64::NAN, &["l1/weight"]),
            "EL-ENGINE-403",
            "alpha = NaN",
        ),
        (
            spec(1, f64::INFINITY, &["l1/weight"]),
            "EL-ENGINE-403",
            "alpha = inf",
        ),
        // alpha / rank is too large, and too small, for a 32-bit number.
        (spec(1, 1e300, &["l1/weight"]), "EL-ENGINE-403", "32-bit"),
        (spec(1, 1e-300, &["l1/weight"]), "EL-ENGINE-403", "32-bit"),
        (spec(1, 1.0, &[]), "EL-ENGINE-404", "no tensors"),
        (
            spec(1, 1.0, &["l9/weight"]),
            "EL-ENGINE-405",
            "\"l9/weight\"",
        ),
        (
            spec(1, 1.0, &["l1/weight", "l*/gain"]),
            "EL-ENGINE-405",
            "target 1",
        ),
        (
            spec(1, 1.0, &["l1/bias"]),
            "EL-ENGINE-406",
            "\"l1/bias\" of shape [64]",
        ),
        (spec(1, 1.0, &["l1/*"]), "EL-ENGINE-406", "only a matrix"),
    ];
    let mut task = Task::new(2);
    let batch = task.next_batch();
    for (adapter, code, words) in refusals {
        let mut session = Setup::new(mlp()).cpu();
        let count = session.parameter_count().unwrap();
        let before = session.eval(&batch).unwrap();
        let parameters = parameters_of(session.as_ref());
        let error = session.adapt(&adapter).unwrap_err();
        refused_with(&error, "EL-API-408", code);
        assert!(error.to_string().contains(words), "{error}");
        assert_eq!(session.parameter_count().unwrap(), count);
        assert_eq!(session.eval(&batch).unwrap(), before);
        assert_eq!(parameters_of(session.as_ref()), parameters);
        let error = session.merged_weights().unwrap_err();
        refused_with(&error, "EL-API-408", "EL-ENGINE-410");
        // The session takes a sensible adapter afterwards.
        session.adapt(&spec(32, 1.0, &["l1/weight"])).unwrap();
    }
}

#[test]
fn an_adapter_is_attached_once_before_the_first_step_and_before_no_weights() {
    let mut task = Task::new(1);
    let mut started = Setup::new(mlp()).cpu();
    started.train_step(&task.next_batch()).unwrap();
    let error = started.adapt(&spec(1, 1.0, &["l1/weight"])).unwrap_err();
    refused_with(&error, "EL-API-408", "EL-ENGINE-301");

    let mut session = Setup::new(mlp()).cpu();
    let parameters = parameters_of(session.as_ref());
    session.adapt(&spec(1, 1.0, &["l1/weight"])).unwrap();
    let error = session.adapt(&spec(1, 1.0, &["l2/weight"])).unwrap_err();
    refused_with(&error, "EL-API-408", "EL-ENGINE-409");
    let error = session
        .load_weights(&mut source(&parameters), &same_names(parameters.keys()))
        .unwrap_err();
    refused_with(&error, "EL-API-408", "EL-ENGINE-411");
    let scratch = common::Scratch::new("lora-plain");
    let error = Setup::new(mlp())
        .cpu()
        .save_adapter(&scratch.file("none"))
        .unwrap_err();
    refused_with(&error, "EL-API-408", "EL-ENGINE-410");
    assert!(!scratch.file("none").exists());
}

#[test]
fn the_limits_of_the_safety_profile_and_the_engine_hold_for_an_adapter() {
    // The profile counts the adapter with the model: one number too many is refused.
    let adapter = spec(2, 1.0, &["l*/weight"]);
    let added = 2 * 96 * 2;
    for (limit, allowed) in [(6272 + added, true), (6272 + added - 1, false)] {
        let mut setup = Setup::new(mlp());
        setup.limits.training.max_parameters = limit;
        let mut session = setup.cpu();
        match session.adapt(&adapter) {
            Ok(()) => assert!(allowed),
            Err(error) => {
                assert!(!allowed, "{error}");
                refused_with(&error, "EL-API-408", "EL-ENGINE-407");
                assert_eq!(session.parameter_count().unwrap().frozen, 0);
            }
        }
    }

    // A checkpoint with the adapter would be larger than a session reads: refused, and the
    // session stays as it was.
    let scratch = common::Scratch::new("lora-limit");
    let plain = Setup::new(mlp()).cpu();
    let size = common::saved_bytes(plain.as_ref(), &scratch, "plain").len() as u64;
    let mut setup = Setup::new(mlp());
    setup.engine = BurnEngine::new().with_checkpoint_limit(size + 2048);
    let mut session = setup.cpu();
    let count = session.parameter_count().unwrap();
    let error = session.adapt(&spec(8, 1.0, &["l*/weight"])).unwrap_err();
    refused_with(&error, "EL-API-406", "EL-ENGINE-005");
    assert_eq!(session.parameter_count().unwrap(), count);
    session.adapt(&spec(1, 1.0, &["l1/weight"])).unwrap();

    // A tensor limit that holds every tensor of a step of the model holds its adapter, the
    // product `A * B` and the merged matrix too: none of them is larger than its matrix.
    // The largest tensor of a step is the output of `l1`, `[8, 16, 64]` numbers.
    let mut setup = Setup::new(mlp());
    setup.engine = BurnEngine::new().with_tensor_limit(8 * 16 * 64 * 4);
    train(setup.cpu().as_mut(), &mut Task::new(3), 2);
    let mut session = setup.compile(DeviceChoice::Cpu).unwrap();
    session.adapt(&spec(32, 1.0, &["*/weight"])).unwrap();
    train(session.as_mut(), &mut Task::new(3), 2);
    session.merged_weights().unwrap();
}
