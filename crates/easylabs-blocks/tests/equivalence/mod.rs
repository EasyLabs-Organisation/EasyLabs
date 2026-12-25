//! A formula and the script made from it give the same numbers, and refuse the same
//! inputs at the same place of the formula.
//!
//! Every case runs twice, once as the formula and once as the converted script, with the
//! same tensor operations (the reference operations of `easylabs-api`). Equal means:
//!
//! - the same `f32` bits; two zeros of different sign and two values that are not a
//!   number count as equal, because neither form promises the sign of a zero or the
//!   payload of a `NaN` (`f64::min` and `f64::max` leave the sign of a zero open, and
//!   neither form ever divides by a zero, so the sign cannot reach a nonzero value);
//! - or the same fault: a divisor too close to zero, a part that is not a finite number,
//!   or a number too close to zero for the `f32` it becomes, or a part that falls below the
//!   smallest normal `f64`, at the same line and column of the formula; or the same
//!   parameter outside its range; or a step count beyond `SchedulePoint::MAX_COUNT`, which
//!   both refuse, or a step count the formula reads beyond 2^53, which `f64` does not hold
//!   exactly and both refuse as well (the formula may refuse earlier, when its block is
//!   built, and is then never asked about the step).
//!
//! An error that is none of these, on either side, makes the case fail with both messages.
//!
//! One case may differ, and only in one direction (the script refuses where the formula
//! gives something): before a `sum` or `mean` of a tensor the script host refuses one
//! whose partial sums could leave the range of `f32` (`EL-SCRIPT-022`), where the formula
//! computes it and goes on, to its result or to a fault at a later part.
#![allow(dead_code)]

use crate::common::*;
use easylabs_api::{
    BlockError, BlockKind, Forward, Layer, Loss, Metric, Ops, Params, RefOps, Schedule,
    SchedulePoint, Tensors,
};
use easylabs_blocks::formula_to_script;
use easylabs_ir::ParamValue;
use std::collections::BTreeMap;

/// What one call gave.
#[derive(Debug, Clone, PartialEq)]
enum Outcome {
    /// The values of the result.
    Values(Vec<f32>),
    /// A fault at a place of the formula.
    Fault { line: u32, column: u32, what: What },
    /// A parameter outside the range the project allows.
    Param(String),
    /// A step count beyond `SchedulePoint::MAX_COUNT`.
    StepTooLarge,
    /// A step count the formula reads beyond 2^53, which `f64` does not hold exactly.
    StepNotExact,
    /// Any other error, with its message.
    Other(String),
}

/// The kind of a fault at a place of the formula.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum What {
    Divisor,
    NotFinite,
    TooCloseToZero,
    Underflow,
}

const NOT_FINITE: &str = "this part of the formula gives a value that is not a finite number";
const TOO_CLOSE_TO_ZERO: &str =
    "this part of the formula gives a number too close to zero for an f32";
/// The end of the words of the formula for a number that is not 0 but becomes 0 as an
/// `f32`; the script says [`TOO_CLOSE_TO_ZERO`] for it, as for every number that loses
/// digits there.
const VANISHES: &str = "which is not 0 but becomes 0 as an f32";
/// The words of the formula, and of the script made from it, for a part that is not 0 but
/// falls below the smallest normal `f64`.
const UNDERFLOW: &str = "this part of the formula is not 0, but below the smallest normal f64";

/// The words of the formula for a step count beyond `SchedulePoint::MAX_COUNT`.
const FORMULA_STEP_TOO_LARGE: &str = "more than the largest step count a schedule is given";
/// The words of the script host for a step count beyond `SchedulePoint::MAX_COUNT`.
const SCRIPT_STEP_TOO_LARGE: &str = "more than the largest whole number of the script language";
/// The words of the formula, and of the script made from it, for a step count the formula
/// reads beyond 2^53.
const STEP_NOT_EXACT: &str = "the largest step count a formula holds exactly";
/// The words of the script host for a sum of a tensor that could leave the range of `f32`.
const SUM_LEAVES_F32: &str = "passes through sums of up to about";

/// The kind of fault a message of the formula at a place describes.
fn what_of(message: &str) -> Option<What> {
    if message.starts_with("the divisor is ") {
        Some(What::Divisor)
    } else if message.starts_with(NOT_FINITE) {
        Some(What::NotFinite)
    } else if message.starts_with(TOO_CLOSE_TO_ZERO)
        || (message.starts_with("this part of the formula gives ") && message.contains(VANISHES))
    {
        Some(What::TooCloseToZero)
    } else if message.starts_with(UNDERFLOW) {
        Some(What::Underflow)
    } else {
        None
    }
}

/// The outcome of an error of the formula.
fn formula_fault(error: &BlockError) -> Outcome {
    match error {
        BlockError::Source {
            line: Some(line),
            column: Some(column),
            message,
            ..
        } => {
            let Some(what) = what_of(message) else {
                return Outcome::Other(message.clone());
            };
            Outcome::Fault {
                line: *line,
                column: *column,
                what,
            }
        }
        BlockError::Param { param, .. } => Outcome::Param(param.clone()),
        BlockError::Invalid { reason } if reason.contains(STEP_NOT_EXACT) => Outcome::StepNotExact,
        BlockError::Invalid { reason } if reason.contains(FORMULA_STEP_TOO_LARGE) => {
            Outcome::StepTooLarge
        }
        other => Outcome::Other(other.to_string()),
    }
}

/// The outcome of an error of the script.
fn script_fault(error: &BlockError) -> Outcome {
    let message = error.to_string();
    if let Some(rest) = message.split("the formula at line ").nth(1) {
        let (place, text) = rest.split_once(": ").unwrap_or((rest, ""));
        let (line, column) = place.split_once(", column ").unwrap_or((place, "0"));
        let Some(what) = what_of(text) else {
            return Outcome::Other(message);
        };
        return Outcome::Fault {
            line: line.parse().unwrap_or(0),
            column: column.parse().unwrap_or(0),
            what,
        };
    }
    if let Some(rest) = message.split("the parameter \"").nth(1)
        && let Some((name, _)) = rest.split_once('"')
    {
        return Outcome::Param(name.to_owned());
    }
    if message.contains(STEP_NOT_EXACT) {
        return Outcome::StepNotExact;
    }
    if message.contains("EL-SCRIPT-022") && message.contains(SCRIPT_STEP_TOO_LARGE) {
        return Outcome::StepTooLarge;
    }
    Outcome::Other(message)
}

/// Whether two outcomes count as equal; see the documentation of this file.
fn same(formula: &Outcome, script: &Outcome) -> bool {
    match (formula, script) {
        (Outcome::Values(a), Outcome::Values(b)) => {
            a.len() == b.len()
                && a.iter().zip(b).all(|(a, b)| {
                    a.to_bits() == b.to_bits()
                        || (*a == 0.0 && *b == 0.0)
                        || (a.is_nan() && b.is_nan())
                })
        }
        // An error neither side names is no evidence of the same behaviour: the case fails,
        // with both messages.
        (Outcome::Other(_), _) | (_, Outcome::Other(_)) => false,
        (a, b) => a == b,
    }
}

/// Two errors neither side names are not the same behaviour, whatever they say.
#[test]
fn errors_that_are_not_named_are_never_the_same() {
    let other = |text: &str| Outcome::Other(text.to_owned());
    assert!(!same(&other("a"), &other("a")));
    assert!(!same(&other("a"), &other("b")));
    assert!(!same(&other("a"), &Outcome::StepTooLarge));
    assert!(!same(&Outcome::Param("p".to_owned()), &other("p")));
    assert!(same(
        &Outcome::Values(vec![1.0]),
        &Outcome::Values(vec![1.0])
    ));
}

/// Whether the script host refused a sum of a tensor whose partial sums could leave the
/// range of `f32` where the formula computed one; see the documentation of this file. The
/// formula then went on to its result, or to a fault at a later part.
fn sum_refused_by_the_host(formula: &Outcome, script: &Outcome) -> bool {
    matches!(formula, Outcome::Values(_) | Outcome::Fault { .. })
        && matches!(script, Outcome::Other(message)
            if message.contains("EL-SCRIPT-022") && message.contains(SUM_LEAVES_F32))
}

/// The parameters of a block that declares the names of `pairs`, with their values.
pub fn params_of(pairs: &[(String, f64)]) -> Params {
    try_params_of(pairs).expect("the parameters resolve")
}

/// The parameters of a block that declares the names of `pairs`, with their values, or the
/// refusal of the values by the block's declaration, which formula and script share.
pub fn try_params_of(pairs: &[(String, f64)]) -> Result<Params, easylabs_api::UseError> {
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
        .map(|(name, value)| (name.clone(), ParamValue::Float(*value)))
        .collect();
    spec.resolve_params(&given)
}

/// Whether `easylabs-formula` refuses to compile `source`; then the converter has to
/// refuse it as well, as a formula error (`EL-BLOCKS-008`), and there is nothing to run.
pub fn refused_by_the_formula(source: &str, kind: BlockKind) -> bool {
    let Err(refusal) = easylabs_formula::compile(source, kind, &limits().formula) else {
        return false;
    };
    match formula_to_script(source, kind, &limits()) {
        Err(error) => assert_eq!(
            error.code(),
            "EL-BLOCKS-008",
            "{source:?}: the formula says {refusal}, the converter {error}"
        ),
        Ok(text) => panic!("{source:?}: the formula says {refusal}, the converter wrote\n{text}"),
    }
    true
}

/// The two forms of one formula with one set of parameter values: each is the block, or
/// the outcome of building it.
struct Pair {
    formula: Result<easylabs_formula::FormulaBlock, Outcome>,
    script: Result<easylabs_script::ScriptInstance, Outcome>,
    text: String,
}

fn pair(source: &str, kind: BlockKind, params: &Params) -> Pair {
    let formula = easylabs_formula::compile(source, kind, &limits().formula)
        .unwrap_or_else(|error| panic!("{source:?}: the formula is refused: {error}"));
    let text = formula_to_script(source, kind, &limits())
        .unwrap_or_else(|error| panic!("{source:?}: {} {error}", error.code()));
    let script = easylabs_script::compile(&text, kind, &script_limits())
        .unwrap_or_else(|error| panic!("{text}\n{} {}", error.code(), error.report()));
    Pair {
        formula: formula.with_params(params).map_err(|e| formula_fault(&e)),
        script: script
            .instance(params)
            .map_err(|e| Outcome::Other(format!("{} {}", e.code(), e.report()))),
        text,
    }
}

/// The values of a parameter set: parameter `index` of set `set`.
const PARAM_VALUES: [f64; 16] = [
    2.0,
    3.0,
    0.0,
    -0.0,
    1.0,
    -1.0,
    0.5,
    1e-7,
    1e-300,
    1e9,
    -1e9,
    1_000_000_001.0,
    7.0,
    -2.5,
    1.000_000_000_000_000_2,
    0.999_999_999_999_999_9,
];

fn value_for(set: usize, index: usize) -> f64 {
    PARAM_VALUES[(set * 5 + index * 3) % PARAM_VALUES.len()]
}

/// The parameter sets of a formula: its defaults and the values of `PARAM_VALUES`.
fn parameter_sets(source: &str, kind: BlockKind, sets: usize) -> Vec<Vec<(String, f64)>> {
    let formula = easylabs_formula::compile(source, kind, &limits().formula)
        .unwrap_or_else(|error| panic!("{source:?}: {error}"));
    let specs = formula.params();
    let mut all = Vec::new();
    let defaults: Vec<(String, f64)> = specs
        .iter()
        .map(|spec| {
            let value = match &spec.default {
                Some(ParamValue::Float(value)) => *value,
                _ => 0.01,
            };
            (spec.name.clone(), value)
        })
        .collect();
    all.push(defaults);
    if specs.is_empty() {
        return all;
    }
    for set in 0..sets {
        all.push(
            specs
                .iter()
                .enumerate()
                .map(|(index, spec)| (spec.name.clone(), value_for(set, index)))
                .collect(),
        );
    }
    all
}

const STEPS: [u64; 13] = [
    0,
    1,
    2,
    3,
    7,
    8,
    100,
    (1 << 24) + 1,
    (1 << 53) + 1,
    i64::MAX as u64 - 1,
    i64::MAX as u64,
    1 << 63,
    u64::MAX,
];
const TOTALS: [u64; 6] = [1, 10, (1 << 53) + 1, i64::MAX as u64, 1 << 63, u64::MAX];

/// Compares a schedule formula with its script at every step of `STEPS` and `TOTALS`,
/// with its defaults and with values of `PARAM_VALUES` for its parameters; `false` if
/// both refuse the formula before it runs.
pub fn compare_schedule(source: &str) -> bool {
    if refused_by_the_formula(source, BlockKind::Schedule) {
        return false;
    }
    for params in parameter_sets(source, BlockKind::Schedule, 4) {
        compare_schedule_with(source, &params);
    }
    true
}

/// Compares a schedule formula with its script at every step of `STEPS` and `TOTALS`,
/// with the parameter values `params`.
pub fn compare_schedule_with(source: &str, params: &[(String, f64)]) {
    if refused_by_the_formula(source, BlockKind::Schedule) {
        return;
    }
    let mut pair = pair(source, BlockKind::Schedule, &params_of(params));
    for total_steps in TOTALS {
        for step in STEPS {
            let at = SchedulePoint { step, total_steps };
            let mut ops = RefOps::new(7);
            let formula = match &mut pair.formula {
                Ok(block) => match block.learning_rate(&mut ops, &at) {
                    Ok(value) => Outcome::Values(vec![value]),
                    Err(error) => formula_fault(&error),
                },
                Err(outcome) => outcome.clone(),
            };
            let script = match &mut pair.script {
                Ok(block) => match block.learning_rate(&mut ops, &at) {
                    Ok(value) => Outcome::Values(vec![value]),
                    Err(error) => script_fault(&error),
                },
                Err(outcome) => outcome.clone(),
            };
            let beyond = at.beyond_max_count().is_some();
            let agree = if beyond {
                // Both refuse; a formula that is refused when its block is built is never
                // asked about the step.
                script == Outcome::StepTooLarge
                    && (formula == Outcome::StepTooLarge || pair.formula.is_err())
            } else {
                formula != Outcome::StepTooLarge && same(&formula, &script)
            };
            assert!(
                agree,
                "{source:?} with {params:?} at step {step} of {total_steps}:\n  \
                 formula {formula:?}\n  script  {script:?}\n{}",
                pair.text
            );
        }
    }
}

const INPUT: [f32; 16] = [
    -2.5, -1.0, -0.5, -0.0, 0.0, 0.25, 1.0, 2.4, 3.0e38, -3.0e38, 1.0e-40, -1.0e-40, 88.0, -88.0,
    1.0e20, 7.0,
];
const OTHER_INPUT: [f32; 16] = [
    0.5, -0.25, 1.0, 2.0, -2.0, 0.75, 0.0, -1.5, 1.25, 0.125, -0.75, 2.25, 1.0e-30, -3.0, 4.0, 9.0,
];

/// The outcome of one call of a tensor block.
fn outcome(result: Result<Vec<f32>, BlockError>, fault: fn(&BlockError) -> Outcome) -> Outcome {
    match result {
        Ok(values) => Outcome::Values(values),
        Err(error) => fault(&error),
    }
}

/// Runs a block of the kind `kind` once with the inputs of this file.
fn run_tensors<T: Layer + Loss + Metric>(
    kind: BlockKind,
    block: &mut T,
) -> Result<Vec<f32>, BlockError> {
    let mut ops = RefOps::new(7);
    match kind {
        BlockKind::Layer => run_layer(block, &mut ops),
        BlockKind::Loss => run_loss(block, &mut ops),
        _ => run_metric(block, &mut ops),
    }
}

fn run_layer(layer: &mut dyn Layer, ops: &mut RefOps) -> Result<Vec<f32>, BlockError> {
    let x = ops.tensor_f32(&[4, 4], &INPUT)?;
    let inputs = Tensors::one("x", x);
    let none = Tensors::default();
    let call = Forward {
        inputs: &inputs,
        params: &none,
        training: true,
    };
    let out = layer.forward(ops, &call)?;
    let out = out.get("out")?;
    Ok(ops.read(out)?)
}

fn run_loss(loss: &mut dyn Loss, ops: &mut RefOps) -> Result<Vec<f32>, BlockError> {
    let prediction = ops.tensor_f32(&[4, 4], &INPUT)?;
    let target = ops.tensor_f32(&[4, 4], &OTHER_INPUT)?;
    let value = loss.loss(ops, prediction, target)?;
    Ok(ops.read(value)?)
}

fn run_metric(metric: &mut dyn Metric, ops: &mut RefOps) -> Result<Vec<f32>, BlockError> {
    let prediction = ops.tensor_f32(&[4, 4], &OTHER_INPUT)?;
    let target = ops.tensor_f32(&[4, 4], &INPUT)?;
    let value = metric.measure(ops, prediction, target)?;
    Ok(ops.read(value)?)
}

/// Compares a layer, loss or metric formula with its script, with its defaults and with
/// values of `PARAM_VALUES` for its parameters; `false` if both refuse the formula before
/// it runs.
pub fn compare_tensors(source: &str, kind: BlockKind) -> bool {
    if refused_by_the_formula(source, kind) {
        return false;
    }
    for params in parameter_sets(source, kind, 6) {
        compare_tensors_with(source, kind, &params);
    }
    true
}

/// Scores of four positions with four answers each: ordinary ones, ones far apart and nearly
/// equal ones, large and small.
const SCORES: [[f32; 16]; 2] = [
    OTHER_INPUT,
    [
        1000.0, 999.5, -1000.0, 0.0, 1.0e-30, -1.0e-30, 0.0, 1.0e-40, 88.0, -88.0, 0.0, 7.0, 50.0,
        0.0, 0.0, 0.0,
    ],
];

/// Runs a loss or metric with `pick` on `scores` against the numbers `answers`.
fn run_picking<T: Loss + Metric>(
    kind: BlockKind,
    block: &mut T,
    scores: &[f32; 16],
    answers: [i64; 4],
) -> Result<Vec<f32>, BlockError> {
    let mut ops = RefOps::new(7);
    let prediction = ops.tensor_f32(&[4, 4], scores)?;
    let target = ops.tensor_i64(&[4], &answers)?;
    let value = if kind == BlockKind::Loss {
        block.loss(&mut ops, prediction, target)?
    } else {
        block.measure(&mut ops, prediction, target)?
    };
    Ok(ops.read(value)?)
}

/// Compares a loss or metric formula with `pick` with its script, for numbers of answers up
/// to both ends of the last axis; with a number beyond it, both refuse.
pub fn compare_picking(source: &str, kind: BlockKind) {
    for params in parameter_sets(source, kind, 0) {
        let Pair {
            formula: Ok(mut formula),
            script: Ok(mut script),
            text,
        } = pair(source, kind, &params_of(&params))
        else {
            panic!("{source:?} with {params:?}: one of the two is not built");
        };
        for scores in &SCORES {
            for answers in [[0; 4], [3; 4], [1, 0, 3, 2], [2, 3, 0, 1]] {
                let a = run_picking(kind, &mut formula, scores, answers);
                let a = outcome(a, formula_fault);
                let b = run_picking(kind, &mut script, scores, answers);
                let b = outcome(b, script_fault);
                assert!(
                    matches!(a, Outcome::Values(_)) && same(&a, &b),
                    "{source:?} at {answers:?}:\n  formula {a:?}\n  script  {b:?}\n{text}"
                );
            }
            for beyond in [4, -1] {
                let answers = [0, beyond, 0, 0];
                let by_formula = run_picking(kind, &mut formula, scores, answers);
                assert_eq!(by_formula.unwrap_err().code(), "EL-API-106", "{source:?}");
                let by_script = run_picking(kind, &mut script, scores, answers);
                assert!(by_script.is_err(), "{source:?}: {by_script:?}");
            }
        }
    }
}

/// Compares a layer, loss or metric formula with its script, with the parameter values
/// `params`.
pub fn compare_tensors_with(source: &str, kind: BlockKind, params: &[(String, f64)]) {
    if refused_by_the_formula(source, kind) {
        return;
    }
    let mut pair = pair(source, kind, &params_of(params));
    let a = match &mut pair.formula {
        Ok(block) => outcome(run_tensors(kind, block), formula_fault),
        Err(outcome) => outcome.clone(),
    };
    let b = match &mut pair.script {
        Ok(block) => outcome(run_tensors(kind, block), script_fault),
        Err(outcome) => outcome.clone(),
    };
    assert!(
        same(&a, &b) || sum_refused_by_the_host(&a, &b),
        "{source:?} with {params:?}:\n  formula {a:?}\n  script  {b:?}\n{}",
        pair.text
    );
}
