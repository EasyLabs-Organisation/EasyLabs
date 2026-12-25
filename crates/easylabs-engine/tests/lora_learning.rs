//! A low-rank adapter learns a related task on its own: a small network is trained on a
//! first task, an adapter then fits it to a second task that differs from the first by a
//! change of rank one, and on examples neither training saw
//!
//! - the second task is solved much better than before the adapter,
//! - not a bit of the network has changed,
//! - without the adapter the network answers the first task exactly as before.
//!
//! The data are made here: points drawn evenly from `[-1, 1]^8`, and the class of a point is
//! the largest of four scores a teacher matrix gives it. The teacher of the second task is
//! the teacher of the first plus `u * v^T`.

mod common;

use common::{
    bits,
    features::{self, uniform},
    lora::{model_part, same_names, source, spec},
};
use easylabs_api::Session;
use easylabs_ir::ParamValue;

const INPUTS: usize = 8;
const HIDDEN: usize = 32;
const CLASSES: usize = 4;
/// Examples per step.
const BATCH: usize = 64;
/// Examples neither training sees, drawn from a generator of their own.
const HELD_OUT: usize = 2048;
const BASE_STEPS: u64 = 400;
const ADAPTER_STEPS: u64 = 300;

/// The two teachers of a seed, `[INPUTS, CLASSES]` each.
struct Teachers {
    first: Vec<f32>,
    second: Vec<f32>,
}

impl Teachers {
    fn new(seed: u64) -> Self {
        let first = uniform(seed, "teacher", INPUTS * CLASSES);
        let u = uniform(seed, "u", INPUTS);
        let v = uniform(seed, "v", CLASSES);
        let mut second = first.clone();
        for i in 0..INPUTS {
            for c in 0..CLASSES {
                second[i * CLASSES + c] += 1.5 * u[i] * v[c];
            }
        }
        Self { first, second }
    }

    /// The classes `teacher` gives the points `points`.
    fn classes(teacher: &[f32], points: &[f32]) -> Vec<i64> {
        points
            .chunks(INPUTS)
            .map(|point| {
                let score = |c: usize| -> f64 {
                    (0..INPUTS)
                        .map(|i| f64::from(point[i]) * f64::from(teacher[i * CLASSES + c]))
                        .sum()
                };
                (0..CLASSES)
                    .max_by(|a, b| score(*a).total_cmp(&score(*b)))
                    .unwrap() as i64
            })
            .collect()
    }
}

/// The share of right answers and the mean cross entropy of the scores `scores` for the
/// classes `classes`.
fn judged(scores: &[f32], classes: &[i64]) -> (f64, f64) {
    let mut right = 0;
    let mut loss = 0.0;
    for (row, class) in scores.chunks(CLASSES).zip(classes) {
        let row: Vec<f64> = row.iter().map(|score| f64::from(*score)).collect();
        let best = (0..CLASSES)
            .max_by(|a, b| row[*a].total_cmp(&row[*b]))
            .unwrap();
        right += usize::from(best as i64 == *class);
        let largest = row.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        let sum: f64 = row.iter().map(|score| (score - largest).exp()).sum();
        loss += largest + sum.ln() - row[*class as usize];
    }
    let count = classes.len() as f64;
    (right as f64 / count, loss / count)
}

/// A session of the network, trained with AdamW at the constant learning rate `rate` for
/// `steps` steps.
fn session(seed: u64, steps: u64, rate: f64) -> Box<dyn Session> {
    let graph = features::graph(&[
        (
            "l1",
            "std.linear",
            &[("width", ParamValue::Int(HIDDEN as i64))],
        ),
        ("act", "std.gelu", &[]),
        (
            "l2",
            "std.linear",
            &[("width", ParamValue::Int(CLASSES as i64))],
        ),
    ]);
    let mut setup = features::setup(graph, INPUTS).with_adamw();
    setup.schedule = common::block_use("std.constant", &[("lr", ParamValue::Float(rate))]);
    setup.total_steps = steps;
    setup.seed = seed;
    setup.cpu()
}

/// Trains `session` on `steps` batches of fresh points of the stream `stream`, with the
/// classes of `teacher`.
fn train_on(session: &mut dyn Session, seed: u64, stream: &str, teacher: &[f32], steps: u64) {
    for step in 0..steps {
        let points = uniform(seed, &format!("{stream}-{step}"), BATCH * INPUTS);
        let classes = Teachers::classes(teacher, &points);
        let batch = features::batch(BATCH, &points, Some(&classes));
        session.train_step(&batch).unwrap();
    }
}

#[test]
fn an_adapter_learns_a_related_task_and_leaves_the_network_as_it_was() {
    for seed in [1_u64, 2, 3] {
        let teachers = Teachers::new(seed);
        let held_out = uniform(seed, "held-out", HELD_OUT * INPUTS);
        let first_classes = Teachers::classes(&teachers.first, &held_out);
        let second_classes = Teachers::classes(&teachers.second, &held_out);
        // How often the two teachers agree: what the network trained on the first task can
        // get right of the second.
        let agree = first_classes
            .iter()
            .zip(&second_classes)
            .filter(|(first, second)| first == second)
            .count() as f64
            / HELD_OUT as f64;

        let mut base = session(seed, BASE_STEPS, 0.01);
        train_on(base.as_mut(), seed, "first", &teachers.first, BASE_STEPS);
        let base_scores = features::scores(base.as_mut(), HELD_OUT, &held_out);
        let (first_right, first_loss) = judged(&base_scores, &first_classes);
        let (before_right, before_loss) = judged(&base_scores, &second_classes);
        let network = common::parameters_of(base.as_ref());

        let mut adapted = session(seed, ADAPTER_STEPS, 0.01);
        adapted
            .load_weights(&mut source(&network), &same_names(network.keys()))
            .unwrap();
        adapted
            .adapt(&spec(2, 4.0, &["l1/weight", "l2/weight"]))
            .unwrap();
        let count = adapted.parameter_count().unwrap();
        train_on(
            adapted.as_mut(),
            seed,
            "second",
            &teachers.second,
            ADAPTER_STEPS,
        );
        let adapted_scores = features::scores(adapted.as_mut(), HELD_OUT, &held_out);
        let (after_right, after_loss) = judged(&adapted_scores, &second_classes);
        eprintln!(
            "seed {seed}: teachers agree on {agree:.3}; network on task 1: right {first_right:.3}, \
             loss {first_loss:.3}; on task 2 before the adapter: right {before_right:.3}, loss \
             {before_loss:.3}; after: right {after_right:.3}, loss {after_loss:.3}; adapter \
             trains {} of {} numbers",
            count.trainable,
            count.total()
        );

        // The network has learned the first task, and the tasks differ enough to matter.
        assert!(first_right >= 0.9, "{first_right}");
        assert!(agree <= 0.8, "{agree}");
        // (a) Before the adapter the network gets right of the second task about what the
        // teachers agree on. The adapter closes at least three quarters of the gap between
        // that and a perfect answer, and cuts the loss to at most a quarter. A change of rank
        // one is within reach of an adapter of rank 2, so this is far from its limit: the
        // runs measured close more than 90 % of the gap and cut the loss to under 4 %.
        assert!(
            after_right >= before_right + 0.75 * (1.0 - before_right),
            "{before_right} -> {after_right}"
        );
        assert!(
            after_loss <= 0.25 * before_loss,
            "{before_loss} -> {after_loss}"
        );
        // 2 * (8 + 32) + 2 * (32 + 4) numbers train, of 420 + 152.
        assert_eq!((count.trainable, count.frozen), (152, 420));

        // (b) Not a bit of the network has changed.
        let now = model_part(&common::parameters_of(adapted.as_ref()));
        assert_eq!(now.len(), network.len());
        for (name, (_, values)) in &network {
            assert_eq!(bits(&now[name].1), bits(values), "{name}");
        }

        // (c) Without the adapter, the network answers the first task exactly as before.
        let mut without = session(seed, ADAPTER_STEPS, 0.01);
        without
            .load_weights(&mut source(&now), &same_names(now.keys()))
            .unwrap();
        let again = features::scores(without.as_mut(), HELD_OUT, &held_out);
        assert_eq!(bits(&again), bits(&base_scores));
        assert_eq!(judged(&again, &first_classes), (first_right, first_loss));
    }
}
