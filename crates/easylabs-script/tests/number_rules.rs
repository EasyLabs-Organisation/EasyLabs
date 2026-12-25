//! Numbers follow one set of rules: comparisons are exact, a whole number meets a number
//! with a point without changing, and an operator that means something else for numbers
//! than for tensors, or depends on a convention, is refused where the difference matters.
//! The table at the end runs every name that works on numbers and on tensors both ways.

mod common;

use common::*;
use easylabs_api::{BlockKind, Params, RefOps, Schedule, SchedulePoint};
use std::f32::consts::SQRT_2;

/// What a schedule whose learning rate is `expression` gives, or the code it is refused
/// with when it is compiled or run.
fn value(expression: &str) -> Result<f32, String> {
    let source = format!("fn learning_rate(step, total_steps) {{\n    {expression}\n}}");
    let script = easylabs_script::compile(&source, BlockKind::Schedule, &limits())
        .map_err(|error| error.code().to_owned())?;
    let mut schedule = script
        .instance(&Params::default())
        .expect("the instance starts");
    let at = SchedulePoint {
        step: 0,
        total_steps: 1,
    };
    schedule
        .learning_rate(&mut RefOps::new(0), &at)
        .map_err(|_| match schedule.last_error() {
            Some(error) => error.code().to_owned(),
            None => "no error kept".to_owned(),
        })
}

/// Whether `condition` holds, as a schedule computes it.
fn holds(condition: &str) -> Result<bool, String> {
    value(&format!("if {condition} {{ 1.0 }} else {{ 0.0 }}")).map(|value| value == 1.0)
}

fn refused(code: &str) -> Result<f32, String> {
    Err(code.to_owned())
}

#[test]
fn numbers_with_a_point_compare_exactly() {
    // 1.0000000000000002 is the next f64 after 1 (1 + 2^-52). The language compared with a
    // tolerance of one f64::EPSILON relative to the larger value, so they were equal and
    // neither was larger.
    let next = "1.0000000000000002";
    assert_eq!(holds(&format!("1.0 == {next}")), Ok(false));
    assert_eq!(holds(&format!("1.0 != {next}")), Ok(true));
    assert_eq!(holds(&format!("{next} > 1.0")), Ok(true));
    assert_eq!(holds(&format!("1.0 < {next}")), Ok(true));
    assert_eq!(holds(&format!("1.0 >= {next}")), Ok(false));
    assert_eq!(holds(&format!("{next} <= 1.0")), Ok(false));
    // IEEE 754: 0.1 + 0.2 is 0.30000000000000004, and "not a number" equals nothing.
    assert_eq!(holds("0.1 + 0.2 == 0.3"), Ok(false));
    assert_eq!(holds("0.0 / 0.0 == 0.0 / 0.0"), Ok(false));
    assert_eq!(holds("0.0 / 0.0 != 0.0 / 0.0"), Ok(true));
    assert_eq!(holds("0.0 == -0.0"), Ok(true));
}

#[test]
fn a_whole_number_and_a_number_with_a_point_compare_exactly() {
    // 2^53 + 1 became 2^53 on its way to f64 and compared equal.
    assert_eq!(holds("9007199254740993 == 9007199254740992.0"), Ok(false));
    assert_eq!(holds("9007199254740993 > 9007199254740992.0"), Ok(true));
    assert_eq!(holds("9007199254740992.0 < 9007199254740993"), Ok(true));
    assert_eq!(holds("9007199254740992 == 9007199254740992.0"), Ok(true));
    assert_eq!(
        holds("9223372036854775807 < 9223372036854775807.0"),
        Ok(true)
    );
    assert_eq!(holds("1 == 1.0"), Ok(true));
    assert_eq!(holds("2 < 2.5"), Ok(true));
    assert_eq!(holds("3.0 >= 3"), Ok(true));
    assert_eq!(holds("-3 > -3.5"), Ok(true));
}

#[test]
fn a_whole_number_that_a_float_cannot_hold_is_refused_in_mixed_arithmetic() {
    for expression in [
        "9007199254740993 + 0.5",
        "0.5 * 9007199254740993",
        "9007199254740993 / 2.0",
        "1.0 - 9007199254740993",
        "2.0 ** 9007199254740993",
        "let a = 0.5; a += 9007199254740993; a",
        "let a = 9007199254740993; a += 0.5; a",
        "max(9007199254740993, 0.5)",
        "min(0.5, -9007199254740993)",
    ] {
        assert_eq!(value(expression), refused("EL-SCRIPT-022"), "{expression}");
    }
    assert_eq!(value("2 + 0.5"), Ok(2.5));
    assert_eq!(value("9007199254740992 * 0.5"), Ok(4_503_599_627_370_496.0));
    assert_eq!(value("let a = 2; a += 0.5; a"), Ok(2.5));
    assert_eq!(value("max(9007199254740993, 1e300) / 1e300"), Ok(1.0));
}

#[test]
fn whole_numbers_divide_only_without_remainder() {
    // A tensor divides with a fraction, x / 2 halves; dividing whole numbers dropped the
    // remainder, so 1 / 2 was 0. Now it has to come out whole or be written with a point.
    assert_eq!(value("1 / 2"), refused("EL-SCRIPT-022"));
    assert_eq!(value("-7 / 2"), refused("EL-SCRIPT-022"));
    assert_eq!(value("let a = 7; a /= 2; a"), refused("EL-SCRIPT-022"));
    assert_eq!(value("6 / 3"), Ok(2.0));
    assert_eq!(value("-6 / 3"), Ok(-2.0));
    assert_eq!(value("1.0 / 2"), Ok(0.5));
    assert_eq!(value("1 / 2.0"), Ok(0.5));
    assert_eq!(value("7 / 0"), refused("EL-SCRIPT-017"));
    assert_eq!(
        value("let least = -9223372036854775807 - 1; least / -1"),
        refused("EL-SCRIPT-017")
    );
}

#[test]
fn a_remainder_of_a_negative_value_is_refused() {
    // -7 % 3 is -1 as a remainder with the sign of the dividend (Rust, C), 2 in the
    // Euclidean and floored conventions of mathematics (and Python).
    for expression in [
        "-7 % 3",
        "7 % -3",
        "-7.5 % 2.0",
        "7.5 % -2",
        "let a = -7; a %= 3; a",
    ] {
        assert_eq!(value(expression), refused("EL-SCRIPT-023"), "{expression}");
    }
    assert_eq!(value("7 % 3"), Ok(1.0));
    assert_eq!(value("-6 % 3"), refused("EL-SCRIPT-023"));
    assert_eq!(value("7.5 % 2.0"), Ok(1.5));
    assert_eq!(value("7 % 2.5"), Ok(2.0));
    assert_eq!(value("7 % 0"), refused("EL-SCRIPT-017"));
}

#[test]
fn the_caret_of_whole_numbers_is_refused_and_powers_follow_their_rules() {
    // `^` of whole numbers was the bitwise exclusive or: 2 ^ 3 gave 1, not 8.
    assert_eq!(value("2 ^ 3"), refused("EL-SCRIPT-023"));
    assert_eq!(value("let a = 2; a ^= 3; a"), refused("EL-SCRIPT-023"));
    assert_eq!(holds("true ^ false"), Ok(true));
    assert_eq!(value("2 ** 3"), Ok(8.0));
    // `**` groups from the right: 2 ** (3 ** 2).
    assert_eq!(value("2 ** 3 ** 2"), Ok(512.0));
    // A minus sign belongs to the number before the power is taken.
    assert_eq!(value("-2 ** 2"), Ok(4.0));
    assert_eq!(value("-(2 ** 2)"), Ok(-4.0));
    assert_eq!(value("2.0 ** -1"), Ok(0.5));
    assert_eq!(value("2 ** -1"), refused("EL-SCRIPT-017"));
}

#[test]
fn rounding_goes_half_away_from_zero() {
    assert_eq!(value("round(2.5)"), Ok(3.0));
    assert_eq!(value("round(-2.5)"), Ok(-3.0));
    assert_eq!(value("round(0.5)"), Ok(1.0));
    assert_eq!(value("floor(-2.5)"), Ok(-3.0));
    assert_eq!(value("ceiling(-2.5)"), Ok(-2.0));
}

#[test]
fn min_and_max_of_numbers_pass_not_a_number_on_as_minimum_and_maximum_do() {
    assert_eq!(value("max(1, 2.5)"), Ok(2.5));
    assert_eq!(value("min(1.0, 2)"), Ok(1.0));
    assert_eq!(value("max(2, 1)"), Ok(2.0));
    // The language gave 1 for max(NaN, 1.0) and NaN for max(1.0, NaN).
    for expression in [
        "max(0.0 / 0.0, 1.0)",
        "max(1.0, 0.0 / 0.0)",
        "min(0.0 / 0.0, 1.0)",
        "min(1, 0.0 / 0.0)",
        "item(maximum(0.0 / 0.0, 1.0))",
        "item(minimum(1.0, 0.0 / 0.0))",
    ] {
        assert_eq!(
            value(&format!("if is_nan({expression}) {{ 1.0 }} else {{ 0.0 }}")),
            Ok(1.0),
            "{expression}"
        );
    }
}

#[test]
fn max_of_a_tensor_and_a_number_is_refused_and_the_axis_has_its_own_name() {
    // `max(x, 1)` was the largest value along axis 1, [[2], [4]], where a reader of
    // `max(2, 1)` expects the larger of the two.
    for body in [
        "max(x, 1)",
        "max(x, 2.5)",
        "max(1, x)",
        "min(x, 1)",
        "min(x)",
    ] {
        let error = loss_failure(body);
        assert_eq!(error.code(), "EL-SCRIPT-023", "{body}: {}", error.report());
        let hint = &error.report().hint;
        assert!(
            hint.contains("maximum(") || hint.contains("minimum("),
            "{body}: {hint}"
        );
    }
    assert!(
        loss_failure("max(x, 1)")
            .report()
            .hint
            .contains("max_axis(")
    );
    assert_eq!(loss_values("max_axis(x, 1)"), [2.0, 4.0]);
    assert_eq!(loss_values("max_axis(x, -2)"), [3.0, 4.0]);
    assert_eq!(loss_values("max(x)"), [4.0]);
    assert_eq!(loss_values("maximum(x, 2.5)"), [2.5, 2.5, 3.0, 4.0]);
}

#[test]
fn a_number_is_no_truth_value_and_neither_is_a_tensor() {
    // A number written in the condition is refused while the script is read.
    assert_eq!(value("if 1 { 1.0 } else { 0.0 }"), refused("EL-SCRIPT-002"));
    assert_eq!(
        value("let n = 1;\n    if n { 1.0 } else { 0.0 }"),
        refused("EL-SCRIPT-005")
    );
    assert_eq!(
        value("if scalar(1) { 1.0 } else { 0.0 }"),
        refused("EL-SCRIPT-005")
    );
    assert_eq!(
        value("let n = 2;\n    if 1 > 0 && n { 1.0 } else { 0.0 }"),
        refused("EL-SCRIPT-005")
    );
}

#[test]
fn a_whole_number_given_to_a_function_of_numbers_with_a_point_gets_a_hint() {
    // `log(100)` named only `log(tensor)`.
    for (expression, written) in [("log(100)", "log(100.0)"), ("sqrt(4)", "sqrt(4.0)")] {
        let mut schedule = instance(
            &format!("fn learning_rate(step, total_steps) {{\n    {expression}\n}}"),
            BlockKind::Schedule,
        );
        let at = SchedulePoint {
            step: 0,
            total_steps: 1,
        };
        assert!(schedule.learning_rate(&mut RefOps::new(0), &at).is_err());
        let error = schedule.last_error().expect("the error is kept");
        assert_eq!(error.code(), "EL-SCRIPT-005", "{}", error.report());
        assert!(
            error.report().hint.contains("with a point"),
            "{expression}: {}",
            error.report()
        );
        assert!(value(written).is_ok(), "{written}");
    }
}

/// Every name that works on numbers and on tensors, with the same operation once on
/// numbers and once on a tensor holding the first number: both give the same value, or
/// one of them is refused with an error. A value that differs silently is a failure.
const BOTH_WAYS: &[(&str, &str, &str)] = &[
    ("+", "2.5 + 0.25", "item(scalar(2.5) + 0.25)"),
    ("-", "2.5 - 0.25", "item(scalar(2.5) - 0.25)"),
    ("- (sign)", "-(2.5)", "item(-scalar(2.5))"),
    ("*", "2.5 * 4", "item(scalar(2.5) * 4)"),
    ("/", "1.0 / 2", "item(scalar(1.0) / 2)"),
    ("/ (whole)", "1 / 2", "item(scalar(1) / 2)"),
    ("%", "7 % 3", "item(scalar(7) % 3)"),
    ("% (negative)", "-7 % 3", "item(scalar(-7) % 3)"),
    ("**", "2.0 ** 3", "item(scalar(2.0) ** 3)"),
    ("^", "2 ^ 3", "item(scalar(2) ^ 3)"),
    (
        "==",
        "if 2.5 == 2.5 { 1.0 } else { 0.0 }",
        "if scalar(2.5) == 2.5 { 1.0 } else { 0.0 }",
    ),
    (
        "!=",
        "if 2.5 != 1 { 1.0 } else { 0.0 }",
        "if scalar(2.5) != 1 { 1.0 } else { 0.0 }",
    ),
    (
        ">",
        "if 2.5 > 1 { 1.0 } else { 0.0 }",
        "if scalar(2.5) > 1 { 1.0 } else { 0.0 }",
    ),
    (
        "<",
        "if 2.5 < 1 { 1.0 } else { 0.0 }",
        "if scalar(2.5) < 1 { 1.0 } else { 0.0 }",
    ),
    (
        ">=",
        "if 2.5 >= 1 { 1.0 } else { 0.0 }",
        "if scalar(2.5) >= 1 { 1.0 } else { 0.0 }",
    ),
    (
        "<=",
        "if 2.5 <= 1 { 1.0 } else { 0.0 }",
        "if scalar(2.5) <= 1 { 1.0 } else { 0.0 }",
    ),
    (
        "if",
        "let n = 2.5; if n { 1.0 } else { 0.0 }",
        "let t = scalar(2.5); if t { 1.0 } else { 0.0 }",
    ),
    (
        "&&",
        "let n = 2.5; if true && n { 1.0 } else { 0.0 }",
        "let t = scalar(2.5); if true && t { 1.0 } else { 0.0 }",
    ),
    (
        "||",
        "let n = 2.5; if false || n { 1.0 } else { 0.0 }",
        "let t = scalar(2.5); if false || t { 1.0 } else { 0.0 }",
    ),
    (
        "!",
        "let n = 2.5; if !n { 1.0 } else { 0.0 }",
        "let t = scalar(2.5); if !t { 1.0 } else { 0.0 }",
    ),
    ("abs", "abs(-2.5)", "item(abs(scalar(-2.5)))"),
    ("exp", "exp(0.5)", "item(exp(scalar(0.5)))"),
    ("log", "log(100.0)", "item(log(scalar(100.0)))"),
    ("ln", "ln(100.0)", "item(ln(scalar(100.0)))"),
    ("log10", "log10(100.0)", "item(log10(scalar(100.0)))"),
    ("sqrt", "sqrt(2.0)", "item(sqrt(scalar(2.0)))"),
    ("tanh", "tanh(0.5)", "item(tanh(scalar(0.5)))"),
    ("round", "round(-2.5)", "item(round(scalar(-2.5)))"),
    ("floor", "floor(-2.5)", "item(floor(scalar(-2.5)))"),
    ("ceiling", "ceiling(-2.5)", "item(ceiling(scalar(-2.5)))"),
    ("max", "max(2.5, 1)", "item(max(scalar(2.5), 1))"),
    ("max (two)", "max(2.5, 1.5)", "item(max(scalar(2.5), 1.5))"),
    ("min", "min(2.5, 1)", "item(min(scalar(2.5), 1))"),
    (
        "maximum",
        "item(maximum(2.5, 1))",
        "item(maximum(scalar(2.5), 1))",
    ),
    (
        "minimum",
        "item(minimum(2.5, 1))",
        "item(minimum(scalar(2.5), 1))",
    ),
    ("neg", "neg(2.5)", "item(neg(scalar(2.5)))"),
    ("square", "square(2.5)", "item(square(scalar(2.5)))"),
    ("sigmoid", "sigmoid(0.5)", "item(sigmoid(scalar(0.5)))"),
    ("relu", "relu(-2.5)", "item(relu(scalar(-2.5)))"),
    ("gelu", "gelu(0.5)", "item(gelu(scalar(0.5)))"),
    ("sum", "sum(2.5)", "item(sum(scalar(2.5)))"),
    ("mean", "mean(2.5)", "item(mean(scalar(2.5)))"),
    ("scale", "scale(2.5, 2)", "item(scale(scalar(2.5), 2))"),
];

#[test]
fn every_name_means_the_same_for_a_number_and_a_tensor_or_is_refused() {
    let mut table = String::from("| name | number | tensor |\n|---|---|---|\n");
    for (name, number, tensor) in BOTH_WAYS {
        let (of_number, of_tensor) = (value(number), value(tensor));
        table.push_str(&format!("| {name} | {of_number:?} | {of_tensor:?} |\n"));
        if let (Ok(one), Ok(other)) = (&of_number, &of_tensor) {
            assert!(
                (one - other).abs() <= 4.0 * f32::EPSILON * one.abs().max(1.0),
                "{name}: {one} for numbers, {other} for a tensor"
            );
        }
    }
    println!("{table}");
    // Where the meaning would differ, the side that differs is refused.
    let row = |name: &str| BOTH_WAYS.iter().find(|row| row.0 == name).copied();
    for (name, number, tensor) in [
        ("/ (whole)", Some("EL-SCRIPT-022"), None),
        ("% (negative)", Some("EL-SCRIPT-023"), Some("EL-SCRIPT-005")),
        ("^", Some("EL-SCRIPT-023"), Some("EL-SCRIPT-005")),
        ("max", None, Some("EL-SCRIPT-023")),
        ("min", None, Some("EL-SCRIPT-023")),
        (">", None, Some("EL-SCRIPT-023")),
        ("if", Some("EL-SCRIPT-005"), Some("EL-SCRIPT-005")),
        ("round", None, Some("EL-SCRIPT-005")),
        ("log10", None, Some("EL-SCRIPT-005")),
    ] {
        let (_, of_number, of_tensor) = row(name).expect("the row exists");
        if let Some(code) = number {
            assert_eq!(value(of_number), refused(code), "{name} for numbers");
        }
        if let Some(code) = tensor {
            assert_eq!(value(of_tensor), refused(code), "{name} for a tensor");
        }
    }
}

#[test]
fn the_table_covers_every_function_that_also_works_on_numbers() {
    // A function of the reference that gives a number for numbers has a row above.
    for entry in easylabs_script::SCRIPT_FUNCTIONS {
        let name = entry.name;
        for call in [format!("{name}(2.5)"), format!("{name}(2.5, 1.5)")] {
            let gives_number = value(&format!(
                "let v = {call}; if type_of(v) == \"f64\" || type_of(v) == \"i64\" {{ 1.0 }} \
                 else {{ 0.0 }}"
            ));
            if gives_number == Ok(1.0) {
                assert!(
                    BOTH_WAYS.iter().any(|row| row.0 == name),
                    "{name} works on numbers and needs a row"
                );
            }
        }
    }
    for rule in easylabs_script::NUMBER_RULES {
        for name in rule.names {
            assert!(
                BOTH_WAYS
                    .iter()
                    .any(|row| row.0.split(' ').next() == Some(name)),
                "{name} of the number rules needs a row"
            );
        }
    }
}

/// A value, or the code of the error.
type Expected = Result<f32, &'static str>;

/// What each row of [`BOTH_WAYS`] gives, for numbers and for a tensor: a value or the code
/// it is refused with. A row that starts to work, or stops working, on either side fails
/// here, not only a row whose two values differ.
const OUTCOMES: &[(&str, Expected, Expected)] = &[
    ("+", Ok(2.75), Ok(2.75)),
    ("-", Ok(2.25), Ok(2.25)),
    ("- (sign)", Ok(-2.5), Ok(-2.5)),
    ("*", Ok(10.0), Ok(10.0)),
    ("/", Ok(0.5), Ok(0.5)),
    ("/ (whole)", Err("EL-SCRIPT-022"), Ok(0.5)),
    ("%", Ok(1.0), Err("EL-SCRIPT-005")),
    ("% (negative)", Err("EL-SCRIPT-023"), Err("EL-SCRIPT-005")),
    ("**", Ok(8.0), Err("EL-SCRIPT-005")),
    ("^", Err("EL-SCRIPT-023"), Err("EL-SCRIPT-005")),
    ("==", Ok(1.0), Err("EL-SCRIPT-023")),
    ("!=", Ok(1.0), Err("EL-SCRIPT-023")),
    (">", Ok(1.0), Err("EL-SCRIPT-023")),
    ("<", Ok(0.0), Err("EL-SCRIPT-023")),
    (">=", Ok(1.0), Err("EL-SCRIPT-023")),
    ("<=", Ok(0.0), Err("EL-SCRIPT-023")),
    ("if", Err("EL-SCRIPT-005"), Err("EL-SCRIPT-005")),
    ("&&", Err("EL-SCRIPT-005"), Err("EL-SCRIPT-005")),
    ("||", Err("EL-SCRIPT-005"), Err("EL-SCRIPT-005")),
    ("!", Err("EL-SCRIPT-005"), Err("EL-SCRIPT-005")),
    ("abs", Ok(2.5), Ok(2.5)),
    ("exp", Ok(1.648_721_2), Ok(1.648_721_2)),
    ("log", Ok(4.605_170_2), Ok(4.605_170_2)),
    ("ln", Ok(4.605_170_2), Err("EL-SCRIPT-005")),
    ("log10", Ok(2.0), Err("EL-SCRIPT-005")),
    ("sqrt", Ok(SQRT_2), Ok(SQRT_2)),
    ("tanh", Ok(0.462_117_17), Ok(0.462_117_17)),
    ("round", Ok(-3.0), Err("EL-SCRIPT-005")),
    ("floor", Ok(-3.0), Err("EL-SCRIPT-005")),
    ("ceiling", Ok(-2.0), Err("EL-SCRIPT-005")),
    ("max", Ok(2.5), Err("EL-SCRIPT-023")),
    ("max (two)", Ok(2.5), Err("EL-SCRIPT-023")),
    ("min", Ok(1.0), Err("EL-SCRIPT-023")),
    ("maximum", Ok(2.5), Ok(2.5)),
    ("minimum", Ok(1.0), Ok(1.0)),
    ("neg", Err("EL-SCRIPT-005"), Ok(-2.5)),
    ("square", Err("EL-SCRIPT-005"), Ok(6.25)),
    ("sigmoid", Err("EL-SCRIPT-005"), Ok(0.622_459_35)),
    ("relu", Err("EL-SCRIPT-005"), Ok(0.0)),
    ("gelu", Err("EL-SCRIPT-005"), Ok(0.345_731_23)),
    ("sum", Err("EL-SCRIPT-005"), Ok(2.5)),
    ("mean", Err("EL-SCRIPT-005"), Ok(2.5)),
    ("scale", Err("EL-SCRIPT-005"), Ok(5.0)),
];

#[test]
fn every_row_gives_its_own_outcome_on_both_sides() {
    assert_eq!(
        OUTCOMES.iter().map(|row| row.0).collect::<Vec<_>>(),
        BOTH_WAYS.iter().map(|row| row.0).collect::<Vec<_>>(),
        "every row of the table has its outcome"
    );
    let owned = |outcome: Result<f32, &str>| outcome.map_err(str::to_owned);
    for ((name, number, tensor), (_, for_number, for_tensor)) in BOTH_WAYS.iter().zip(OUTCOMES) {
        assert_eq!(
            value(number),
            owned(*for_number),
            "{name} for numbers: {number}"
        );
        assert_eq!(
            value(tensor),
            owned(*for_tensor),
            "{name} for a tensor: {tensor}"
        );
    }
}

/// Numbers at the edges of what the `f32` of a tensor holds, as a script writes them, and
/// whether a tensor takes them: a whole number only if an `f32` holds it exactly (all up
/// to 2^24 in size, and larger ones such as 2^25); a number with a point if an `f32` holds
/// it exactly, also below the normal range (2^-149), or rounds it to a normal number.
const EDGES: &[(&str, Option<f32>)] = &[
    ("16777216", Some(16_777_216.0)),
    ("16777217", None),
    ("-16777217", None),
    ("33554432", Some(33_554_432.0)),
    ("33554434", None),
    ("33554436", Some(33_554_436.0)),
    ("9007199254740993", None),
    ("0.1", Some(0.1)),
    ("16777217.0", Some(16_777_216.0)),
    ("1.1754943508222875e-38", Some(f32::MIN_POSITIVE)),
    ("1e-38", None),
    ("1e-40", None),
    ("1.401298464324817e-45", Some(f32::from_bits(1))),
    ("3.4028234663852886e38", Some(f32::MAX)),
    ("1e39", None),
];

#[test]
fn every_function_that_takes_a_number_takes_the_same_numbers() {
    // Each of these gives the number back, as it became an f32, or is refused.
    let uses = [
        "item(scalar(0.0) + V)",
        "item(V + scalar(0.0))",
        "item(scalar(1.0) * V)",
        "item(V / scalar(1.0))",
        "item(maximum(scalar(-1.0 / 0.0), V))",
        "item(minimum(V, scalar(1.0 / 0.0)))",
        "item(scale(scalar(1.0), V))",
        "item(choose(greater(scalar(1.0), 0.0), V, scalar(0.0)))",
    ];
    for (number, became) in EDGES {
        for using in uses {
            let expression = using.replace('V', number);
            let expected = became.ok_or_else(|| "EL-SCRIPT-022".to_owned());
            assert_eq!(value(&expression), expected, "{expression}");
        }
        // A comparison takes the same numbers; two numbers compare as they are.
        let compared = format!("item(cast(equal({number}, {number}), \"f32\"))");
        let expected = became
            .map(|_| 1.0)
            .ok_or_else(|| "EL-SCRIPT-022".to_owned());
        assert_eq!(value(&compared), expected, "{compared}");
        let against = format!("item(cast(greater(scalar(0.0), {number}), \"f32\"))");
        let expected = became
            .map(|became| f32::from(u8::from(0.0 > became)))
            .ok_or_else(|| "EL-SCRIPT-022".to_owned());
        assert_eq!(value(&against), expected, "{against}");
    }
}
