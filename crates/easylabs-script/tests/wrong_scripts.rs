//! Wrong losses, metrics and schedules written as scripts, and what finds them.
//!
//! Three groups, which together say what the check of a script shows:
//!
//! 1. Scripts whose number is not what their own text says, because rounding or the range
//!    of `f32` decides it. The script computed again finds them; its author writes nothing.
//! 2. Scripts that compute something else than their author means, such as a sum where the
//!    mean belongs. Computed again they agree with themselves, so the check accepts them
//!    and says so ([`ValueCheck::Recomputed`]); a function `reference` finds them.
//! 3. Scripts no check can find: the same mistake in both functions, and a mistake the
//!    example never reaches.

mod common;

use common::*;
use easylabs_api::{BlockKind, CheckCase, CheckError, ValueCheck};
use easylabs_ir::{DType, Dim, TensorType};

/// The example of a script of `kind`: prediction and target of shape `[batch, 4]`, or a run
/// of 10 steps.
fn usual_example(kind: BlockKind) -> CheckCase {
    if kind == BlockKind::Schedule {
        schedule_example(&[])
    } else {
        comparison_example(&[])
    }
}

/// Scores of shape `[batch, 4]` and one class per row, where class 0 stands for padding;
/// classes are drawn from `lowest` up to 3.
fn classes_example(lowest: f32) -> CheckCase {
    let classes = TensorType {
        dtype: DType::I64,
        shape: vec![named("batch")],
    };
    example(
        &[
            (
                easylabs_api::PREDICTION,
                input(floats(&[named("batch"), Dim::Fixed(4)]), -2.0, 2.0),
            ),
            (easylabs_api::TARGET, input(classes, lowest, 4.0)),
        ],
        &[],
    )
}

fn outcome(source: &str, kind: BlockKind, example: CheckCase) -> Result<ValueCheck, CheckError> {
    check(&block("wrong", kind, source, Vec::new(), example)).map(|report| report.values)
}

/// The refusal of a script the check has to refuse.
fn refusal(source: &str, kind: BlockKind, example: CheckCase) -> (String, String) {
    match outcome(source, kind, example) {
        Ok(values) => panic!("accepted as {values:?}, but wrong:\n{source}"),
        Err(error) => (error.code().to_owned(), error.to_string()),
    }
}

// Group 1: found by computing the script again.

/// A script whose own text its number does not follow: its name, kind, source, the codes of
/// the refusal and what the message has to say.
type Slip = (
    &'static str,
    BlockKind,
    &'static str,
    &'static str,
    &'static [&'static str],
);

const SLIPS: &[Slip] = &[
    (
        "a large number is added and taken away again: the prediction is lost",
        BlockKind::Metric,
        "fn measure(prediction, target) {\n    mean((prediction + 1.0e8) - 1.0e8)\n}",
        "EL-API-310",
        &["EL-SCRIPT-027", "line 2", "digits", "subtract first"],
    ),
    (
        "a small difference is lost in a loss",
        BlockKind::Loss,
        "fn loss(prediction, target) {\n    \
         let offset = square(1.0e6 + prediction - target);\n    \
         mean(offset - 1.0e12)\n}",
        "EL-API-310",
        &["EL-SCRIPT-027", "digits"],
    ),
    (
        "a step in between is infinite, and `tanh` hides it",
        BlockKind::Metric,
        "fn measure(prediction, target) {\n    mean(tanh(exp(prediction + 100.0)))\n}",
        "EL-API-310",
        &["EL-SCRIPT-027", "line 2, column 15", "infinite", "3.4e38"],
    ),
    (
        "the sigmoid of a logarithm that passed the largest number",
        BlockKind::Loss,
        "fn loss(prediction, target) {\n    \
         mean(sigmoid(log(exp(prediction + 100.0)) - 100.0))\n}",
        "EL-API-310",
        &["EL-SCRIPT-027", "infinite"],
    ),
    (
        "a step in between falls below the smallest number",
        BlockKind::Metric,
        "fn measure(prediction, target) {\n    mean(sqrt(exp(prediction - 110.0)))\n}",
        "EL-API-310",
        &["EL-SCRIPT-027", "smallest"],
    ),
    (
        "rounding decides a comparison",
        BlockKind::Metric,
        "fn measure(prediction, target) {\n    \
         let same = prediction / 3.0 * 3.0;\n    \
         mean(cast(greater(same, prediction), \"f32\"))\n}",
        "EL-API-310",
        &["EL-SCRIPT-027", "comparison"],
    ),
    (
        "a plain number of the script is lost next to a large one",
        BlockKind::Loss,
        "fn loss(prediction, target) {\n    \
         let weight = (1.0e16 + 1.0) - 1.0e16;\n    \
         mean(square(prediction - target)) * weight + mean(abs(prediction))\n}",
        "EL-API-310",
        &["EL-SCRIPT-027", "plain numbers"],
    ),
    (
        "the difference of two numbers read with `item` is all rounding",
        BlockKind::Metric,
        "fn measure(prediction, target) {\n    \
         let high = item(mean(prediction + 1.0e6));\n    \
         let low = item(mean(prediction));\n    \
         scalar(high - 1.0e6 - low) + 0.001 * mean(target)\n}",
        "EL-API-310",
        &["EL-SCRIPT-027", "item"],
    ),
    (
        "random numbers in a metric",
        BlockKind::Metric,
        "fn measure(prediction, target) {\n    \
         let noise = random_normal(shape(prediction), 0.0, 1.0);\n    \
         mean(prediction + noise)\n}",
        "EL-API-310",
        &["EL-SCRIPT-028", "line 2", "random"],
    ),
    (
        "a rate that is lost next to a large number",
        BlockKind::Schedule,
        "fn learning_rate(step, total_steps) {\n    (1.0e16 + 0.5) - 1.0e16 + 0.0 * step\n}",
        "EL-API-310",
        &["EL-SCRIPT-027", "learning rate"],
    ),
    (
        "a negative rate",
        BlockKind::Schedule,
        "fn learning_rate(step, total_steps) {\n    0.1 * (step - total_steps)\n}",
        "EL-API-312",
        &["below 0"],
    ),
    (
        "a rate that breaks at a step the example does not reach",
        BlockKind::Schedule,
        "fn learning_rate(step, total_steps) {\n    \
         let distance = (step - 20).to_float();\n    \
         1.0 / (distance * distance)\n}",
        "EL-API-307",
        &["EL-SCRIPT-016"],
    ),
];

#[test]
fn a_script_whose_number_is_not_what_it_says_is_found_without_a_reference_of_its_own() {
    let mut wrong = Vec::new();
    for (name, kind, source, code, words) in SLIPS {
        let found = outcome(source, *kind, usual_example(*kind));
        let missing: Vec<&str> = match &found {
            Ok(_) => vec!["a refusal"],
            Err(error) if error.code() != *code => vec![*code],
            Err(error) => {
                let message = error.to_string();
                words
                    .iter()
                    .copied()
                    .filter(|word| !message.contains(word))
                    .collect()
            }
        };
        if !missing.is_empty() {
            let found = found.map_err(|error| format!("{} {error}", error.code()));
            wrong.push(format!("{name}: {missing:?} missing in {found:#?}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n\n"));
}

// Group 2: found by the function `reference` of the author.

/// A script that computes something else than its author means: its name, kind, the wrong
/// function, and `reference`, which says what is meant.
type Mistake = (&'static str, BlockKind, &'static str, &'static str);

const SQUARED_BY_HAND: &str = "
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

const FALL_BY_HAND: &str = "
fn reference(step, total_steps) {
    0.1 * (total_steps - step).to_float() / total_steps.to_float()
}";

const MISTAKES: &[Mistake] = &[
    (
        "the wrong sign: the distance grows the loss downwards",
        BlockKind::Loss,
        "fn loss(prediction, target) { -mean(square(prediction - target)) }",
        SQUARED_BY_HAND,
    ),
    (
        "the wrong sign inside: the sum instead of the difference",
        BlockKind::Loss,
        "fn loss(prediction, target) { mean(square(prediction + target)) }",
        SQUARED_BY_HAND,
    ),
    (
        "the sum where the mean belongs",
        BlockKind::Loss,
        "fn loss(prediction, target) { sum(square(prediction - target)) }",
        SQUARED_BY_HAND,
    ),
    (
        "the mean over the rows only, summed over the columns",
        BlockKind::Metric,
        "fn measure(prediction, target) { sum(mean(square(prediction - target), 0)) }",
        SQUARED_BY_HAND,
    ),
    (
        "off by a fixed factor",
        BlockKind::Metric,
        "fn measure(prediction, target) { 2.0 * mean(square(prediction - target)) }",
        SQUARED_BY_HAND,
    ),
    (
        "off by a part in a thousand",
        BlockKind::Metric,
        "fn measure(prediction, target) { 1.001 * mean(square(prediction - target)) }",
        SQUARED_BY_HAND,
    ),
    (
        "the distance instead of its square",
        BlockKind::Loss,
        "fn loss(prediction, target) { mean(abs(prediction - target)) }",
        SQUARED_BY_HAND,
    ),
    (
        "a rate that rises instead of falling",
        BlockKind::Schedule,
        "fn learning_rate(step, total_steps) { \
         0.1 * (step + 1).to_float() / total_steps.to_float() }",
        FALL_BY_HAND,
    ),
    (
        "a rate counted from 1 instead of 0",
        BlockKind::Schedule,
        "fn learning_rate(step, total_steps) { \
         0.1 * (1.0 - (step + 1).to_float() / total_steps.to_float()) }",
        FALL_BY_HAND,
    ),
    (
        "a jump at the last step",
        BlockKind::Schedule,
        "fn learning_rate(step, total_steps) { \
         if step + 1 == total_steps { return 0.1; } \
         0.1 * (total_steps - step).to_float() / total_steps.to_float() }",
        FALL_BY_HAND,
    ),
];

#[test]
fn a_script_that_computes_something_else_than_meant_is_found_by_its_reference() {
    let mut wrong = Vec::new();
    for (name, kind, source, reference) in MISTAKES {
        // Without `reference` nothing says what is meant: the report must not claim more
        // than that the script computes what it says.
        let alone = outcome(source, *kind, usual_example(*kind));
        if !matches!(alone, Ok(ValueCheck::Recomputed)) {
            wrong.push(format!("{name}, alone: {alone:?}"));
        }
        let held = outcome(
            &format!("{source}\n{reference}"),
            *kind,
            usual_example(*kind),
        );
        match held {
            Err(error) if error.code() == "EL-API-310" => {}
            other => wrong.push(format!("{name}, with its reference: {other:?}")),
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n\n"));
}

const MASKED: &str = "
fn accepts(prediction, target) { target.dtype == \"i64\" }

fn loss(prediction, target) {
    let rows = shape(target);
    let scores = log_softmax(prediction, -1);
    let chosen = reshape(gather(scores, -1, reshape(target, [rows[0], 1])), rows);
    let counts = cast(greater(cast(target, \"f32\"), 0.5), \"f32\");
    -sum(chosen * counts) / maximum(sum(counts), 1.0)
}";

const UNMASKED: &str = "
fn accepts(prediction, target) { target.dtype == \"i64\" }

fn loss(prediction, target) {
    let rows = shape(target);
    let scores = log_softmax(prediction, -1);
    let chosen = reshape(gather(scores, -1, reshape(target, [rows[0], 1])), rows);
    -mean(chosen)
}";

const MASKED_BY_HAND: &str = "
fn reference(prediction, target) {
    let total = 0.0;
    let count = 0;
    for row in 0..target.len() {
        let label = target[row];
        if label == 0 { continue; }  // padding does not count
        let sum = 0.0;
        for score in prediction[row] { sum += exp(score); }
        total += log(sum) - prediction[row][label];
        count += 1;
    }
    if count == 0 { return 0.0; }
    total / count
}";

#[test]
fn a_forgotten_mask_is_found_by_the_reference_if_the_example_holds_padding() {
    let masked = format!("{MASKED}{MASKED_BY_HAND}");
    let unmasked = format!("{UNMASKED}{MASKED_BY_HAND}");
    let checked = |source: &str, lowest| {
        outcome(source, BlockKind::Loss, classes_example(lowest))
            .map_err(|error| format!("{} {error}", error.code()))
    };
    assert_eq!(checked(&masked, 0.0), Ok(ValueCheck::Reference));
    assert_eq!(checked(UNMASKED, 0.0), Ok(ValueCheck::Recomputed));
    let found = checked(&unmasked, 0.0).expect_err("the mask is forgotten");
    assert!(found.starts_with("EL-API-310"), "{found}");
    // Group 3: an example without padding never reaches the mistake.
    assert_eq!(checked(&unmasked, 1.0), Ok(ValueCheck::Reference));
}

// Group 3: found by nothing.

#[test]
fn the_same_mistake_in_both_functions_is_not_found() {
    let source = "
fn loss(prediction, target) { mean(square(prediction + target)) }

fn reference(prediction, target) {
    let total = 0.0;
    let count = 0;
    for row in 0..prediction.len() {
        for column in 0..prediction[row].len() {
            let difference = prediction[row][column] + target[row][column];
            total += difference * difference;
            count += 1;
        }
    }
    total / count
}";
    let found = outcome(source, BlockKind::Loss, usual_example(BlockKind::Loss));
    assert_eq!(found.ok(), Some(ValueCheck::Reference));
}

// What the rules on being consistent find, in a script as in any other block.

#[test]
fn a_script_that_depends_on_earlier_calls_is_found() {
    let metric = "fn measure(prediction, target) {
    let calls = state(\"calls\");
    if calls == () { calls = scalar(0.0); }
    calls += 1.0;
    set_state(\"calls\", calls);
    mean(prediction) + calls
}";
    let schedule = "fn learning_rate(step, total_steps) {
    let calls = state(\"calls\");
    if calls == () { calls = scalar(0.0); }
    calls += 1.0;
    set_state(\"calls\", calls);
    item(calls)
}";
    for (source, kind) in [(metric, BlockKind::Metric), (schedule, BlockKind::Schedule)] {
        let (code, message) = refusal(source, kind, usual_example(kind));
        assert!(
            ["EL-API-305", "EL-API-310"].contains(&code.as_str()),
            "{code} {message}"
        );
    }
}

/// A schedule may refuse a length of run it cannot serve, but not in the middle of one it
/// began, and not the run of its example and its longer variants (10, 11 and 21 steps).
#[test]
fn a_script_that_gives_up_where_it_has_to_serve_is_found() {
    for condition in ["step == 40", "total_steps == 21"] {
        let source = format!(
            "fn learning_rate(step, total_steps) {{\n    \
             if {condition} {{ throw \"no rate here\"; }}\n    \
             0.1\n}}"
        );
        let (_, message) = refusal(
            &source,
            BlockKind::Schedule,
            usual_example(BlockKind::Schedule),
        );
        assert!(message.contains("no rate here"), "{condition}: {message}");
    }
}
