//! Many formulas, each with many inputs, as formula and as the script made from it: every
//! operator and its precedence, brackets, signs, every function, parameters with similar
//! names and with names of Rhai or of the script, and inputs from zero to the largest
//! step count. What "the same" means is written in `equivalence/mod.rs`.
//!
//! Every list names the formulas that `easylabs-formula` already refuses to compile, so
//! that a formula meant to run cannot silently become one that is only refused.

mod common;
mod equivalence;

use common::*;
use easylabs_api::{BlockKind, Loss};
use easylabs_blocks::formula_to_script;
use easylabs_ir::{DType, Dim, TensorType};
use equivalence::*;

/// Compares every schedule of `sources`; exactly those of `refused` are refused before
/// they run, by the formula and by the converter alike.
fn schedules(sources: &[&str], refused: &[&str]) {
    let actual: Vec<&str> = sources
        .iter()
        .copied()
        .filter(|source| !compare_schedule(source))
        .collect();
    assert_eq!(actual, refused, "the formulas refused before they run");
}

/// Compares every formula of `sources` of the kind `kind`; exactly those of `refused` are
/// refused before they run, by the formula and by the converter alike.
fn tensors(kind: BlockKind, sources: &[&str], refused: &[&str]) {
    let actual: Vec<&str> = sources
        .iter()
        .copied()
        .filter(|source| !compare_tensors(source, kind))
        .collect();
    assert_eq!(actual, refused, "the formulas refused before they run");
}

/// Operators, their precedence and their order, brackets and signs.
#[test]
fn operators_bind_as_in_the_formula() {
    schedules(
        &[
            "lr",
            "1",
            "0",
            "-0",
            "lr + step * total_steps",
            "(lr + step) * total_steps",
            "lr - step - total_steps",
            "lr - (step - total_steps)",
            "lr / step / total_steps",
            "lr / (step / total_steps)",
            "lr * step / total_steps",
            "lr / step * total_steps",
            "8 / 2 * 3",
            "1 - 2 - 3",
            "1 / 2 / 4",
            "-step",
            "- -step",
            "-(-step)",
            "+step",
            "+-step",
            "-+step",
            "2 - -step",
            "2 * -step",
            "-step * 2",
            "-2 * -3",
            "-(step + 1) * -(total_steps - 1)",
            "((((lr))))",
            "lr * (1 - step / total_steps) + 0.1 * lr * step / total_steps",
        ],
        &[],
    );
}

/// Numbers as the formula reads them.
#[test]
fn numbers_are_read_as_in_the_formula() {
    schedules(
        &[
            "0.1",
            "1e9",
            "1e-9",
            "1.5e+3",
            "1E2",
            "0.30000000000000004",
            "123456789.123456789",
            "0.1 + 0.2",
            "1e9 + 1e-9",
            "999999999.9999999",
            "0.000000001 * step",
        ],
        &[],
    );
}

/// Values that leave `f32`, divisors close to zero and steps up to the largest one.
#[test]
fn faults_appear_at_the_same_part() {
    schedules(
        &[
            "step * step",
            "step * step * step",
            "1e9 * 1e9 * 1e9 * 1e9 * 1e9",
            "1e9 * 1e9 * 1e9 * 1e9 * 1e9 - 1e9 * 1e9 * 1e9 * 1e9 * 1e9",
            "exp(step)",
            "exp(88)",
            "exp(89)",
            "exp(-step)",
            "1 / (step + 1e-9)",
            "1 / (step - 1e-9)",
            "1 / (step + 0.0000000009)",
            "1 / (step - 1)",
            "lr / (total_steps - step)",
            "(step - 7) / (step - 8)",
            "1 / step + 1 / (step - 1) + 1 / (step - 2)",
            "min(1 / step, 1 / (step - 1))",
            "total_steps * total_steps - step * step",
            "step * 1e9 * 1e9 * 1e9 * 1e9",
        ],
        &[
            "1e9 * 1e9 * 1e9 * 1e9 * 1e9",
            "1e9 * 1e9 * 1e9 * 1e9 * 1e9 - 1e9 * 1e9 * 1e9 * 1e9 * 1e9",
            "exp(89)",
        ],
    );
}

/// Every function on numbers, inside and outside its domain.
#[test]
fn functions_on_numbers_compute_the_same() {
    let mut sources = Vec::new();
    for function in [
        "relu", "tanh", "sigmoid", "abs", "square", "exp", "log", "sqrt",
    ] {
        for argument in [
            "step",
            "step - 3",
            "-step",
            "lr",
            "0",
            "-0",
            "step / total_steps",
        ] {
            sources.push(format!("{function}({argument})"));
        }
    }
    let sources: Vec<&str> = sources.iter().map(String::as_str).collect();
    schedules(&sources, &["log(0)", "log(-0)"]);
    schedules(
        &[
            "min(step, total_steps)",
            "max(lr, step)",
            "min(max(step, 2), 7)",
            "max(-0, 0)",
            "min(0, -0)",
            "min(step - 3, 3 - step)",
            "mean(step)",
            "sum(lr) * 2",
            "mean(step - 1) / 2",
            "sum(mean(step) / total_steps)",
            "lr * log(step + 1)",
            "sigmoid(step - 3) * tanh(total_steps / 3)",
        ],
        &[],
    );
}

/// Parameters whose names are close to each other, or are names of Rhai, of its
/// functions, or of the variables and functions of the script.
#[test]
fn parameter_names_never_meet_names_of_the_script() {
    schedules(
        &[
            "param a = 1\nparam aa = 2\nparam a_a = 3\nparam a1 = 4\na + aa * a_a - a1",
            "param let = 1\nparam fn = 2\nparam this = 3\nparam Fn = 4\nparam global = 5\n\
             let * fn + this - Fn / global",
            "param ln = 1\nparam setting = 2\nparam scalar = 3\nparam formula_number = 4\n\
             param p0 = 5\nparam v1 = 6\nparam p1 = 7\nparam v0 = 8\n\
             ln + setting * scalar - formula_number / p0 + v1 - p1 * v0 + lr",
            "param if = 1\nparam true = 2\nparam throw = 3\nparam print = 4\nparam step_ = 5\n\
             if + true + throw + print + step_ * step",
            "param minimum = 1\nparam zeros_like = 2\nparam inputs = 3\nparam pred_ = 4\n\
             minimum - zeros_like * inputs + pred_",
            "param formula_divide = 1\nparam formula_divisor = 2\nparam formula_step = 3\n\
             formula_divide / formula_divisor / formula_step",
            "param a = -2\nparam b = +3\na * b",
            "param _ = 2\nparam __ = 3\n_ - __",
        ],
        &[],
    );
}

/// Comments, empty lines and several lines: a fault names the same line and column.
#[test]
fn places_are_counted_as_in_the_formula() {
    schedules(
        &[
            "# start\nparam a = 2 # two\n\n  lr *\n  a # end",
            "param a = 1\nlr /\n  (a * step)",
            "param a = 2 # é ü\n\tlr / (a - 1)",
            "lr\r\n  / (step - 1)",
            "# only a comment\n\n\n   exp(step)",
        ],
        &[],
    );
}

/// Parameter values outside the range of the project, and values that are not numbers.
#[test]
fn parameter_values_outside_the_range_are_refused_alike() {
    let values = [
        f64::NAN,
        f64::INFINITY,
        f64::NEG_INFINITY,
        1e9,
        -1e9,
        1_000_000_000.000_000_1,
        -1_000_000_000.000_000_1,
        f64::from(f32::MAX),
        f64::MIN_POSITIVE,
        5e-324,
        0.0,
        -0.0,
        // The edge of the numbers an f32 holds or rounds to a normal one: the smallest
        // normal f32, the tie below it that rounds up to it, a number just below the tie,
        // and numbers below the normal range that an f32 holds exactly or not.
        f64::from(f32::MIN_POSITIVE),
        -f64::from(f32::MIN_POSITIVE),
        2f64.powi(-126) - 2f64.powi(-150),
        2f64.powi(-126) - 2f64.powi(-150) - 2f64.powi(-170),
        2f64.powi(-149),
        3.0 * 2f64.powi(-149),
        1.5 * 2f64.powi(-149),
        1e-40,
    ];
    for value in values {
        // A value that is not finite is refused when the parameters of a block are
        // resolved, before either the formula or the script gets it: both are refused in
        // the same place, with the same error.
        if !value.is_finite() {
            match try_params_of(&[("lr".to_owned(), value)]) {
                Err(easylabs_api::UseError::Rejected {
                    source: easylabs_api::BlockError::Param { param, .. },
                    ..
                }) => assert_eq!(param, "lr", "{value}"),
                other => panic!("{value}: {other:?}"),
            }
            continue;
        }
        let lr = [("lr".to_owned(), value)];
        for source in ["lr", "lr * 2", "lr / 2", "2 / lr", "min(lr, 1)", "relu(lr)"] {
            compare_schedule_with(source, &lr);
        }
        let s = [("s".to_owned(), value)];
        for source in [
            "param s = 1\nx * s",
            "param s = 1\nx / s",
            "param s = 1\nmax(x, s)",
        ] {
            compare_tensors_with(source, BlockKind::Layer, &s);
        }
    }
}

/// Layers: every function on tensors, numbers that meet tensors, and folds.
#[test]
fn layers_compute_the_same() {
    tensors(
        BlockKind::Layer,
        &[
            "x",
            "-x",
            "x + 1",
            "x * x",
            "x / 2",
            "x - -1",
            "(x + 1) * (x - 1)",
            "x * 2 + x * 3 - x / 4",
            "relu(x)",
            "tanh(x)",
            "sigmoid(x)",
            "abs(x)",
            "square(x)",
            "exp(x)",
            "log(x)",
            "sqrt(x)",
            "min(x, 0.5)",
            "max(x, -0.5)",
            "min(x, x * 2)",
            "max(0.5, x)",
            "x - mean(x)",
            "x * mean(x)",
            "mean(x)",
            "sum(x) * 0",
            "param a = 2\nparam aa = 3\nx * a + aa",
            "param s = 1\nx / s",
            "param s = 1e9\nx * s * s",
            "param s = 1\nx * (s * s * s * s * s)",
            "relu(x) - 0.2 * relu(-x)",
            "1 / x",
            "x / sum(abs(x) + 1)",
            "param s = 0\nx / s",
            "param s = 1e9\nx * (s * s * s * s * s)",
            "x * exp(100)",
            "log(0) + x",
            "x + 1 / (1 - 1)",
        ],
        &[
            "x - mean(x)",
            "x * mean(x)",
            "mean(x)",
            "sum(x) * 0",
            "1 / x",
            "x / sum(abs(x) + 1)",
            "param s = 0\nx / s",
            "param s = 1e9\nx * (s * s * s * s * s)",
            "x * exp(100)",
            "log(0) + x",
            "x + 1 / (1 - 1)",
        ],
    );
}

/// Losses and metrics, with and without the target.
#[test]
fn losses_and_metrics_compute_the_same() {
    for kind in [BlockKind::Loss, BlockKind::Metric] {
        tensors(
            kind,
            &[
                "mean(square(pred - target))",
                "mean(abs(pred - target))",
                "sum(pred * target)",
                "mean(pred)",
                "param delta = 1\nmean(min(abs(pred - target), delta))",
                "mean(max(pred, target) - min(pred, target))",
                "mean(log(sigmoid(pred)) * target)",
                "mean(sqrt(abs(pred)))",
                "mean(exp(pred - target))",
                "mean(relu(pred) - tanh(target))",
                "param w = 0.5\nparam ww = 2\n\
                 mean(square(pred - target)) * w + ww * mean(abs(pred))",
                "param d = 2\nmean(pred) / d",
                "param pick = 2\nparam log_softmax = 1\n\
                 mean(pick * tanh(pred) - log_softmax * tanh(target))",
                "sum(pred) / sum(target)",
                "mean(pred) / 0",
            ],
            &["sum(pred) / sum(target)", "mean(pred) / 0"],
        );
    }
}

/// Losses and metrics that take the value of the right answer from the target's numbers.
#[test]
fn formulas_that_pick_compute_the_same() {
    for kind in [BlockKind::Loss, BlockKind::Metric] {
        for source in [
            "-mean(pick(log_softmax(pred), target))",
            "mean(pick(pred, target))",
            "sum(tanh(pred - pick(pred, target)))",
            "mean(exp(pick(log_softmax(pred), target)))",
            "param smooth = 0.1\n\
             -(1 - smooth) * mean(pick(log_softmax(pred), target)) \
             - smooth * mean(log_softmax(pred))",
            "-mean(square(1 - exp(pick(log_softmax(pred), target))) \
             * pick(log_softmax(pred), target))",
        ] {
            compare_picking(source, kind);
        }
    }
}

/// Both take the same types: one number of an answer for every position of the prediction.
#[test]
fn a_converted_loss_that_picks_takes_the_same_types() {
    let source = "-mean(pick(log_softmax(pred), target))";
    let formula = easylabs_formula::compile(source, BlockKind::Loss, &limits().formula).unwrap();
    let text = formula_to_script(source, BlockKind::Loss, &limits()).unwrap();
    let script = easylabs_script::compile(&text, BlockKind::Loss, &script_limits())
        .unwrap_or_else(|error| panic!("{text}\n{}", error.report()))
        .instance(&params_of(&[]))
        .unwrap();
    let tensor_type = |dtype, lengths: &[usize]| {
        let mut shape = vec![Dim::Symbol("batch".to_owned())];
        shape.extend(lengths.iter().map(|length| Dim::Fixed(*length)));
        TensorType { dtype, shape }
    };
    let scores = tensor_type(DType::F32, &[6, 50]);
    for (target, fits) in [
        (tensor_type(DType::I64, &[6]), true),
        (tensor_type(DType::I64, &[7]), false),
        (tensor_type(DType::I64, &[6, 50]), false),
        (tensor_type(DType::F32, &[6]), false),
        (tensor_type(DType::F32, &[6, 50]), false),
    ] {
        let by_formula = Loss::accepts(&formula, &scores, &target);
        let by_script = Loss::accepts(&script, &scores, &target);
        assert_eq!(by_formula.is_ok(), fits, "{target}: {by_formula:?}");
        assert_eq!(by_script.is_ok(), fits, "{target}: {by_script:?}\n{text}");
    }
    let number = TensorType {
        dtype: DType::F32,
        shape: Vec::new(),
    };
    let answers = tensor_type(DType::I64, &[]);
    assert!(Loss::accepts(&formula, &number, &answers).is_err());
    assert!(Loss::accepts(&script, &number, &answers).is_err());
}

/// The logarithm of a number is the natural one in the script whatever `log` of a number
/// means in the version of `easylabs-script` it runs with: the script calls `ln`.
#[test]
fn the_logarithm_of_a_number_does_not_depend_on_the_meaning_of_log_in_rhai() {
    let text = formula_to_script("lr * log(step + 1)", BlockKind::Schedule, &limits())
        .unwrap_or_else(|error| panic!("{} {error}", error.code()));
    let code: String = text
        .lines()
        .filter(|line| !line.trim_start().starts_with("//"))
        .collect::<Vec<_>>()
        .join("\n");
    assert!(code.contains("ln("), "{text}");
    assert!(!code.contains("log("), "{text}");
}

/// The formula has no power; `^` and `**` are refused before anything is converted.
#[test]
fn a_power_is_refused_as_a_formula_error() {
    for source in ["2 ^ 3", "2 ** 3", "x ^ 2"] {
        let error = formula_to_script(source, BlockKind::Layer, &limits()).unwrap_err();
        assert_eq!(error.code(), "EL-BLOCKS-008", "{source}: {error}");
    }
}

/// Limits under which no divisor is allowed cannot be followed by a script.
#[test]
fn limits_without_a_divisor_are_refused() {
    let mut limits = limits();
    limits.formula.max_constant = 0;
    let error = formula_to_script("relu(x)", BlockKind::Layer, &limits).unwrap_err();
    assert_eq!(error.code(), "EL-BLOCKS-023", "{error}");
}
