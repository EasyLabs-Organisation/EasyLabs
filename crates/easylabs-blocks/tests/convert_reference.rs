//! The script made from a formula keeps its reference: both compute themselves again in
//! `f64` with bounds for the rounding of `f32`, get the same numbers, allow the same
//! rounding up to a small factor, and refuse the same inputs.

mod common;

use common::*;
use easylabs_api::{
    Basis, BlockError, BlockKind, Expected, HostTensor, Layer, Loss, Metric, Params, Schedule,
    SchedulePoint,
};
use easylabs_blocks::formula_to_script;
use easylabs_formula::FormulaBlock;
use easylabs_script::ScriptInstance;
use std::collections::BTreeMap;

/// How many times wider the allowance of the script may be than the one of its formula, and
/// the other way round. The two bound the rounding of plain numbers in different ways.
const FACTOR: f64 = 4.0;

/// Below this size an allowance is none: the last digits of an `f64`.
const DUST: f64 = 1.0e-13;

const INPUTS: [[f32; 6]; 4] = [
    [-1.5, -0.3, 0.2, 0.7, 1.1, 1.9],
    [0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
    [1.0e-3, -2.0e-3, 5.0e-4, 0.0, -1.0e-4, 3.0e-3],
    [20.0, -30.0, 12.5, 40.0, -8.0, 3.0],
];

fn tensor(values: [f32; 6]) -> HostTensor {
    HostTensor::f32(vec![2, 3], values.to_vec()).expect("a tensor of six values")
}

/// The reference of a block on every probe, in order.
type References = Vec<Result<Expected, BlockError>>;

fn references<B: Layer + Loss + Metric + Schedule>(block: &B, kind: BlockKind) -> References {
    let stated = "the block states a reference";
    let pairs = || {
        (0..INPUTS.len()).map(|index| {
            let target = INPUTS[(index + 1) % INPUTS.len()];
            (tensor(INPUTS[index]), tensor(target))
        })
    };
    match kind {
        BlockKind::Loss => pairs()
            .map(|(p, t)| Loss::reference(block, &p, &t).expect(stated))
            .collect(),
        BlockKind::Metric => pairs()
            .map(|(p, t)| Metric::reference(block, &p, &t).expect(stated))
            .collect(),
        BlockKind::Layer => pairs()
            .map(|(x, _)| {
                let inputs = BTreeMap::from([("x".to_owned(), x)]);
                Layer::reference(block, &inputs, &BTreeMap::new())
                    .expect(stated)
                    .map(|mut outputs| {
                        assert_eq!(outputs.len(), 1);
                        outputs.remove("out").expect("the output of a layer")
                    })
            })
            .collect(),
        BlockKind::Schedule => {
            let mut all = Vec::new();
            for total_steps in [1_u64, 7, 40, 1 << 40] {
                for step in [0, 1, 5, 20, total_steps / 2, total_steps - 1] {
                    if step < total_steps {
                        let at = SchedulePoint { step, total_steps };
                        all.push(Schedule::reference(block, &at).expect(stated));
                    }
                }
            }
            all
        }
        other => panic!("no formula is a {other}"),
    }
}

/// A formula with its defaults, the script made from it and the text of the script.
fn built(source: &str, kind: BlockKind) -> (FormulaBlock, ScriptInstance, String) {
    let formula = easylabs_formula::compile(source, kind, &limits().formula)
        .unwrap_or_else(|error| panic!("{source:?}: {error}"));
    let mut spec = easylabs_api::BlockSpec::native("t.t", kind, "t", "t");
    spec.params = formula.params();
    let given = spec
        .params
        .iter()
        .filter(|param| param.default.is_none())
        .map(|param| {
            let value = easylabs_ir::ParamValue::Float(0.1);
            (param.name.clone(), value)
        })
        .collect();
    let params: Params = spec.resolve_params(&given).expect("the parameters resolve");
    let text = formula_to_script(source, kind, &limits())
        .unwrap_or_else(|error| panic!("{source:?}: {} {error}", error.code()));
    let script = easylabs_script::compile(&text, kind, &script_limits())
        .unwrap_or_else(|error| panic!("{text}\n{} {}", error.code(), error.report()))
        .instance(&params)
        .unwrap_or_else(|error| panic!("{text}\n{} {}", error.code(), error.report()));
    let formula = formula.with_params(&params).expect("the formula is built");
    (formula, script, text)
}

/// The references of a formula and of the script made from it.
fn both(source: &str, kind: BlockKind) -> (References, References, String) {
    let (formula, script, text) = built(source, kind);
    (references(&formula, kind), references(&script, kind), text)
}

/// Why the two references of one probe are not equivalent.
fn difference(
    formula: &Result<Expected, BlockError>,
    script: &Result<Expected, BlockError>,
) -> Option<String> {
    match (formula, script) {
        (Err(_), Err(_)) => None,
        (Ok(a), Ok(b)) => {
            let recomputed = [a, b].iter().all(|x| x.basis == Basis::Recomputed);
            if !recomputed || a.values.len() != b.values.len() {
                return Some(format!("{a:?} and {b:?}"));
            }
            let largest = a.values.iter().fold(0.0_f64, |most, x| most.max(x.abs()));
            let dust = DUST * largest + 2.0 * f64::from(f32::MIN_POSITIVE);
            (0..a.values.len()).find_map(|index| {
                let same = (a.values[index] - b.values[index]).abs() <= dust;
                let (x, y) = (a.allowance[index], b.allowance[index]);
                let alike = x <= FACTOR * y + dust && y <= FACTOR * x + dust;
                (!(same && alike)).then(|| {
                    format!(
                        "element {index}: {:e} ± {x:e} and {:e} ± {y:e}",
                        a.values[index], b.values[index]
                    )
                })
            })
        }
        (a, b) => Some(format!("{a:?} and {b:?}")),
    }
}

fn compare(kind: BlockKind, sources: &[&str]) {
    let mut wrong = Vec::new();
    for source in sources {
        let (formula, script, text) = both(source, kind);
        for (probe, (a, b)) in formula.iter().zip(&script).enumerate() {
            if let Some(difference) = difference(a, b) {
                wrong.push(format!("{source:?}, probe {probe}: {difference}\n{text}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

const COMPARISONS: &[&str] = &[
    "mean(square(pred - target))",
    "mean(abs(pred - target))",
    "mean(square(pred - target)) / 2 + 1",
    "sum(square(pred - target))",
    "sqrt(mean(square(pred - target)) + 0.001)",
    "param delta = 1.0\nmean(min(square(pred - target) / 2, delta * (abs(pred - target) - delta / 2)))",
    "mean(relu(pred) - pred * target + log(1 + exp(-abs(pred))))",
    "mean(sigmoid(pred) * tanh(target))",
    "mean(max(pred, target))",
    "-mean(target * log_softmax(pred))",
    // Refused by both, on some or all of the probes.
    "mean((pred + 100000000) - 100000000)",
    "mean(tanh(exp(pred + 100)))",
    "mean(sigmoid(log(exp(pred + 100)) - 100))",
    "mean(sqrt(exp(pred - 100 - 10)))",
    "mean(exp(pred + 60))",
];

#[test]
fn a_converted_loss_keeps_its_reference() {
    compare(BlockKind::Loss, COMPARISONS);
}

#[test]
fn a_converted_metric_keeps_its_reference() {
    compare(BlockKind::Metric, COMPARISONS);
}

/// A formula with `pick` is computed again with the number of an answer for each of the two
/// positions, from the first answer to the last; both refuse a number beyond them.
#[test]
fn a_converted_loss_that_picks_keeps_its_reference() {
    for source in [
        "-mean(pick(log_softmax(pred), target))",
        "mean(square(pred - pick(pred, target)))",
        "-mean(square(1 - exp(pick(log_softmax(pred), target))) * pick(log_softmax(pred), target))",
    ] {
        let (formula, script, text) = built(source, BlockKind::Loss);
        for scores in INPUTS {
            let again = |answers: [i64; 2]| {
                let target = HostTensor::i64(vec![2], answers.to_vec()).expect("two answers");
                let scores = tensor(scores);
                (
                    Loss::reference(&formula, &scores, &target).expect("a formula states one"),
                    Loss::reference(&script, &scores, &target).expect("a script states one"),
                )
            };
            for answers in [[0, 2], [1, 1], [2, 0]] {
                let (by_formula, by_script) = again(answers);
                assert!(by_formula.is_ok(), "{source:?}: {by_formula:?}");
                let difference = difference(&by_formula, &by_script);
                assert_eq!(difference, None, "{source:?} at {answers:?}:\n{text}");
            }
            let (by_formula, by_script) = again([0, 3]);
            assert!(by_formula.is_err() && by_script.is_err(), "{source:?}");
        }
    }
}

#[test]
fn a_converted_layer_keeps_its_reference() {
    compare(
        BlockKind::Layer,
        &[
            "x",
            "tanh(x) * 2 - 1",
            "square(x + 1)",
            "param slope = 0.2\nrelu(x) - slope * relu(-x)",
            "x * sigmoid(x)",
            // At 0 the smaller one is exact, whatever the rounding of the number next to it.
            "abs(x) + min(x, 0.5)",
            "min(x, 0.1)",
            "max(x, -0.3) * 2",
            "exp(-square(x))",
            "(x + 100000000) - 100000000",
            "log(1 + exp(x))",
        ],
    );
}

#[test]
fn a_converted_schedule_keeps_its_reference() {
    compare(
        BlockKind::Schedule,
        &[
            "lr",
            "lr * (1 - step / total_steps)",
            "param warmup = 4\nlr * min(1, (step + 1) / warmup)",
            "lr * square(1 - step / total_steps)",
            "lr / sqrt(step + 1)",
            "lr * exp(-step / 100)",
            "lr * min(step / total_steps, 0.1)",
            "1 / square(step + 20)",
            "(square(100) + 1) - square(100) + 0 * step",
            // Lost next to 10^16, and broken at step 20: refused by both.
            "(lr + 100000000 * 100000000) - 100000000 * 100000000",
            "1 / square(step - 20)",
        ],
    );
}
