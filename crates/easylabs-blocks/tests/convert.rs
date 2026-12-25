//! The one-way bridge from a formula to a script: the script computes the same values.

mod common;

use common::*;
use easylabs_api::{
    BlockKind, Forward, Layer, Loss, Metric, Ops, Params, RefOps, Registry, Schedule,
    SchedulePoint, TARGET, Tensors,
};
use easylabs_blocks::{OriginKind, SourceLanguage, Trust, convert_to_script, formula_to_script};
use easylabs_ir::{BlockId, DType, ParamValue};
use std::collections::BTreeMap;

const VALUES: [f32; 12] = [
    -2.5, -1.75, -1.0, -0.5, -0.125, 0.0, 0.25, 0.5, 1.0, 1.5, 2.0, 2.4,
];
const OTHER: [f32; 12] = [
    0.5, -0.25, 1.0, 2.0, -2.0, 0.75, 0.0, -1.5, 1.25, 0.125, -0.75, 2.25,
];

fn params_of(pairs: &[(&str, f64)]) -> Params {
    let spec_params: Vec<_> = pairs
        .iter()
        .map(|(name, _)| {
            easylabs_api::ParamSpec::required(name, easylabs_api::ParamKind::Float, "x")
        })
        .collect();
    let spec = easylabs_api::BlockSpec {
        params: spec_params,
        ..easylabs_api::BlockSpec::native("t.t", BlockKind::Loss, "t", "t")
    };
    let given: BTreeMap<String, ParamValue> = pairs
        .iter()
        .map(|(name, value)| ((*name).to_owned(), ParamValue::Float(*value)))
        .collect();
    spec.resolve_params(&given).expect("the parameters resolve")
}

fn script(formula: &str, kind: BlockKind) -> easylabs_script::ScriptBlock {
    let text = formula_to_script(formula, kind, &limits())
        .unwrap_or_else(|error| panic!("{formula}: {} {error}", error.code()));
    easylabs_script::compile(&text, kind, &script_limits())
        .unwrap_or_else(|error| panic!("{text}\n{} {}", error.code(), error.report()))
}

fn formula(formula: &str, kind: BlockKind) -> easylabs_formula::FormulaBlock {
    easylabs_formula::compile(formula, kind, &limits().formula).expect("the formula compiles")
}

fn bits(values: &[f32]) -> Vec<u32> {
    values.iter().map(|value| value.to_bits()).collect()
}

fn compare_layer(source: &str, params: &[(&str, f64)]) {
    let params = params_of(params);
    let mut by_formula = formula(source, BlockKind::Layer)
        .with_params(&params)
        .unwrap();
    let mut by_script = script(source, BlockKind::Layer).instance(&params).unwrap();
    let mut results = Vec::new();
    for layer in [
        &mut by_formula as &mut dyn Layer,
        &mut by_script as &mut dyn Layer,
    ] {
        let mut ops = RefOps::new(7);
        let x = ops.tensor_f32(&[3, 4], &VALUES).unwrap();
        let inputs = Tensors::one("x", x);
        let none = Tensors::default();
        let call = Forward {
            inputs: &inputs,
            params: &none,
            training: true,
        };
        let out = layer
            .forward(&mut ops, &call)
            .unwrap_or_else(|error| panic!("{source}: {error}"));
        let out = out.get("out").unwrap();
        assert_eq!(ops.shape(out).unwrap(), vec![3, 4], "{source}");
        results.push(ops.read(out).unwrap());
    }
    assert_eq!(
        bits(&results[0]),
        bits(&results[1]),
        "{source}: {results:?}"
    );
}

fn compare_loss(source: &str, params: &[(&str, f64)]) {
    let params = params_of(params);
    let mut by_formula = formula(source, BlockKind::Loss)
        .with_params(&params)
        .unwrap();
    let mut by_script = script(source, BlockKind::Loss).instance(&params).unwrap();
    let mut results = Vec::new();
    for loss in [
        &mut by_formula as &mut dyn Loss,
        &mut by_script as &mut dyn Loss,
    ] {
        let mut ops = RefOps::new(7);
        let prediction = ops.tensor_f32(&[3, 4], &VALUES).unwrap();
        let target = ops.tensor_f32(&[3, 4], &OTHER).unwrap();
        let value = loss.loss(&mut ops, prediction, target).unwrap();
        assert!(ops.shape(value).unwrap().is_empty(), "{source}");
        results.push(ops.read(value).unwrap());
    }
    assert_eq!(
        bits(&results[0]),
        bits(&results[1]),
        "{source}: {results:?}"
    );
}

fn compare_metric(source: &str) {
    let params = params_of(&[]);
    let mut by_formula = formula(source, BlockKind::Metric)
        .with_params(&params)
        .unwrap();
    let mut by_script = script(source, BlockKind::Metric).instance(&params).unwrap();
    let mut results = Vec::new();
    for metric in [
        &mut by_formula as &mut dyn Metric,
        &mut by_script as &mut dyn Metric,
    ] {
        let mut ops = RefOps::new(7);
        let prediction = ops.tensor_f32(&[3, 4], &VALUES).unwrap();
        let target = ops.tensor_f32(&[3, 4], &OTHER).unwrap();
        let value = metric.measure(&mut ops, prediction, target).unwrap();
        results.push(ops.read(value).unwrap());
    }
    assert_eq!(
        bits(&results[0]),
        bits(&results[1]),
        "{source}: {results:?}"
    );
}

fn compare_schedule(source: &str, params: &[(&str, f64)], total_steps: u64) {
    let params = params_of(params);
    let mut by_formula = formula(source, BlockKind::Schedule)
        .with_params(&params)
        .unwrap();
    let mut by_script = script(source, BlockKind::Schedule)
        .instance(&params)
        .unwrap();
    for step in 0..total_steps {
        let at = SchedulePoint { step, total_steps };
        let mut ops = RefOps::new(7);
        let a = by_formula.learning_rate(&mut ops, &at).unwrap();
        let b = by_script
            .learning_rate(&mut ops, &at)
            .unwrap_or_else(|error| panic!("{source}: {error}"));
        assert_eq!(
            a.to_bits(),
            b.to_bits(),
            "{source} at step {step}: {a} and {b}"
        );
    }
}

#[test]
fn layers_compute_the_same_values_as_formula_and_as_script() {
    compare_layer("relu(x)", &[]);
    compare_layer("x * 1.5e-8 + 3e-7 - x / 1e8", &[]);
    compare_layer(
        "param slope = 0.2  # The slope for negative inputs.\nrelu(x) - slope * relu(-x)",
        &[("slope", 0.3)],
    );
    compare_layer(
        "tanh(x) * sigmoid(x) + abs(x) / 3 - square(x) * 1.5e-1",
        &[],
    );
    compare_layer("exp(-square(x)) + sqrt(abs(x) + 1) - log(abs(x) + 2)", &[]);
    compare_layer(
        "min(x, 0.5) + max(x, -0.5) - min(1, 2) * max(-x, 2 - 3)",
        &[],
    );
    // A layer may fold numbers and parameters, but not its input across positions: such a
    // formula is refused by the formula language, and so by the converter.
    compare_layer(
        "param scale = 2\nx - mean(scale) + sum(scale * 3) / 12 + sum(1)",
        &[("scale", 0.5)],
    );
    for folds in ["mean(x)", "x - mean(x) + sum(x) / 12"] {
        let error = formula_to_script(folds, BlockKind::Layer, &limits()).unwrap_err();
        let easylabs_blocks::BlocksError::Formula { error: inner, .. } = &error else {
            panic!("{folds}: {error}");
        };
        assert_eq!(inner.code(), "EL-FORMULA-019", "{folds}: {error}");
    }
    compare_layer("-(x - 1) * -2 - -x", &[]);
    compare_layer("1 - 2 - 3 + x / 2 / 4", &[]);
    compare_layer(
        "x * (2 * (3 + 1e-3)) - relu(-sqrt(4) + x) + sigmoid(0.5) - tanh(1) * exp(0.25)",
        &[],
    );
}

#[test]
fn losses_and_metrics_compute_the_same_values_as_formula_and_as_script() {
    compare_loss("mean(square(pred - target))", &[]);
    compare_loss(
        "param delta = 1  # Where the square turns into a line.\nmean(min(square(pred - target) * 0.5, delta * (abs(pred - target) - 0.5 * delta)))",
        &[("delta", 0.75)],
    );
    compare_loss("sum(abs(pred)) / 12", &[]);
    compare_metric("mean(abs(pred - target))");
    compare_metric("max(mean(pred), 0)");
}

#[test]
fn schedules_compute_the_same_values_as_formula_and_as_script() {
    compare_schedule("lr", &[("lr", 0.01)], 5);
    compare_schedule("lr * 1e-7 + 2.5e-9", &[("lr", 0.01)], 2);
    compare_schedule("lr * (1 - step / total_steps)", &[("lr", 0.03)], 10);
    compare_schedule(
        "param warmup = 4\nlr * min(1, (step + 1) / warmup)",
        &[("lr", 0.1), ("warmup", 4.0)],
        8,
    );
    compare_schedule(
        "lr * (relu(1 - step / 5) + sigmoid(step - 3) * square(0.5) + tanh(1) - exp(-step) + sqrt(step + 1) / log(step + 2) + abs(-1) + max(step, 2) / 10)",
        &[("lr", 0.02)],
        9,
    );
}

/// The values of a layer for the input [`VALUES`].
fn layer_values(layer: &mut dyn Layer) -> Vec<f32> {
    let mut ops = RefOps::new(7);
    let x = ops.tensor_f32(&[3, 4], &VALUES).unwrap();
    let inputs = Tensors::one("x", x);
    let none = Tensors::default();
    let call = Forward {
        inputs: &inputs,
        params: &none,
        training: true,
    };
    let out = layer.forward(&mut ops, &call).unwrap();
    ops.read(out.get("out").unwrap()).unwrap()
}

/// `log` is the natural logarithm in a formula and in a script; the base-ten logarithm of
/// a script is `log10`. Comparing formula and script with each other would not notice if
/// both used base ten, so the values are compared with `ln` here: for a number, for a
/// number inside a tensor expression and for a tensor.
#[test]
fn log_stays_the_natural_logarithm_when_a_formula_becomes_a_script() {
    let close = |found: f32, expected: f32, what: &str| {
        assert!(
            (found - expected).abs() <= 1e-5 * expected.abs().max(1.0),
            "{what}: {found}, the natural logarithm gives {expected}"
        );
    };

    let source = "lr * log(step + 100)";
    let params = params_of(&[("lr", 1.0)]);
    let at = SchedulePoint {
        step: 0,
        total_steps: 1,
    };
    let mut by_formula = formula(source, BlockKind::Schedule)
        .with_params(&params)
        .unwrap();
    let mut by_script = script(source, BlockKind::Schedule)
        .instance(&params)
        .unwrap();
    let mut ops = RefOps::new(7);
    let expected = 100.0_f64.ln() as f32;
    close(
        by_formula.learning_rate(&mut ops, &at).unwrap(),
        expected,
        "the formula",
    );
    close(
        by_script.learning_rate(&mut ops, &at).unwrap(),
        expected,
        "the script",
    );

    let none = params_of(&[]);
    for (source, expected) in [
        ("x * log(100)", VALUES.map(|value| value * 100.0_f32.ln())),
        (
            "log(abs(x) + 2)",
            VALUES.map(|value| (value.abs() + 2.0).ln()),
        ),
    ] {
        let mut by_formula = formula(source, BlockKind::Layer)
            .with_params(&none)
            .unwrap();
        let mut by_script = script(source, BlockKind::Layer).instance(&none).unwrap();
        for (who, found) in [
            ("formula", layer_values(&mut by_formula)),
            ("script", layer_values(&mut by_script)),
        ] {
            for (found, expected) in found.into_iter().zip(expected) {
                close(found, expected, &format!("{source} as {who}"));
            }
        }
    }
}

/// Converts the formula loss `my.huber` of a new project into the script `my.huber_script`
/// and checks what the conversion wrote.
fn converted_huber() -> TempProject {
    let project = TempProject::new("convert");
    let mut loss = new_block(
        "my.huber",
        BlockKind::Loss,
        SourceLanguage::Formula,
        "param delta = 1  # Where the square turns into a line.\nmean(min(square(pred - target) * 0.5, delta * (abs(pred - target) - 0.5 * delta)))",
    );
    loss.example = Some(comparison_example());
    create(&project, &loss);
    let manifest = convert_to_script(
        &project.root,
        &BlockId::new("my.huber"),
        &BlockId::new("my.huber_script"),
        &limits(),
        &Registry::new(),
    )
    .expect("the formula is converted")
    .manifest;
    assert_eq!(manifest.source.language, SourceLanguage::Script);
    assert_eq!(manifest.params.len(), 1);
    assert_eq!(manifest.params[0].name, "delta");
    let origin = manifest.origin.expect("the script knows its formula");
    assert_eq!(origin.how, OriginKind::Converted);
    assert_eq!(origin.block, BlockId::new("my.huber"));
    let text = project.read("blocks/my.huber_script.rhai");
    assert!(text.contains("fn loss(pred, target)"), "{text}");
    assert!(text.contains("setting(\"delta\")"), "{text}");
    project
}

/// The converted loss passes its check: it is held to itself computed again with more
/// digits, as the formula was.
#[test]
fn the_converted_script_is_a_new_block_of_the_project_that_passes_its_check() {
    let project = converted_huber();
    let blocks = project.load(&Trust::Own);
    assert_eq!(blocks.blocks().len(), 2);
    for block in blocks.blocks() {
        assert!(
            matches!(
                block.state,
                easylabs_blocks::BlockState::GradientUnchecked { .. }
            ) || block.state.is_usable(),
            "{}: {:?}",
            block.id,
            block.state
        );
    }
    let formula_state = &blocks.get(&BlockId::new("my.huber")).unwrap().state;
    assert!(formula_state.is_usable(), "{formula_state:?}");
}

/// A loss that picks needs no example in its description: the formula knows that its target
/// holds numbers of answers. The script made from it states that example, and both pass.
#[test]
fn a_formula_that_picks_and_its_script_pass_their_check_without_a_stated_example() {
    let project = TempProject::new("convert-pick");
    let loss = new_block(
        "my.cross_entropy",
        BlockKind::Loss,
        SourceLanguage::Formula,
        "-mean(pick(log_softmax(pred), target))",
    );
    assert_eq!(loss.example, None);
    create(&project, &loss);
    let manifest = convert_to_script(
        &project.root,
        &BlockId::new("my.cross_entropy"),
        &BlockId::new("my.cross_entropy_script"),
        &limits(),
        &Registry::new(),
    )
    .expect("the formula is converted")
    .manifest;
    let example = manifest.example.expect("a script states its example");
    let case = example.to_case();
    let target = &case.inputs[TARGET];
    assert_eq!(target.tensor_type.dtype, DType::I64);
    assert_eq!((target.low, target.high), (0.0, 4.0));
    let blocks = project.load(&Trust::Own);
    assert_eq!(blocks.blocks().len(), 2);
    for block in blocks.blocks() {
        assert!(block.state.is_usable(), "{}: {:?}", block.id, block.state);
    }
}

#[test]
fn a_kind_without_a_formula_form_cannot_be_converted() {
    let error = formula_to_script("lr", BlockKind::Optimizer, &limits()).unwrap_err();
    assert_eq!(error.code(), "EL-BLOCKS-008");
}

/// Where the formula refuses, the script refuses at the same place: a divisor too close to
/// zero is named with the line and column of the division in the formula.
#[test]
fn a_divisor_of_zero_is_refused_by_the_formula_and_by_the_script_at_the_same_place() {
    let source = "lr / (8 - step)";
    let params = params_of(&[("lr", 0.1)]);
    let mut by_formula = formula(source, BlockKind::Schedule)
        .with_params(&params)
        .unwrap();
    let mut by_script = script(source, BlockKind::Schedule)
        .instance(&params)
        .unwrap();
    let at = SchedulePoint {
        step: 8,
        total_steps: 9,
    };
    let mut ops = RefOps::new(0);
    let formula_error = by_formula.learning_rate(&mut ops, &at).unwrap_err();
    assert_eq!(formula_error.code(), "EL-API-106");
    match formula_error {
        easylabs_api::BlockError::Source { line, column, .. } => {
            assert_eq!(
                (line, column),
                (Some(1), Some(4)),
                "the formula names the divisor"
            );
        }
        other => panic!("{other}"),
    }
    let script_error = by_script.learning_rate(&mut ops, &at).unwrap_err();
    match script_error {
        easylabs_api::BlockError::Source { message, .. } => {
            assert!(message.starts_with("EL-SCRIPT-017"), "{message}");
            assert!(
                message.contains("the formula at line 1, column 4: the divisor is ")
                    && message.contains("at least 0.000000001 away from zero"),
                "the script names the divisor of the formula: {message}"
            );
        }
        other => panic!("{other}"),
    }
}

#[test]
fn the_script_quotes_its_formula_and_reads_the_parameters_as_settings() {
    let source = "param slope = 0.2  # The slope for negative inputs.\nrelu(x) - slope * relu(-x)";
    let expected = r##"// Made once from a formula. Changes here do not flow back into the formula.
// The formula was:
//     param slope = 0.2  # The slope for negative inputs.
//     relu(x) - slope * relu(-x)
//
// Every part of the formula is one variable, computed in the order of the formula
// and refused where the formula refuses it, with its line and column.

fn infer(inputs) {
    let x = inputs.x;
    if x.dtype != "f32" {
        throw "the input x has to hold f32 values";
    }
    #{ out: x }
}

fn forward(inputs, params) {
    let x = inputs.x;
    let p0 = formula_parameter(setting("slope"), "slope");
    let v1 = relu(x);
    let v4 = -x;
    let v5 = relu(v4);
    let v6 = formula_single(p0, "line 2, column 17") * v5;
    let v7 = v1 - v6;
    #{ out: v7 }
}

// A part of the formula has to be a finite number of f32.
fn formula_number(value, at) {
    if is_nan(value) || sign(abs(value) - 3.4028235677973366e38) >= 0 {
        throw `the formula at ${at}: this part of the formula gives a value that is not a finite number`;
    }
    value
}

// A parameter is at most 1000000000 away from zero.
fn formula_parameter(value, name) {
    if !is_nan(value) && sign(abs(value) - 1000000000.0) > 0 {
        throw `the parameter "${name}" is ${value}, outside the range from -1000000000 to 1000000000 that this project allows`;
    }
    value
}

// A number that meets a tensor or leaves as the learning rate becomes an f32, which has to
// hold it exactly or round it to a normal number.
fn formula_single(value, at) {
    let value = formula_number(value, at);
    if sign(abs(value) - 1.1754942807573643e-38) < 0 {
        let units = abs(value) * 7.1362384635298e44;
        if sign(units - floor(units)) != 0 {
            throw `the formula at ${at}: this part of the formula gives a number too close to zero for an f32, which would lose digits or become 0`;
        }
    }
    value
}
"##;
    assert_eq!(
        formula_to_script(source, BlockKind::Layer, &limits()).unwrap(),
        expected
    );
}
