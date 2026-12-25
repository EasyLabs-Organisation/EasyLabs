//! The reader: what the language means, and where it reports a fault.

mod common;

use common::{apply, assert_close, at, block, block_within, layer_values, limits_of, refused};
use easylabs_api::{BlockKind, Ops, RefOps};
use easylabs_formula::{FormulaError, compile};
use easylabs_ir::SafetyProfile;
use std::collections::BTreeMap;

#[test]
fn operators_bind_as_in_arithmetic() {
    let x = [3.0];
    assert_close(&apply("1 + 2 * x", &x), &[7.0]);
    assert_close(&apply("(1 + 2) * x", &x), &[9.0]);
    assert_close(&apply("-x * 2 + 1", &x), &[-5.0]);
    assert_close(&apply("2 * -x", &x), &[-6.0]);
    assert_close(&apply("x - 1 - 1", &x), &[1.0]);
    assert_close(&apply("x / 2 / 2", &x), &[0.75]);
    assert_close(&apply("-(x - 1)", &x), &[-2.0]);
    assert_close(&apply("- -x", &x), &[3.0]);
    assert_close(&apply("+x", &x), &[3.0]);
    assert_close(&apply("x / -2", &x), &[-1.5]);
    assert_close(&apply("1.5e1 * x", &x), &[45.0]);
    assert_close(&apply("25E-1 * x", &x), &[7.5]);
}

#[test]
fn every_function_computes_what_its_name_says() {
    assert_close(&apply("relu(x)", &[-2.0, 3.0]), &[0.0, 3.0]);
    assert_close(&apply("tanh(x)", &[0.0, 1.0]), &[0.0, 1.0f32.tanh()]);
    assert_close(&apply("sigmoid(x)", &[0.0]), &[0.5]);
    assert_close(&apply("abs(x)", &[-3.0, 2.0]), &[3.0, 2.0]);
    assert_close(&apply("square(x)", &[-3.0]), &[9.0]);
    assert_close(&apply("exp(x)", &[0.0, 1.0]), &[1.0, std::f32::consts::E]);
    assert_close(&apply("log(x)", &[1.0]), &[0.0]);
    assert_close(&apply("sqrt(x)", &[4.0]), &[2.0]);
    assert_close(&apply("min(x, 2)", &[1.0, 3.0]), &[1.0, 2.0]);
    assert_close(&apply("max(x, 2)", &[1.0, 3.0]), &[2.0, 3.0]);
    // A layer may not fold its input (see below): the folds are shown on a loss.
    assert_close(&[loss_of("mean(pred - target)", &[1.0, 3.0])], &[2.0]);
    assert_close(&[loss_of("sum(pred / 2 - target)", &[1.0, 3.0])], &[2.0]);
}

/// The loss `source` of `prediction` against a target of zeros.
fn loss_of(source: &str, prediction: &[f32]) -> f32 {
    let mut ops = RefOps::new(0);
    let count = prediction.len();
    let pred = ops.tensor_f32(&[count], prediction).unwrap();
    let target = ops.tensor_f32(&[count], &vec![0.0; count]).unwrap();
    let mut loss = block(source, BlockKind::Loss)
        .build_loss(&BTreeMap::new())
        .unwrap();
    let result = loss.loss(&mut ops, pred, target).unwrap();
    ops.read(result).unwrap()[0]
}

#[test]
fn parts_without_an_input_are_computed_as_plain_numbers() {
    assert_close(&apply("x * 0 + sigmoid(0)", &[5.0]), &[0.5]);
    assert_close(&apply("x + max(1, 2) * sqrt(16) - mean(3)", &[0.0]), &[5.0]);
    assert_close(&apply("x / (1 + 1)", &[5.0]), &[2.5]);
}

/// `mean` and `sum` fold every number of a tensor, of all positions and sequences. A layer
/// computes each position from that position alone, so that in a causal model no position
/// sees a later one: a layer formula that folds its input is refused when it is read. A
/// fold of numbers and parameters alone stays allowed.
#[test]
fn a_layer_formula_may_not_fold_its_input() {
    let cases = [
        ("x - mean(x)", 5, "mean"),
        ("x / 2 + sum(x)", 9, "sum"),
        ("mean(x)", 1, "mean"),
        ("x * mean(2 * relu(x) + 1)", 5, "mean"),
        ("tanh(x) + sum(sum(x) * 0)", 15, "sum"),
    ];
    for (source, column, function) in cases {
        let error = refused(source, BlockKind::Layer);
        assert_eq!(
            error,
            FormulaError::CombinesPositions {
                position: at(1, column),
                function,
            },
            "{source}"
        );
        assert_eq!(error.code(), "EL-FORMULA-019", "{source}");
    }
    assert_eq!(
        refused("x - mean(x)", BlockKind::Layer).to_string(),
        "line 1, column 5: \"mean\" combines every number of the input x, across all positions \
         and sequences; a layer computes each position from that position alone, so that in a \
         causal model no position sees a later one: in a layer, mean and sum take only numbers \
         and parameters"
    );
    assert_close(
        &apply("param scale = 2\nx * mean(scale) + sum(1) - 1", &[1.0, 3.0]),
        &[2.0, 6.0],
    );
}

#[test]
fn comments_blank_lines_and_line_ends_are_skipped() {
    let source = "# A leaky unit, as taught in the first lesson: f\u{fc}r alle.\r\n\r\n\
                  relu(x)   # the positive part\r\n\t- 0.5 * relu(-x)\r\n";
    assert_close(&apply(source, &[-2.0, 2.0]), &[-1.0, 2.0]);
}

/// Some editors and tools of Windows put a mark of the encoding in front of a text. Nobody sees
/// it, and a formula that was refused for it could not be put right.
#[test]
fn a_mark_of_the_encoding_in_front_is_no_part_of_the_formula() {
    assert_close(&apply("\u{feff}2 * x", &[3.0]), &[6.0]);
    let error = refused("\u{feff}foo", BlockKind::Layer);
    assert_eq!(error.code(), "EL-FORMULA-008");
    assert_eq!(error.position(), Some(at(1, 1)));
    // Anywhere else it is a character like any other.
    let error = refused("x \u{feff}* 2", BlockKind::Layer);
    assert_eq!(error.code(), "EL-FORMULA-004");
}

#[test]
fn a_fault_is_reported_with_line_and_column() {
    let error = refused("# a comment\nx +\n  foo", BlockKind::Layer);
    assert_eq!(error.code(), "EL-FORMULA-008");
    assert_eq!(error.position(), Some(at(3, 3)));
    assert_eq!(
        error.to_string(),
        "line 3, column 3: the name \"foo\" is not known in a formula for a layer; known are: x"
    );

    let error = refused("x +\r\n\trelu(x,\r\n x)", BlockKind::Layer);
    assert_eq!(error.code(), "EL-FORMULA-010");
    assert_eq!(error.position(), Some(at(2, 2)));
}

#[test]
fn incomplete_expressions_say_what_is_missing() {
    let syntax = |source: &str| match refused(source, BlockKind::Layer) {
        FormulaError::Syntax {
            position,
            expected,
            found,
        } => (position, expected, found),
        other => panic!("`{source}`: expected a syntax error, found {other}"),
    };
    let operand = "a number, a name or `(`".to_owned();
    let end = "the end of the formula".to_owned();
    assert_eq!(syntax(""), (at(1, 1), operand.clone(), end.clone()));
    assert_eq!(
        syntax("  \n # only a comment"),
        (at(2, 18), operand.clone(), end.clone())
    );
    assert_eq!(syntax("x +"), (at(1, 4), operand.clone(), end));
    assert_eq!(
        syntax("x * )"),
        (at(1, 5), operand.clone(), "`)`".to_owned())
    );
    assert_eq!(
        syntax("relu()"),
        (at(1, 6), operand.clone(), "`)`".to_owned())
    );
    assert_eq!(syntax("min(x, , 1)"), (at(1, 8), operand, "`,`".to_owned()));
    let operator = "an operator".to_owned();
    assert_eq!(
        syntax("x, 1"),
        (at(1, 2), operator.clone(), "`,`".to_owned())
    );
    assert_eq!(
        syntax("(x, 1)"),
        (at(1, 3), "an operator or `)`".to_owned(), "`,`".to_owned())
    );
    assert_eq!(
        syntax("x 2"),
        (at(1, 3), operator.clone(), "the number 2".to_owned())
    );
    assert_eq!(
        syntax("x x"),
        (at(1, 3), operator, "the name \"x\"".to_owned())
    );
    assert_eq!(
        syntax("relu x"),
        (
            at(1, 6),
            "`(` after the function name \"relu\"".to_owned(),
            "the name \"x\"".to_owned()
        )
    );
}

/// The place is that of the bracket itself, which has to be found, and not the end of the
/// formula, where nothing is wrong.
#[test]
fn a_bracket_without_its_partner_is_named_where_it_stands() {
    for (source, column) in [
        ("(x + 1", 1),
        ("relu(x", 5),
        ("(x + relu(x)", 1),
        ("relu(x + (1", 10),
    ] {
        let error = refused(source, BlockKind::Layer);
        let position = at(1, column);
        assert_eq!(error, FormulaError::NeverClosed { position }, "`{source}`");
        assert_eq!(error.code(), "EL-FORMULA-024");
    }
    for (source, column) in [("x )", 3), ("relu(x))", 8)] {
        let error = refused(source, BlockKind::Layer);
        let position = at(1, column);
        assert_eq!(error, FormulaError::NeverOpened { position }, "`{source}`");
        assert_eq!(error.code(), "EL-FORMULA-025");
    }
}

/// A user interface explains the code in the language of the person and puts these values into
/// the explanation. Whoever adds an error adds its values here.
#[test]
fn an_error_is_data_too_with_every_value_but_its_places() {
    let values = |source: &str, kind| {
        let fault = refused(source, kind).fault();
        let values: Vec<String> = fault
            .values
            .iter()
            .map(|(name, value)| format!("{name}={value}"))
            .collect();
        (fault.code, values.join(" "))
    };
    let long = format!("x{}", " ".repeat(240));
    let many = ["x"; 60].join("+");
    for (source, kind, code, expected) in [
        ("x", BlockKind::Sampler, "001", "kind=sampler"),
        ("x ^ 2", BlockKind::Layer, "004", "character=^"),
        (
            "x + 1e400",
            BlockKind::Layer,
            "005",
            "reason=is too large to compute with text=1e400",
        ),
        ("x + 1000", BlockKind::Layer, "006", "limit=100 value=1000"),
        (
            "x 2",
            BlockKind::Layer,
            "007",
            "expected=an operator found=the number 2",
        ),
        (
            "mean(prd - target)",
            BlockKind::Loss,
            "008",
            "kind=loss known=pred, target name=prd similar=pred",
        ),
        (
            "mean(guess - target)",
            BlockKind::Loss,
            "008",
            "kind=loss known=pred, target name=guess",
        ),
        (
            "relu(x, x)",
            BlockKind::Layer,
            "010",
            "expected=1 found=2 function=relu",
        ),
        (
            "param x = 1\nx",
            BlockKind::Layer,
            "011",
            "name=x reason=has the name of an input, a function or a word of the language",
        ),
        ("x / x", BlockKind::Layer, "012", "input=x"),
        ("x / 0", BlockKind::Layer, "013", "minimum=0.01 value=0"),
        ("x + exp(100)", BlockKind::Layer, "014", ""),
        (
            "mean(target)",
            BlockKind::Loss,
            "015",
            "input=pred kind=loss",
        ),
        ("pred - target", BlockKind::Loss, "016", "kind=loss"),
        ("x * 1e-50", BlockKind::Layer, "017", "value=1e-50"),
        (
            "sqrt(sqrt(sqrt(sqrt(exp(-8 * 100))))) + 0 * step",
            BlockKind::Schedule,
            "018",
            "",
        ),
        ("mean(x)", BlockKind::Layer, "019", "function=mean"),
        (
            "mean(pick(pred, target) - target)",
            BlockKind::Loss,
            "020",
            "",
        ),
        ("mean(pick(pred, 1))", BlockKind::Loss, "021", ""),
        (
            "mean(log_softmax(mean(pred)))",
            BlockKind::Loss,
            "022",
            "found=a single number function=log_softmax",
        ),
        (
            "pick(x, x)",
            BlockKind::Layer,
            "023",
            "function=pick kind=layer",
        ),
        ("(x", BlockKind::Layer, "024", ""),
        ("x)", BlockKind::Layer, "025", ""),
        (
            long.as_str(),
            BlockKind::Layer,
            "002",
            "bytes=241 limit=240",
        ),
        (many.as_str(), BlockKind::Layer, "003", "limit=55"),
    ] {
        let found = values(source, kind);
        let code = format!("EL-FORMULA-{code}");
        assert_eq!(found, (code, expected.to_owned()), "`{source}`");
    }
    // The list of the functions is long; the name is what the explanation needs.
    let unknown = refused("gelu(x)", BlockKind::Layer).fault();
    assert_eq!(unknown.code, "EL-FORMULA-009");
    assert_eq!(unknown.values["name"], "gelu");
    assert_eq!(unknown.values["similar"], "relu");
}

#[test]
fn numbers_are_read_strictly() {
    let reason = |source: &str| match refused(source, BlockKind::Layer) {
        FormulaError::InvalidNumber {
            position,
            text,
            reason,
        } => (position, text, reason),
        other => panic!("`{source}`: expected an invalid number, found {other}"),
    };
    assert_eq!(
        reason("x + 2."),
        (
            at(1, 5),
            "2.".to_owned(),
            "needs a digit after its decimal point"
        )
    );
    assert_eq!(
        reason("x * 2x"),
        (
            at(1, 5),
            "2".to_owned(),
            "is followed directly by a letter, a digit or a point; an operator is missing"
        )
    );
    assert_eq!(reason("1.2.3 * x").1, "1.2");
    assert_eq!(reason("1e5x").1, "1e5");
    assert_eq!(
        reason("x + 1e400"),
        (at(1, 5), "1e400".to_owned(), "is too large to compute with")
    );
    assert_eq!(refused(".5 * x", BlockKind::Layer).code(), "EL-FORMULA-004");
}

#[test]
fn only_ascii_is_part_of_the_language() {
    let error = refused("x + \u{e4}", BlockKind::Layer);
    assert_eq!(
        error,
        FormulaError::UnexpectedCharacter {
            position: at(1, 5),
            character: '\u{e4}',
        }
    );
    assert_eq!(
        error.to_string(),
        "line 1, column 5: the character '\u{e4}' cannot be used in a formula"
    );
    assert_eq!(
        refused("# \u{e4}\u{f6}\n \u{d7}", BlockKind::Layer).position(),
        Some(at(2, 2))
    );
}

#[test]
fn names_are_known_per_kind_of_block() {
    let unknown = |source: &str, kind| {
        let error = refused(source, kind);
        assert_eq!(error.code(), "EL-FORMULA-008", "`{source}`: {error}");
        error.to_string()
    };
    assert!(unknown("pred", BlockKind::Layer).ends_with("known are: x"));
    assert!(unknown("x", BlockKind::Loss).ends_with("known are: pred, target"));
    assert!(unknown("x", BlockKind::Metric).ends_with("known are: pred, target"));
    assert!(unknown("lr * x", BlockKind::Schedule).ends_with("known are: step, total_steps, lr"));
    assert!(unknown("lr * x", BlockKind::Layer).starts_with("line 1, column 1: the name \"lr\""));
    assert!(
        unknown("param scale = 2\nx * scal", BlockKind::Layer).ends_with("known are: x, scale")
    );
    assert_eq!(
        refused("gelu(x)", BlockKind::Layer).to_string(),
        "line 1, column 1: \"gelu\" is not a function; the functions are relu, tanh, sigmoid, \
         abs, square, exp, log, sqrt, min, max, mean, sum"
    );
    assert_eq!(refused("x(2)", BlockKind::Layer).code(), "EL-FORMULA-007");
}

#[test]
fn a_formula_cannot_be_an_optimizer_a_sampler_or_a_data_step() {
    for kind in [
        BlockKind::Optimizer,
        BlockKind::Sampler,
        BlockKind::DataStep,
    ] {
        let error = refused("x", kind);
        assert_eq!(error, FormulaError::UnsupportedKind { kind });
        assert_eq!(error.code(), "EL-FORMULA-001");
        assert_eq!(error.position(), None);
    }
}

#[test]
fn deep_nesting_and_long_chains_do_not_exhaust_the_stack() {
    let free = limits_of(SafetyProfile::Free);
    let depth = 200_000;
    let nested = format!("{}x{}", "(".repeat(depth), ")".repeat(depth));
    let block = block_within(&nested, BlockKind::Layer, &free);
    assert_close(
        &layer_values(&block, &BTreeMap::new(), &[1.5]).unwrap(),
        &[1.5],
    );

    let negated = format!("{}x", "-".repeat(depth));
    let block = block_within(&negated, BlockKind::Layer, &free);
    assert_close(
        &layer_values(&block, &BTreeMap::new(), &[1.5]).unwrap(),
        &[1.5],
    );

    let unclosed = "(".repeat(depth);
    let error = compile(&unclosed, BlockKind::Layer, &free).unwrap_err();
    assert_eq!(error.position(), Some(at(1, depth as u32 + 1)));

    let terms = 20_000;
    let chain = format!("x{}", " + x".repeat(terms - 1));
    let block = block_within(&chain, BlockKind::Layer, &free);
    assert_close(
        &layer_values(&block, &BTreeMap::new(), &[0.5]).unwrap(),
        &[terms as f32 * 0.5],
    );
}
