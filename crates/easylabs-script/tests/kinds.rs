//! A script of every kind becomes a block that passes the acceptance check.

mod common;

use common::*;
use easylabs_api::{
    BlockError, BlockKind, Evaluation, GradientCheck, InputSpec, Loss, Metric, Ops, Optimizer,
    OutputSpec, ParamKind, ParamSpec, ParamStep, Params, RefOps, Registry, Source, StepInfo,
    TensorHandle, ValueCheck,
};
use easylabs_ir::{BlockId, BlockUse, Dim, ParamValue};
use easylabs_script::examples;
use std::collections::BTreeMap;

const MEAN_SQUARED: &str = "
fn loss(prediction, target) {
    mean(square(prediction - target))
}";

const MEAN_DISTANCE: &str = "
fn measure(prediction, target) {
    mean(abs(prediction - target))
}";

const PLAIN_STEP_ALL: &str = "
fn step_all(params, lr) {
    let result = [];
    for p in params {
        result.push(p.value - p.gradient * lr);
    }
    result
}";

const SECOND_LOOK: &str = "
fn step(param, grad, lr) {
    param - grad * lr
}

fn step_all(params, lr) {
    let moved = [];
    for p in params {
        moved.push(p.value - p.gradient * lr);
    }
    let again = reevaluate(moved);
    let result = [];
    for i in 0..moved.len() {
        result.push(moved[i] - again.gradients[i] * (lr * 0.5));
    }
    result
}";

const GREEDY: &str = "
fn sample(logits) {
    let positions = shape(logits);
    positions.pop();
    reshape(argmax(logits, -1), positions)
}";

const NOISY: &str = "
fn sample(logits) {
    let positions = shape(logits);
    positions.pop();
    let noise = random_normal(shape(logits), 0.0, setting(\"temperature\"));
    reshape(argmax(logits + noise, -1), positions)
}";

const SCALE_LAYER: &str = "
fn infer(inputs) {
    #{ out: inputs.x }
}

fn params(inputs) {
    let width = inputs.x.shape[-1];
    [
        #{ name: \"factor\", shape: [width], init: \"constant\", value: 1.0, group: \"gain\" },
        #{ name: \"shift\", shape: [width], init: \"uniform\", bound: 0.1, group: \"bias\" },
    ]
}

fn forward(inputs, params) {
    let y = inputs.x * params.factor + params.shift;
    if !training() {
        y = detach(y);
    }
    #{ out: tanh(y) }
}";

fn float(name: &str, default: f64, summary: &str) -> ParamSpec {
    ParamSpec::optional(name, ParamKind::Float, ParamValue::Float(default), summary)
}

fn all_blocks() -> Vec<easylabs_api::Block> {
    let layer_example = example(
        &[(
            "x",
            input(floats(&[named("batch"), Dim::Fixed(4)]), -1.0, 1.0),
        )],
        &[],
    );
    let layer = {
        let mut block = block(
            "scale",
            BlockKind::Layer,
            SCALE_LAYER,
            Vec::new(),
            layer_example,
        );
        block.spec.inputs = vec![InputSpec::wired("x", "The values.")];
        block.spec.outputs = vec![OutputSpec::new("out", "The scaled values.")];
        block
    };
    vec![
        block(
            "mse",
            BlockKind::Loss,
            MEAN_SQUARED,
            Vec::new(),
            comparison_example(&[]),
        ),
        block(
            "huber",
            BlockKind::Loss,
            examples::HUBER,
            vec![float("delta", 1.0, "Where the loss turns linear.")],
            comparison_example(&[("delta", ParamValue::Float(0.5))]),
        ),
        block(
            "distance",
            BlockKind::Metric,
            MEAN_DISTANCE,
            Vec::new(),
            comparison_example(&[]),
        ),
        block(
            "momentum",
            BlockKind::Optimizer,
            examples::MOMENTUM,
            vec![float("momentum", 0.9, "How much velocity is kept.")],
            optimizer_example(&[]),
        ),
        block(
            "plain",
            BlockKind::Optimizer,
            PLAIN_STEP_ALL,
            Vec::new(),
            optimizer_example(&[]),
        ),
        block(
            "second_look",
            BlockKind::Optimizer,
            SECOND_LOOK,
            Vec::new(),
            optimizer_example(&[]),
        ),
        block(
            "warmup",
            BlockKind::Schedule,
            examples::WARMUP,
            vec![
                float("peak", 0.01, "The highest learning rate."),
                ParamSpec::optional(
                    "warmup_steps",
                    ParamKind::Int,
                    ParamValue::Int(3),
                    "The steps of the rise.",
                ),
            ],
            schedule_example(&[]),
        ),
        block(
            "greedy",
            BlockKind::Sampler,
            GREEDY,
            Vec::new(),
            sampler_example(),
        ),
        block(
            "noisy",
            BlockKind::Sampler,
            NOISY,
            vec![float("temperature", 1.0, "The spread of the noise.")],
            sampler_example(),
        ),
        layer,
    ]
}

/// Every kind passes, and the report says what its values were held to: a loss, a metric, a
/// schedule and a layer to the script computed again, because none of these scripts states a
/// reference of its own; an optimizer and a sampler only to the rules of their kinds.
#[test]
fn a_script_of_every_kind_passes_the_acceptance_check() {
    for block in all_blocks() {
        let report = check(&block).unwrap_or_else(|error| {
            panic!(
                "{} fails the check: {} {error}",
                block.spec.id,
                error.code()
            )
        });
        assert_eq!(report.kind, block.spec.kind);
        if block.spec.kind == BlockKind::Layer || block.spec.kind == BlockKind::Loss {
            assert!(
                matches!(report.gradient, GradientCheck::NotRun { .. }),
                "{}: {:?}",
                block.spec.id,
                report.gradient
            );
        }
        let held_to = match block.spec.kind {
            BlockKind::Optimizer | BlockKind::Sampler => ValueCheck::ConsistentOnly,
            _ => ValueCheck::Recomputed,
        };
        assert_eq!(report.values, held_to, "{}", block.spec.id);
        assert!(!report.is_verified(), "{}", block.spec.id);
    }
}

#[test]
fn script_blocks_register_with_their_source() {
    let mut registry = Registry::new();
    for block in all_blocks() {
        assert!(matches!(block.spec.source, Source::Script(_)));
        registry.register(block).expect("the block registers");
    }
    let use_of = |id: &str, params: &[(&str, ParamValue)]| BlockUse {
        id: BlockId::new(id),
        params: params
            .iter()
            .map(|(name, value)| ((*name).to_owned(), value.clone()))
            .collect(),
    };
    let mut loss = registry
        .loss(&use_of(
            "script.huber",
            &[("delta", ParamValue::Float(2.0))],
        ))
        .expect("the loss is built");
    let mut ops = RefOps::new(0);
    let prediction = tensor(&mut ops, &[2], &[0.0, 0.0]);
    let target = tensor(&mut ops, &[2], &[1.0, 3.0]);
    let value = loss
        .loss(&mut ops, prediction, target)
        .expect("the loss runs");
    // delta 2: 0.5 * 1^2 = 0.5 and 2 * (3 - 1) = 4, mean 2.25.
    assert_eq!(read(&mut ops, value), [2.25]);
    assert!(registry.metric(&use_of("script.distance", &[])).is_ok());
    assert!(registry.loss(&use_of("script.distance", &[])).is_err());
}

#[test]
fn the_registry_refuses_a_script_described_as_another_kind() {
    let script = compiled(MEAN_SQUARED, BlockKind::Loss);
    let spec =
        easylabs_api::BlockSpec::native("script.wrong", BlockKind::Metric, "Wrong", "Wrong.");
    let block = script
        .into_block(spec, comparison_example(&[]))
        .expect("the block is made");
    let error = Registry::new().register(block).unwrap_err();
    assert_eq!(error.code(), "EL-API-203");
}

#[test]
fn an_instance_refuses_to_be_used_as_another_kind() {
    let mut script = instance(MEAN_SQUARED, BlockKind::Loss);
    let mut ops = RefOps::new(0);
    let x = tensor(&mut ops, &[1], &[1.0]);
    let error = script.measure(&mut ops, x, x).unwrap_err();
    assert!(error.to_string().contains("EL-SCRIPT-020"), "{error}");
    assert_eq!(
        script.last_error().map(|error| error.code()),
        Some("EL-SCRIPT-020")
    );
    let data_step = refused(MEAN_SQUARED, BlockKind::DataStep);
    assert_eq!(data_step.code(), "EL-SCRIPT-020");
}

#[test]
fn a_missing_function_is_named_with_its_inputs() {
    let error = refused("fn loss(prediction) { prediction }", BlockKind::Loss);
    assert_eq!(error.code(), "EL-SCRIPT-003");
    assert!(
        error.report().what.contains("has 1 inputs"),
        "{}",
        error.report()
    );
    assert!(error.report().hint.contains("fn loss(prediction, target)"));
    let optimizer = refused("fn stp(param, grad, lr) { param }", BlockKind::Optimizer);
    assert_eq!(optimizer.code(), "EL-SCRIPT-003");
    assert!(optimizer.report().hint.contains("step_all"));
}

#[test]
fn an_optimizer_with_step_all_evaluates_the_loss_again() {
    let mut script = instance(SECOND_LOOK, BlockKind::Optimizer);
    assert!(compiled(SECOND_LOOK, BlockKind::Optimizer).defines("step_all", 2));
    let mut ops = RefOps::new(0);
    let value = tensor(&mut ops, &[2], &[1.0, -2.0]);
    let gradient = tensor(&mut ops, &[2], &[0.5, 0.5]);
    let params = [ParamStep {
        name: "layer/weight",
        group: easylabs_api::ParamGroup::Weight,
        value,
        gradient,
    }];
    let mut calls = 0;
    let mut reevaluate =
        |ops: &mut dyn Ops, at: &[TensorHandle]| -> Result<Evaluation, BlockError> {
            calls += 1;
            Ok(Evaluation {
                loss: ops.scalar(0.0)?,
                gradients: at.to_vec(),
            })
        };
    let info = StepInfo {
        step: 0,
        learning_rate: 0.5,
    };
    let renewed = script
        .step_all(&mut ops, &params, &info, &mut reevaluate)
        .expect("the step runs");
    assert_eq!(calls, 1);
    // moved = value - 0.5 * gradient = [0.75, -2.25]; result = moved - moved * 0.25.
    assert_eq!(read(&mut ops, renewed[0]), [0.5625, -1.6875]);
}

#[test]
fn a_loss_checks_the_types_it_is_given() {
    let accepting = "
fn accepts(prediction, target) {
    if prediction.shape == target.shape { true } else { \"prediction and target need the same shape\" }
}
fn loss(prediction, target) { mean(square(prediction - target)) }";
    let script = instance(accepting, BlockKind::Loss);
    let four = floats(&[named("batch"), Dim::Fixed(4)]);
    let one = floats(&[named("batch"), Dim::Fixed(1)]);
    assert_eq!(Loss::accepts(&script, &four, &four), Ok(()));
    let refused = Loss::accepts(&script, &four, &one).unwrap_err();
    assert_eq!(
        refused,
        BlockError::Invalid {
            reason: "prediction and target need the same shape".to_owned()
        }
    );
    let default = instance(MEAN_SQUARED, BlockKind::Loss);
    assert_eq!(Loss::accepts(&default, &four, &one), Ok(()));
    let three = floats(&[named("batch"), Dim::Fixed(3)]);
    assert!(Loss::accepts(&default, &four, &three).is_err());
}

#[test]
fn settings_reach_the_script_and_a_missing_one_is_named() {
    let spec = easylabs_api::BlockSpec {
        params: vec![float("delta", 1.0, "Where the loss turns linear.")],
        ..easylabs_api::BlockSpec::native("script.huber", BlockKind::Loss, "Huber", "Huber.")
    };
    let params: Params = spec
        .resolve_params(&BTreeMap::new())
        .expect("the defaults apply");
    let script = compiled(examples::HUBER, BlockKind::Loss);
    let mut huber = script.instance(&params).expect("the instance starts");
    let mut ops = RefOps::new(0);
    let prediction = tensor(&mut ops, &[1], &[0.0]);
    let target = tensor(&mut ops, &[1], &[3.0]);
    let value = huber
        .loss(&mut ops, prediction, target)
        .expect("the loss runs");
    assert_eq!(read(&mut ops, value), [2.5]);

    let mut without = script
        .instance(&Params::default())
        .expect("the instance starts");
    assert!(without.loss(&mut ops, prediction, target).is_err());
    let error = without.last_error().expect("the error is kept");
    assert_eq!(error.code(), "EL-SCRIPT-005");
    assert!(
        error.report().what.contains("no setting `delta`"),
        "{}",
        error.report()
    );
    assert_eq!(error.report().line, Some(7));
}
