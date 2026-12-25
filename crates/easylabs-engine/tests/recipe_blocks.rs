//! The blocks of a recipe: the optimizers and schedules compute what their descriptions
//! say, and every standard block refuses parameters that make no sense when it is built.

mod common;

use common::values;
use easylabs_api::{
    BlockKind, Ops, OpsError, ParamGroup, ParamStep, SchedulePoint, StepInfo, TensorHandle,
};
use easylabs_engine::{BurnEngine, standard_registry};
use easylabs_ir::{BlockId, DeviceChoice, ParamValue};
use std::collections::BTreeMap;

fn cpu_ops(seed: u64) -> Result<Box<dyn Ops>, OpsError> {
    BurnEngine::new().ops(DeviceChoice::Cpu, seed)
}

fn close(found: &[f32], expected: &[f32]) {
    assert_eq!(
        found.len(),
        expected.len(),
        "{found:?} against {expected:?}"
    );
    for (one, other) in found.iter().zip(expected) {
        assert!((one - other).abs() < 1e-5, "{found:?} against {expected:?}");
    }
}

/// One optimizer step on the tensor `[1, -2]` with the gradient `[0.5, -0.25]`.
fn optimizer_steps(
    id: &str,
    params: &[(&str, ParamValue)],
    group: ParamGroup,
    steps: u64,
) -> Vec<f32> {
    let registry = standard_registry().unwrap();
    let mut ops = cpu_ops(0).unwrap();
    let ops = ops.as_mut();
    let mut optimizer = registry.optimizer(&common::block_use(id, params)).unwrap();
    let mut value: TensorHandle = ops.tensor_f32(&[2], &[1.0, -2.0]).unwrap();
    for step in 0..steps {
        let gradient = ops.tensor_f32(&[2], &[0.5, -0.25]).unwrap();
        let param = ParamStep {
            name: "l1/weight",
            group,
            value,
            gradient,
        };
        let info = StepInfo {
            step,
            learning_rate: 0.1,
        };
        value = optimizer.step(ops, &param, &info).unwrap();
    }
    ops.read(value).unwrap()
}

#[test]
fn sgd_steps_against_the_gradient() {
    close(
        &optimizer_steps("std.sgd", &[], ParamGroup::Weight, 1),
        &[0.95, -1.975],
    );
    // With momentum the second step is 1.9 times the first: velocity = 0.9 * g + g.
    let momentum = [("momentum", ParamValue::Float(0.9))];
    close(
        &optimizer_steps("std.sgd", &momentum, ParamGroup::Weight, 2),
        &[1.0 - 0.05 - 0.095, -2.0 + 0.025 + 0.0475],
    );
    // Weight decay adds a pull towards 0 to the gradient of weights, not of biases.
    let decay = [("weight_decay", ParamValue::Float(0.5))];
    close(
        &optimizer_steps("std.sgd", &decay, ParamGroup::Weight, 1),
        &[1.0 - 0.1 * (0.5 + 0.5), -2.0 - 0.1 * (-0.25 - 1.0)],
    );
    close(
        &optimizer_steps("std.sgd", &decay, ParamGroup::Bias, 1),
        &[0.95, -1.975],
    );
}

#[test]
fn adamw_takes_steps_of_the_size_of_the_learning_rate() {
    // The first step of Adam moves every element by the learning rate against the sign of
    // its gradient, whatever the size of the gradient.
    let plain = [("weight_decay", ParamValue::Float(0.0))];
    close(
        &optimizer_steps("std.adamw", &plain, ParamGroup::Weight, 1),
        &[0.9, -1.9],
    );
    // With a gradient that stays the same, so does every later step.
    close(
        &optimizer_steps("std.adamw", &plain, ParamGroup::Weight, 3),
        &[0.7, -1.7],
    );
    // Decoupled weight decay shrinks weights by rate times decay times value on top.
    let decay = [("weight_decay", ParamValue::Float(0.5))];
    close(
        &optimizer_steps("std.adamw", &decay, ParamGroup::Weight, 1),
        &[0.9 - 0.05, -1.9 + 0.1],
    );
    close(
        &optimizer_steps("std.adamw", &decay, ParamGroup::Gain, 1),
        &[0.9, -1.9],
    );
}

#[test]
fn the_schedules_give_the_stated_learning_rates() {
    let registry = standard_registry().unwrap();
    let mut ops = cpu_ops(0).unwrap();
    let rates = |id: &str, params: &[(&str, ParamValue)], total_steps: u64| -> Vec<f32> {
        let mut ops = cpu_ops(0).unwrap();
        let mut schedule = registry.schedule(&common::block_use(id, params)).unwrap();
        (0..total_steps)
            .map(|step| {
                let at = SchedulePoint { step, total_steps };
                schedule.learning_rate(ops.as_mut(), &at).unwrap()
            })
            .collect()
    };
    let lr = ("lr", ParamValue::Float(0.4));
    assert_eq!(
        rates("std.constant", std::slice::from_ref(&lr), 3),
        [0.4, 0.4, 0.4]
    );

    let plain = rates("std.cosine", std::slice::from_ref(&lr), 5);
    close(&plain, &[0.4, 0.341_421_36, 0.2, 0.058_578_64, 0.0]);

    let floor = ("floor", ParamValue::Float(0.1));
    let warmup = ("warmup", ParamValue::Int(2));
    let shaped = rates(
        "std.cosine",
        &[lr.clone(), warmup.clone(), floor.clone()],
        5,
    );
    // The last step of the warm-up and the first after it both take the full rate.
    close(&shaped, &[0.2, 0.4, 0.4, 0.25, 0.1]);
    // The case: a single step after the warm-up is the last one and takes
    // the floor; the peak at the end of the warm-up starts the fall.
    close(
        &rates("std.cosine", &[lr.clone(), warmup, floor], 3),
        &[0.2, 0.4, 0.1],
    );

    // A run of a single step without a warm-up takes the full rate.
    assert_eq!(rates("std.cosine", std::slice::from_ref(&lr), 1), [0.4]);
    // A warm-up that does not end before the last step leaves no step to fall in: the
    // first step is refused, and the error names the parameter.
    for (warmup, total_steps) in [(10, 3), (3, 3), (1, 1)] {
        let warmup = ("warmup", ParamValue::Int(warmup));
        let used = common::block_use("std.cosine", &[lr.clone(), warmup]);
        let mut schedule = registry.schedule(&used).unwrap();
        let at = SchedulePoint {
            step: 0,
            total_steps,
        };
        let error = schedule.learning_rate(ops.as_mut(), &at).unwrap_err();
        assert_eq!(error.code(), "EL-API-101", "{error}");
        let message = error.to_string();
        assert!(message.contains("the parameter \"warmup\""), "{message}");
    }
    // A step beyond the stated end keeps the last rate.
    let mut schedule = registry
        .schedule(&common::block_use(
            "std.cosine",
            &[("lr", ParamValue::Float(0.4))],
        ))
        .unwrap();
    let beyond = SchedulePoint {
        step: 9,
        total_steps: 5,
    };
    assert_eq!(schedule.learning_rate(ops.as_mut(), &beyond).unwrap(), 0.0);
}

/// A block, parameter values it cannot be built with, and the parameter the error names.
type Refused<'a> = (&'a str, &'a [(&'a str, ParamValue)], &'a str);

#[test]
fn parameters_that_make_no_sense_are_refused_when_a_block_is_built() {
    let registry = standard_registry().unwrap();
    let refused: [Refused<'_>; 15] = [
        ("std.linear", &[("width", ParamValue::Int(0))], "width"),
        (
            "std.embedding",
            &[
                ("vocab", ParamValue::Int(-1)),
                ("width", ParamValue::Int(2)),
            ],
            "vocab",
        ),
        ("std.attention", &[("heads", ParamValue::Int(0))], "heads"),
        ("std.ffn", &[("ratio", ParamValue::Int(0))], "ratio"),
        (
            "std.layernorm",
            &[("epsilon", ParamValue::Float(0.0))],
            "epsilon",
        ),
        (
            "std.rmsnorm",
            &[("epsilon", ParamValue::Float(-1.0))],
            "epsilon",
        ),
        (
            "std.sgd",
            &[("momentum", ParamValue::Float(1.0))],
            "momentum",
        ),
        ("std.adamw", &[("beta2", ParamValue::Float(1.5))], "beta2"),
        // Just below 1, but 1 as the 32-bit number a step computes with.
        (
            "std.adamw",
            &[("beta1", ParamValue::Float(0.999_999_999))],
            "beta1",
        ),
        (
            "std.adamw",
            &[("weight_decay", ParamValue::Float(0.999_999_999))],
            "weight_decay",
        ),
        (
            "std.sgd",
            &[("momentum", ParamValue::Float(0.999_999_999))],
            "momentum",
        ),
        (
            "std.adamw",
            &[("epsilon", ParamValue::Float(0.0))],
            "epsilon",
        ),
        ("std.constant", &[("lr", ParamValue::Float(-0.1))], "lr"),
        (
            "std.cosine",
            &[
                ("lr", ParamValue::Float(0.1)),
                ("warmup", ParamValue::Int(-1)),
            ],
            "warmup",
        ),
        (
            "std.cosine",
            &[
                ("lr", ParamValue::Float(0.1)),
                ("floor", ParamValue::Float(0.2)),
            ],
            "floor",
        ),
    ];
    for (id, params, named) in refused {
        let block = registry.get(&BlockId::new(id)).unwrap();
        let given: BTreeMap<String, ParamValue> = values(params);
        let error = match block.spec.kind {
            BlockKind::Layer => block.build_layer(&given).err(),
            BlockKind::Optimizer => block.build_optimizer(&given).err(),
            _ => block.build_schedule(&given).err(),
        }
        .unwrap_or_else(|| panic!("{id} was built with {params:?}"));
        assert_eq!(error.code(), "EL-API-216", "{id}: {error}");
        let expected = format!("the parameter \"{named}\"");
        assert!(error.to_string().contains(&expected), "{id}: {error}");
    }
}
