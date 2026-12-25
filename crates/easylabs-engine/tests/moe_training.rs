//! A mixture of experts learns a task in which every kind of input needs another expert.
//!
//! The task (see `common/moe_task.rs`): three kinds of examples, each decided by the sign
//! of another of three numbers. The thresholds come from the task, not from a run:
//!
//! - Guessing a constant answer is right about half of the time, with a loss of about
//!   ln 2 = 0.693: the answers are the signs of evenly drawn numbers.
//! - A single linear expert has the same slopes for every kind, so it cannot pick the
//!   number by the kind. The rule that weighs the three numbers alike, the best one that
//!   treats the kinds alike, is right with the chance P(u1 (u1 + u2 + u3) > 0) = 17/24,
//!   about 0.71, for numbers drawn evenly from -1 to 1. Below 0.8 is required of it: the
//!   premise of the task.
//! - A mixture whose router weighs the experts by the kind can be right every time.
//!   Required are nine in ten on held-back examples, well above 0.71, and at least 0.1
//!   more than the single expert, with a lower loss than both the single expert and the
//!   constant answer.
//! - The router has to tell the kinds apart. The mean weights of any two kinds differ by a
//!   total variation of at least 0.2: a router blind to the kind would give means over the
//!   200 examples of a kind that differ by chance alone, by a standard error of at most
//!   0.5 / sqrt(200) = 0.035 per expert.
//! - The routing is what solves the task: the same trained experts with the same mean
//!   weights for every example are a single linear rule again and have to fall below 0.8,
//!   like the single expert. This is computed in `f64` in this file from the trained
//!   tensors, and the same computation with the router's own weights has to reproduce the
//!   engine's answers.

mod common;

use common::{
    block_use,
    moe_task::{self, Example, FEATURES, KINDS},
    parameters_of,
};
use easylabs_api::{HostTensor, HostValues};
use easylabs_ir::{Graph, ParamValue};
use std::collections::BTreeMap;

/// The number of training examples.
const TRAIN: usize = 600;
/// The number of held-back examples, which no step sees.
const HELD_BACK: usize = 600;
/// The examples of one step.
const BATCH: usize = 60;
/// The steps of a run: thirty passes over the training examples.
const STEPS: usize = 300;
/// The learning rate of AdamW.
const RATE: f64 = 0.05;
/// The seeds of the runs: the starting values and the examples both depend on them.
const SEEDS: [u64; 3] = [0, 1, 2];
/// The number of experts of the mixture.
const EXPERTS: usize = 3;

/// The batch of the step `step`: the training examples in turn.
fn step_batch(examples: &[Example], step: usize) -> easylabs_api::Batch {
    let start = (step * BATCH) % examples.len();
    let chosen: Vec<Example> = (0..BATCH)
        .map(|place| examples[(start + place) % examples.len()].clone())
        .collect();
    moe_task::batch(&chosen)
}

fn floats(tensor: &HostTensor) -> Vec<f32> {
    match tensor.values() {
        HostValues::F32(values) => values.clone(),
        HostValues::I64(_) => panic!("scores are floating point numbers"),
    }
}

/// What a trained model does on the held-back examples.
struct Measured {
    loss: f32,
    accuracy: f64,
    /// The router's weights of every held-back example, if the model has a router.
    weights: Option<Vec<f32>>,
    parameters: BTreeMap<String, (Vec<usize>, Vec<f32>)>,
}

/// Trains `graph` with `seed` and measures it on the held-back examples.
fn train_and_measure(graph: Graph, seed: u64) -> (Measured, Vec<Example>) {
    let setup = moe_task::setup(graph, seed, STEPS as u64, RATE);
    let mut session = setup.cpu();
    let training = moe_task::examples(seed, "train", TRAIN);
    for step in 0..STEPS {
        let report = session.train_step(&step_batch(&training, step)).unwrap();
        assert!(report.loss.is_finite());
    }
    let held_back = moe_task::examples(seed, "held-back", HELD_BACK);
    let report = session.eval(&moe_task::batch(&held_back)).unwrap();
    let scores = floats(&report.outputs[0]);
    let right = held_back
        .iter()
        .zip(scores.chunks(2))
        .filter(|(example, pair)| i64::from(pair[1] > pair[0]) == example.label)
        .count();
    let measured = Measured {
        loss: report.loss.unwrap(),
        accuracy: right as f64 / held_back.len() as f64,
        weights: report.outputs.get(1).map(floats),
        parameters: parameters_of(session.as_ref()),
    };
    (measured, held_back)
}

/// The loss and the accuracy of the best constant answer on the held-back examples.
fn constant_answer(seed: u64) -> (f64, f64) {
    let held_back = moe_task::examples(seed, "held-back", HELD_BACK);
    let yes = held_back
        .iter()
        .filter(|example| example.label == 1)
        .count() as f64;
    let share = yes / held_back.len() as f64;
    let entropy = -(share * share.ln() + (1.0 - share) * (1.0 - share).ln());
    (entropy, share.max(1.0 - share))
}

/// The router's mean weight of every expert, per kind.
fn routing(examples: &[Example], weights: &[f32]) -> Vec<Vec<f64>> {
    let mut sums = vec![vec![0.0; EXPERTS]; KINDS];
    let mut counts = [0usize; KINDS];
    for (example, line) in examples.iter().zip(weights.chunks(EXPERTS)) {
        counts[example.kind] += 1;
        for (sum, weight) in sums[example.kind].iter_mut().zip(line) {
            *sum += f64::from(*weight);
        }
    }
    sums.iter()
        .zip(counts)
        .map(|(line, count)| line.iter().map(|sum| sum / count as f64).collect())
        .collect()
}

/// Half the sum of the differences: the share of weight that goes elsewhere.
fn total_variation(one: &[f64], other: &[f64]) -> f64 {
    one.iter()
        .zip(other)
        .map(|(a, b)| (a - b).abs())
        .sum::<f64>()
        / 2.0
}

/// The share of `examples` the trained experts in `parameters` answer right when the
/// example `i` gives them the weights `weight_of(i)`, computed in `f64`.
fn accuracy_with(
    parameters: &BTreeMap<String, (Vec<usize>, Vec<f32>)>,
    examples: &[Example],
    weight_of: impl Fn(usize) -> Vec<f64>,
) -> f64 {
    let right = examples
        .iter()
        .enumerate()
        .filter(|(place, example)| {
            let weights = weight_of(*place);
            let mut scores = [0.0; 2];
            for (expert, weight) in weights.iter().enumerate() {
                let matrix = &parameters[&format!("expert{}/weight", expert + 1)].1;
                let bias = &parameters[&format!("expert{}/bias", expert + 1)].1;
                for (answer, score) in scores.iter_mut().enumerate() {
                    let product: f64 = (0..FEATURES)
                        .map(|f| f64::from(example.features[f]) * f64::from(matrix[f * 2 + answer]))
                        .sum();
                    *score += weight * (product + f64::from(bias[answer]));
                }
            }
            i64::from(scores[1] > scores[0]) == example.label
        })
        .count();
    right as f64 / examples.len() as f64
}

#[test]
fn a_mixture_of_experts_learns_what_a_single_expert_cannot_and_routes_the_kinds_apart() {
    let mixtures = [("soft", 3, true), ("top-2", 2, true), ("top-1", 1, false)];
    for seed in SEEDS {
        let (constant_loss, constant_accuracy) = constant_answer(seed);
        let (single, _) = train_and_measure(moe_task::single_expert(), seed);
        let (dense, _) = train_and_measure(moe_task::dense(8), seed);
        println!(
            "seed {seed}: constant answer loss {constant_loss:.4} accuracy \
             {constant_accuracy:.3}; single expert loss {:.4} accuracy {:.3}; dense (8 \
             hidden, 74 numbers) loss {:.4} accuracy {:.3}",
            single.loss, single.accuracy, dense.loss, dense.accuracy
        );
        assert!(single.accuracy < 0.8, "seed {seed}: {}", single.accuracy);
        for (name, top_k, renormalize) in mixtures {
            let graph = moe_task::mixture(EXPERTS, top_k, renormalize);
            let (measured, held_back) = train_and_measure(graph, seed);
            let weights = measured.weights.as_ref().unwrap();
            let routes = routing(&held_back, weights);
            let line = |place: usize| -> Vec<f64> {
                weights[place * EXPERTS..(place + 1) * EXPERTS]
                    .iter()
                    .map(|weight| f64::from(*weight))
                    .collect()
            };
            let recomputed = accuracy_with(&measured.parameters, &held_back, line);
            let overall: Vec<f64> = (0..EXPERTS)
                .map(|expert| routes.iter().map(|kind| kind[expert]).sum::<f64>() / KINDS as f64)
                .collect();
            let without_routing =
                accuracy_with(&measured.parameters, &held_back, |_| overall.clone());
            let mut least_variation = f64::INFINITY;
            for one in 0..KINDS {
                for other in one + 1..KINDS {
                    least_variation =
                        least_variation.min(total_variation(&routes[one], &routes[other]));
                }
            }
            let shown: Vec<String> = routes.iter().map(|kind| format!("{kind:.3?}")).collect();
            println!(
                "seed {seed}: mixture {name} loss {:.4} accuracy {:.3} (recomputed {:.3}, with \
                 the same mean weights for all {:.3}); mean weights per kind {}, least total \
                 variation between kinds {:.3}",
                measured.loss,
                measured.accuracy,
                recomputed,
                without_routing,
                shown.join(" "),
                least_variation
            );
            let label = format!("seed {seed}, mixture {name}");
            assert!(
                measured.accuracy >= 0.9,
                "{label}: accuracy {}",
                measured.accuracy
            );
            assert!(
                measured.accuracy >= single.accuracy + 0.1,
                "{label}: {} against a single expert's {}",
                measured.accuracy,
                single.accuracy
            );
            assert!(
                f64::from(measured.loss) < constant_loss,
                "{label}: loss {}",
                measured.loss
            );
            assert!(
                measured.loss < single.loss,
                "{label}: loss {}",
                measured.loss
            );
            assert!(least_variation >= 0.2, "{label}: {routes:?}");
            // Rounding of f32 against f64 may turn an answer whose two scores nearly tie.
            assert!(
                (recomputed - measured.accuracy).abs() <= 0.005,
                "{label}: {recomputed}"
            );
            assert!(without_routing < 0.8, "{label}: {without_routing}");
        }
    }
}

#[test]
fn a_router_that_keeps_one_expert_and_renormalizes_does_not_learn() {
    // The one kept weight is always exactly 1, so the router's matrix gets no gradient:
    // plain gradient descent without weight decay leaves it as it started, while the
    // experts learn.
    let training = moe_task::examples(4, "train", TRAIN);
    let run = |renormalize: bool| {
        let mut setup = moe_task::setup(moe_task::mixture(EXPERTS, 1, renormalize), 4, 20, RATE);
        setup.optimizer = block_use("std.sgd", &[("weight_decay", ParamValue::Float(0.0))]);
        let mut session = setup.cpu();
        let before = parameters_of(session.as_ref());
        for step in 0..20 {
            session.train_step(&step_batch(&training, step)).unwrap();
        }
        (before, parameters_of(session.as_ref()))
    };
    let (before, after) = run(true);
    assert_eq!(before["router/weight"], after["router/weight"]);
    let moved = (1..=EXPERTS)
        .filter(|expert| {
            let name = format!("expert{expert}/weight");
            before[&name] != after[&name]
        })
        .count();
    assert!(moved > 0, "no expert learned");

    // Without renormalize the same router learns.
    let (before, after) = run(false);
    assert_ne!(before["router/weight"], after["router/weight"]);
}
