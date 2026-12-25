//! The example scripts compute what a Rust version of the same rule computes, and a script
//! repeats bit for bit with the same seed.

mod common;

use common::*;
use easylabs_api::{
    BlockKind, BlockSpec, Loss, Ops, Optimizer, ParamGroup, ParamKind, ParamSpec, ParamStep,
    Params, RefOps, Schedule, SchedulePoint, StepInfo,
};
use easylabs_ir::ParamValue;
use easylabs_script::examples;
use std::collections::BTreeMap;

/// The settings of one use of a block with these parameters.
fn settings(params: Vec<ParamSpec>, given: &[(&str, ParamValue)]) -> Params {
    let spec = BlockSpec {
        params,
        ..BlockSpec::native("script.example", BlockKind::Loss, "Example", "Example.")
    };
    let given: BTreeMap<String, ParamValue> = given
        .iter()
        .map(|(name, value)| ((*name).to_owned(), value.clone()))
        .collect();
    spec.resolve_params(&given).expect("the settings are valid")
}

fn float(name: &str) -> ParamSpec {
    ParamSpec::required(name, ParamKind::Float, "A number.")
}

#[test]
fn the_momentum_script_matches_its_rust_version() {
    let params = settings(
        vec![float("momentum")],
        &[("momentum", ParamValue::Float(0.9))],
    );
    let mut script = compiled(examples::MOMENTUM, BlockKind::Optimizer)
        .instance(&params)
        .expect("the instance starts");
    let mut ops = RefOps::new(0);
    let names = ["first/weight", "second/weight"];
    let mut values = [vec![1.0_f32, -2.0, 0.5], vec![0.25_f32, 0.0, -1.5]];
    let gradients = [
        [vec![0.5_f32, 0.25, -1.0], vec![1.0_f32, -0.5, 0.125]],
        [vec![-0.75_f32, 0.5, 0.5], vec![0.0_f32, 2.0, -0.25]],
        [vec![0.1_f32, 0.2, 0.3], vec![-0.3_f32, -0.2, -0.1]],
    ];
    let mut velocities = [vec![0.0_f32; 3], vec![0.0_f32; 3]];
    let learning_rate = 0.1_f32;
    let mut handles = [
        tensor(&mut ops, &[3], &values[0]),
        tensor(&mut ops, &[3], &values[1]),
    ];
    for (step, step_gradients) in gradients.iter().enumerate() {
        let info = StepInfo {
            step: step as u64,
            learning_rate,
        };
        for index in 0..2 {
            let gradient = tensor(&mut ops, &[3], &step_gradients[index]);
            let param = ParamStep {
                name: names[index],
                group: ParamGroup::Weight,
                value: handles[index],
                gradient,
            };
            handles[index] = script.step(&mut ops, &param, &info).expect("the step runs");
            for ((value, velocity), gradient) in values[index]
                .iter_mut()
                .zip(velocities[index].iter_mut())
                .zip(&step_gradients[index])
            {
                *velocity = *velocity * 0.9 + gradient;
                *value -= *velocity * learning_rate;
            }
            assert_eq!(read(&mut ops, handles[index]), values[index], "step {step}");
        }
    }
    let kept = ops
        .state("first/weight/velocity")
        .expect("the state is read");
    let kept = kept.expect("the velocity of the first tensor is kept under its name");
    assert_eq!(read(&mut ops, kept), velocities[0]);
}

#[test]
fn the_huber_script_matches_its_rust_version() {
    let params = settings(vec![float("delta")], &[("delta", ParamValue::Float(1.5))]);
    let mut script = compiled(examples::HUBER, BlockKind::Loss)
        .instance(&params)
        .expect("the instance starts");
    let mut ops = RefOps::new(0);
    let prediction = [0.0_f32, 1.0, -2.0, 4.0, 0.5, -0.25];
    let target = [0.5_f32, 3.0, 1.0, 4.0, -1.0, 0.0];
    let delta = 1.5_f32;
    let expected = prediction
        .iter()
        .zip(&target)
        .map(|(p, t)| {
            let distance = (p - t).abs();
            if distance > delta {
                (distance - 0.5 * delta) * delta
            } else {
                0.5 * distance * distance
            }
        })
        .sum::<f32>()
        / prediction.len() as f32;
    let p = tensor(&mut ops, &[2, 3], &prediction);
    let t = tensor(&mut ops, &[2, 3], &target);
    let loss = script.loss(&mut ops, p, t).expect("the loss runs");
    assert!(ops.shape(loss).expect("a shape").is_empty());
    let found = read(&mut ops, loss)[0];
    assert!(
        (found - expected).abs() <= 1e-6 * expected.abs(),
        "{found} != {expected}"
    );
}

#[test]
fn the_warmup_script_matches_its_rust_version() {
    let params = settings(
        vec![
            float("peak"),
            ParamSpec::required("warmup_steps", ParamKind::Int, "Steps."),
        ],
        &[
            ("peak", ParamValue::Float(0.02)),
            ("warmup_steps", ParamValue::Int(4)),
        ],
    );
    let mut script = compiled(examples::WARMUP, BlockKind::Schedule)
        .instance(&params)
        .expect("the instance starts");
    let mut ops = RefOps::new(0);
    let total_steps = 12_u64;
    let rust = |step: u64| -> f32 {
        let (peak, warmup) = (0.02_f64, 4_u64);
        if step < warmup {
            return (peak * (step + 1) as f64 / warmup as f64) as f32;
        }
        let progress = (step - warmup) as f64 / (total_steps - warmup) as f64;
        (peak * 0.5 * (1.0 + (std::f64::consts::PI * progress).cos())) as f32
    };
    let mut rates = Vec::new();
    for step in 0..total_steps {
        let at = SchedulePoint { step, total_steps };
        let rate = script
            .learning_rate(&mut ops, &at)
            .expect("the rate is computed");
        assert_eq!(rate, rust(step), "step {step}");
        rates.push(rate);
    }
    assert_eq!(rates[3], 0.02);
    assert!(rates.windows(2).skip(4).all(|pair| pair[1] <= pair[0]));
}

#[test]
fn the_same_seed_gives_the_same_bits() {
    let source = "fn loss(prediction, target) {\n    \
                  let noise = random_normal(shape(prediction), 0.0, 1.0);\n    \
                  mean(square(prediction + noise - target))\n}";
    let run = |seed: u64| -> u32 {
        let mut script = instance(source, BlockKind::Loss);
        let mut ops = RefOps::new(seed);
        let p = tensor(&mut ops, &[4, 4], &[0.5; 16]);
        let t = tensor(&mut ops, &[4, 4], &[-0.5; 16]);
        let loss = script.loss(&mut ops, p, t).expect("the loss runs");
        read(&mut ops, loss)[0].to_bits()
    };
    assert_eq!(run(7), run(7));
    assert_ne!(run(7), run(8));
}

#[test]
fn an_optimizer_repeats_bit_for_bit() {
    let params = settings(
        vec![float("momentum")],
        &[("momentum", ParamValue::Float(0.5))],
    );
    let run = || -> Vec<u32> {
        let mut script = compiled(examples::MOMENTUM, BlockKind::Optimizer)
            .instance(&params)
            .expect("the instance starts");
        let mut ops = RefOps::new(3);
        let mut value = tensor(&mut ops, &[4], &[1.0, 2.0, 3.0, 4.0]);
        for step in 0..5 {
            let gradient = ops
                .random(
                    easylabs_api::Distribution::Normal {
                        mean: 0.0,
                        deviation: 1.0,
                    },
                    &[4],
                )
                .expect("random gradients");
            let param = ParamStep {
                name: "w",
                group: ParamGroup::Weight,
                value,
                gradient,
            };
            let info = StepInfo {
                step,
                learning_rate: 0.1,
            };
            value = script.step(&mut ops, &param, &info).expect("the step runs");
        }
        read(&mut ops, value)
            .iter()
            .map(|value| value.to_bits())
            .collect()
    };
    assert_eq!(run(), run());
}
