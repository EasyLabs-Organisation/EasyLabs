//! The reference of a script: sound scripts pass with it, the report says what it shows,
//! and a function `reference` of the author gets plain numbers only.

mod common;

use common::*;
use easylabs_api::{
    Basis, BlockKind, CheckCase, HostTensor, Layer, Loss, Metric, PREDICTION, ParamKind, ParamSpec,
    Schedule, SchedulePoint, TARGET, ValueCheck,
};
use easylabs_ir::{DType, Dim, ParamValue, TensorType};
use easylabs_script::{ScriptLimits, compile, examples};
use std::collections::BTreeMap;

fn float(name: &str, default: f64) -> ParamSpec {
    ParamSpec::optional(
        name,
        ParamKind::Float,
        ParamValue::Float(default),
        "A number.",
    )
}

fn whole(name: &str, default: i64) -> ParamSpec {
    ParamSpec::optional(name, ParamKind::Int, ParamValue::Int(default), "A count.")
}

/// A loss or metric in one line, on prediction and target of shape `[batch, 4]`.
fn line(kind: BlockKind, body: &str) -> String {
    let name = if kind == BlockKind::Loss {
        "loss"
    } else {
        "measure"
    };
    format!("fn {name}(prediction, target) {{\n    {body}\n}}")
}

fn passes(name: &str, block: &easylabs_api::Block, expected: ValueCheck) {
    match check(block) {
        Ok(report) => assert_eq!(report.values, expected, "{name}"),
        Err(error) => panic!("{name}: {} {error}", error.code()),
    }
}

/// Sound losses and metrics of the kind researchers write: everything that could make a
/// reference refuse for no reason is in here.
#[test]
fn sound_losses_and_metrics_pass() {
    let bodies = [
        "mean(square(prediction - target))",
        "mean(abs(prediction - target))",
        "sum(square(prediction - target)) / sum(ones_like(target))",
        // Right for every x, although the logarithm of a negative number is computed and
        // thrown away.
        "mean(choose(greater(prediction, 0.0), log(abs(prediction) + 1.0), 0.0))",
        "mean(choose(greater(prediction, 0.5), log(prediction), 0.0))",
        // A choice at a kink, where both sides agree.
        "let d = prediction - target; mean(choose(greater(d, 0.0), d, -d))",
        "let d = abs(prediction - target); \
         mean(choose(greater(d, 1.0), d - 0.5, 0.5 * square(d)))",
        // A logistic loss in its two usual forms.
        "mean(maximum(prediction, 0.0) - prediction * target + log(1.0 + exp(-abs(prediction))))",
        "mean(log(cosh_of(prediction - target)))",
        // Softmax and a divergence.
        "let p = softmax(prediction, -1); \
         sum(p * (log_softmax(prediction, -1) - log_softmax(target, -1)))",
        "1.0 - sum(prediction * target) / (norm(prediction) * norm(target) + 1.0e-8)",
        "mean(square(matmul(prediction, transpose(target, 0, 1))))",
        // Numbers read out of tensors.
        "let m = item(mean(prediction)); mean(square(prediction - m))",
        "let n = item(max(abs(target))); mean(square(prediction)) / (n + 1.0)",
        // Loops over rows and plain numbers.
        "let total = scalar(0.0); let rows = shape(prediction)[0]; \
         for i in 0..rows { \
         total += mean(square(slice(prediction, 0, i, 1) - slice(target, 0, i, 1))) * (0.5 ** i); } \
         total / rows",
        "let w = 0.0; for i in 1..=10 { w += 0.1 * i; } mean(square(prediction - target)) * w",
        "mean(sqrt(square(prediction - target) + 1.0e-6))",
        "mean(gelu(prediction) * sigmoid(target) + tanh(prediction))",
        "mean(layer_norm(prediction, ones([4]), zeros([4]), 1.0e-5) * target)",
        "let d = detach(target); mean(square(prediction - d)) + 0.0 * mean(d)",
    ];
    let helper = "\nfn cosh_of(x) { (exp(x) + exp(-x)) * 0.5 }";
    let mut refused = Vec::new();
    for body in bodies {
        for kind in [BlockKind::Loss, BlockKind::Metric] {
            let source = line(kind, body) + helper;
            let found = check(&block(
                "sound",
                kind,
                &source,
                Vec::new(),
                comparison_example(&[]),
            ));
            match found.map(|report| report.values) {
                Ok(ValueCheck::Recomputed) => {}
                Ok(other) => refused.push(format!("{kind} `{body}`: {other:?}")),
                Err(error) => refused.push(format!("{kind} `{body}`: {} {error}", error.code())),
            }
        }
    }
    assert!(refused.is_empty(), "{}", refused.join("\n\n"));
}

/// Counting metrics decide by comparisons; they pass wherever rounding cannot turn one.
#[test]
fn a_metric_that_counts_passes() {
    let classes = TensorType {
        dtype: DType::I64,
        shape: vec![named("batch")],
    };
    let accuracy = "fn accepts(prediction, target) { target.dtype == \"i64\" }

fn measure(prediction, target) {
    let chosen = reshape(argmax(prediction, -1), shape(target));
    mean(cast(equal(chosen, target), \"f32\"))
}

fn reference(prediction, target) {
    let right = 0;
    for row in 0..target.len() {
        let best = 0;
        for k in 1..prediction[row].len() {
            if prediction[row][k] > prediction[row][best] { best = k; }
        }
        if best == target[row] { right += 1; }
    }
    right.to_float() / target.len()
}";
    let example = example(
        &[
            (
                PREDICTION,
                input(floats(&[named("batch"), Dim::Fixed(4)]), -2.0, 2.0),
            ),
            (TARGET, input(classes, 0.0, 4.0)),
        ],
        &[],
    );
    passes(
        "accuracy",
        &block("accuracy", BlockKind::Metric, accuracy, Vec::new(), example),
        ValueCheck::Reference,
    );
    let close = line(
        BlockKind::Metric,
        "mean(cast(greater(0.5, abs(prediction - target)), \"f32\"))",
    );
    passes(
        "close",
        &block(
            "close",
            BlockKind::Metric,
            &close,
            Vec::new(),
            comparison_example(&[]),
        ),
        ValueCheck::Recomputed,
    );
}

#[test]
fn sound_schedules_pass() {
    let bodies = [
        "0.1",
        "0.1 * (1.0 - step.to_float() / total_steps)",
        // Steps by comparison: the bounds fall between two steps or right on one.
        "if step.to_float() / total_steps < 0.3 { 0.1 } else { 0.01 }",
        "0.1 * 0.5 ** min(floor(step.to_float() / 10.0), 20.0)",
        "0.1 * 0.999 ** min(step, 5000).to_float()",
        "0.1 / sqrt(step + 1.0)",
        // Falls to zero, where nothing but rounding is left of the rate.
        "0.05 * (1.0 + cos(PI() * step.to_float() / total_steps))",
        "let last = max(total_steps - 1, 1); 0.05 * (1.0 + cos(PI() * step.to_float() / last))",
        "let last = max(total_steps - 1, 1); 0.1 * (1.0 - step.to_float() / last)",
        // One cycle, computed with a tensor and read back.
        "let x = step.to_float() / total_steps; item(scalar(0.1) * exp(-3.0 * scalar(x)))",
    ];
    let mut refused = Vec::new();
    for body in bodies {
        let source = format!("fn learning_rate(step, total_steps) {{\n    {body}\n}}");
        let block = block(
            "rate",
            BlockKind::Schedule,
            &source,
            Vec::new(),
            schedule_example(&[]),
        );
        match check(&block).map(|report| report.values) {
            Ok(ValueCheck::Recomputed) => {}
            Ok(other) => refused.push(format!("`{body}`: {other:?}")),
            Err(error) => refused.push(format!("`{body}`: {} {error}", error.code())),
        }
    }
    assert!(refused.is_empty(), "{}", refused.join("\n\n"));
}

#[test]
fn the_example_scripts_are_held_to_themselves() {
    let huber = block(
        "huber",
        BlockKind::Loss,
        examples::HUBER,
        vec![float("delta", 1.0)],
        comparison_example(&[("delta", ParamValue::Float(0.5))]),
    );
    passes("huber", &huber, ValueCheck::Recomputed);
    let warmup = block(
        "warmup",
        BlockKind::Schedule,
        examples::WARMUP,
        vec![float("peak", 0.01), whole("warmup_steps", 3)],
        schedule_example(&[]),
    );
    passes("warmup", &warmup, ValueCheck::Recomputed);
}

const MEAN_SQUARED: &str = "
fn loss(prediction, target) { mean(square(prediction - target)) }

fn reference(prediction, target) {
    let total = 0.0;
    let count = 0;
    for row in 0..prediction.len() {
        for column in 0..prediction[row].len() {
            let difference = prediction[row][column] - target[row][column];
            total += difference * difference;
            count += 1;
        }
    }
    total / count
}";

const FALL: &str = "
fn learning_rate(step, total_steps) { 0.1 * (1.0 - step.to_float() / total_steps) }

fn reference(step, total_steps) { 0.1 * (total_steps - step) / total_steps }";

fn row(values: &[f32]) -> HostTensor {
    HostTensor::f32(vec![1, values.len()], values.to_vec()).expect("a tensor")
}

#[test]
fn a_reference_of_the_author_is_an_independent_one() {
    let loss = block(
        "own",
        BlockKind::Loss,
        MEAN_SQUARED,
        Vec::new(),
        comparison_example(&[]),
    );
    passes("the loss", &loss, ValueCheck::Reference);
    let schedule = block(
        "own",
        BlockKind::Schedule,
        FALL,
        Vec::new(),
        schedule_example(&[]),
    );
    passes("the schedule", &schedule, ValueCheck::Reference);
    assert!(compiled(MEAN_SQUARED, BlockKind::Loss).defines("reference", 2));

    let (prediction, target) = (row(&[1.0, 2.0]), row(&[0.0, 4.0]));
    let script = instance(MEAN_SQUARED, BlockKind::Loss);
    let expected = Loss::reference(&script, &prediction, &target)
        .unwrap()
        .unwrap();
    assert_eq!(expected.basis, Basis::Independent);
    assert_eq!(expected.values, [2.5]);
    assert!(expected.allowance[0] < 1.0e-5, "{expected:?}");
    let alone = MEAN_SQUARED.split("fn reference").next().unwrap();
    let script = instance(alone, BlockKind::Loss);
    let expected = Loss::reference(&script, &prediction, &target)
        .unwrap()
        .unwrap();
    assert_eq!(expected.basis, Basis::Recomputed);
    assert_eq!(expected.values, [2.5]);
}

/// Where the two disagree, the check hears the number of the author.
#[test]
fn a_reference_that_disagrees_gives_its_own_number() {
    let source = "fn measure(prediction, target) { mean(prediction) }
fn reference(prediction, target) { 7 }";
    let script = instance(source, BlockKind::Metric);
    let expected = Metric::reference(&script, &row(&[1.0]), &row(&[1.0]))
        .unwrap()
        .unwrap();
    assert_eq!(expected.values, [7.0]);
    assert!(expected.allowance[0] < 1.0e-4);
    let block = block(
        "seven",
        BlockKind::Metric,
        source,
        Vec::new(),
        comparison_example(&[]),
    );
    let error = check(&block).unwrap_err();
    assert_eq!(error.code(), "EL-API-310");
    assert!(error.to_string().contains('7'), "{error}");
}

/// The failure of `reference` with this body, on tensors of one row.
fn failure(body: &str) -> String {
    let source = format!(
        "fn measure(prediction, target) {{ mean(prediction) }}\n\
         fn reference(prediction, target) {{\n    {body}\n}}"
    );
    let script = instance(&source, BlockKind::Metric);
    match Metric::reference(&script, &row(&[1.0, 2.0]), &row(&[1.0, 3.0])).unwrap() {
        Ok(expected) => panic!("`{body}` gave {expected:?}"),
        Err(error) => error.to_string(),
    }
}

#[test]
fn a_reference_computes_with_plain_numbers_only_and_says_what_to_do_instead() {
    for (body, code) in [
        ("mean(prediction)", "EL-SCRIPT-005"),
        ("mean(square(prediction - target))", "EL-SCRIPT-005"),
        ("item(mean(tensor([1.0, 2.0])))", "EL-SCRIPT-021"),
    ] {
        let message = failure(body);
        assert!(message.contains(code), "`{body}`: {message}");
        assert!(message.contains("plain numbers"), "`{body}`: {message}");
        assert!(message.contains("line 3"), "`{body}`: {message}");
    }
    assert!(failure("0.0 / 0.0").contains("EL-SCRIPT-016"));
    assert!(failure("\"much\"").contains("EL-SCRIPT-009"));
    assert!(failure("prediction[0][9]").contains("EL-SCRIPT-017"));
}

#[test]
fn a_reference_with_another_number_of_inputs_is_refused_when_it_is_compiled() {
    for (source, kind, written) in [
        (
            "fn loss(p, t) { mean(p) }\nfn reference(p) { 1.0 }",
            BlockKind::Loss,
            "fn reference(prediction, target)",
        ),
        (
            "fn learning_rate(s, t) { 0.1 }\nfn reference(s) { 0.1 }",
            BlockKind::Schedule,
            "fn reference(step, total_steps)",
        ),
    ] {
        let error = refused(source, kind);
        assert_eq!(error.code(), "EL-SCRIPT-003");
        assert!(error.report().what.contains(written), "{error}");
    }
}

/// An example too large for the lists of the script language is named with the way out.
#[test]
fn a_tensor_too_large_for_lists_is_refused_with_a_hint() {
    let limits = ScriptLimits {
        max_array_length: 20,
        ..limits()
    };
    let script = compile(MEAN_SQUARED, BlockKind::Loss, &limits)
        .unwrap()
        .instance(&Default::default())
        .unwrap();
    let large = row(&[0.5; 24]);
    let error = Loss::reference(&script, &large, &large)
        .unwrap()
        .unwrap_err();
    let message = error.to_string();
    assert!(message.contains("EL-SCRIPT-012"), "{message}");
    assert!(message.contains("example"), "{message}");
    assert!(message.contains("max_array_length"), "{message}");
}

/// A script of another kind states no reference, as a formula of another kind does not.
#[test]
fn a_script_of_another_kind_states_no_reference() {
    let script = instance(MEAN_SQUARED, BlockKind::Loss);
    assert!(Metric::reference(&script, &row(&[1.0]), &row(&[1.0])).is_none());
    let at = SchedulePoint {
        step: 0,
        total_steps: 1,
    };
    assert!(Schedule::reference(&script, &at).is_none());
    assert!(Layer::reference(&script, &BTreeMap::new(), &BTreeMap::new()).is_none());
}

fn layer(body: &str) -> easylabs_api::Block {
    let source = format!(
        "fn infer(inputs) {{ #{{ out: inputs.x }} }}\n\
         fn forward(inputs, params) {{\n    #{{ out: {body} }}\n}}"
    );
    let case: CheckCase = example(
        &[(
            "x",
            input(floats(&[named("batch"), Dim::Fixed(4)]), -1.0, 1.0),
        )],
        &[],
    );
    let mut block = block("layer", BlockKind::Layer, &source, Vec::new(), case);
    block.spec.inputs = vec![easylabs_api::InputSpec::wired("x", "The values.")];
    block.spec.outputs = vec![easylabs_api::OutputSpec::new("out", "The new values.")];
    block
}

/// A layer is held to itself computed again as well; one that draws random numbers has no
/// single right result and is only held to being consistent, as before.
#[test]
fn a_layer_is_held_to_itself_unless_it_draws_random_numbers() {
    passes(
        "tanh",
        &layer("tanh(inputs.x) * 2.0 - 1.0"),
        ValueCheck::Recomputed,
    );
    passes(
        "noise",
        &layer("inputs.x + random_normal(shape(inputs.x), 0.0, 0.1)"),
        ValueCheck::ConsistentOnly,
    );
    let error = check(&layer("(inputs.x + 1.0e8) - 1.0e8")).unwrap_err();
    assert_eq!(error.code(), "EL-API-310", "{error}");
    assert!(error.to_string().contains("EL-SCRIPT-027"), "{error}");
}

/// The same tensors give the same reference, bit for bit: the script is computed again with
/// numbers moved at random, from a seed that depends on the tensors only.
#[test]
fn a_reference_repeats_bit_for_bit() {
    let source = line(
        BlockKind::Loss,
        "let w = 0.0; for i in 1..=10 { w += 0.1 * i; } \
         let m = item(mean(prediction)); mean(square(prediction - m)) * w",
    );
    let (prediction, target) = (row(&[0.3, 0.7, -1.2]), row(&[0.1, 0.2, 0.3]));
    let once = || {
        let script = instance(&source, BlockKind::Loss);
        Loss::reference(&script, &prediction, &target)
            .unwrap()
            .unwrap()
    };
    let first = once();
    assert_eq!(first, once());
    assert!(first.allowance[0] > 0.0);
}

/// The code of a script without comments and without white space at the ends of lines.
fn code_of(source: &str) -> Vec<&str> {
    source
        .lines()
        .map(|line| line.split("//").next().unwrap_or_default().trim_end())
        .filter(|line| !line.is_empty())
        .collect()
}

#[test]
fn the_commented_examples_hold_the_same_code_and_pass_with_their_reference() {
    for example in examples::COMMENTED {
        let kind = example.kind;
        assert_eq!(code_of(example.en), code_of(example.de), "{kind}");
        let (params, case) = match kind {
            BlockKind::Loss => (Vec::new(), comparison_example(&[])),
            BlockKind::Metric => (vec![float("tolerance", 0.75)], comparison_example(&[])),
            _ => (vec![float("peak", 0.01)], schedule_example(&[])),
        };
        for source in [example.en, example.de] {
            let block = block("commented", kind, source, params.clone(), case.clone());
            passes(&format!("{kind}"), &block, ValueCheck::Reference);
        }
    }
}
