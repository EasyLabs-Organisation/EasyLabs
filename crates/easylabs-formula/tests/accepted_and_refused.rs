//! Six formulas that are accepted and probed and fourteen that are refused, under narrow
//! limits.

mod common;

use common::{at, block, check_fully, refused};
use easylabs_api::{BlockKind, GradientCheck};
use easylabs_formula::FormulaError;

const VALID: [&str; 6] = [
    "x",
    "x + 0.2 * tanh(x)",
    "relu(x)-0.2*relu(-x)",
    "x/(2)",
    "tanh(x + 0.4 * square(x))",
    "x*0+sigmoid(1)",
];

#[test]
fn the_six_valid_formulas_pass_the_acceptance_check_with_their_gradient() {
    for source in VALID {
        let report = check_fully(&block(source, BlockKind::Layer))
            .unwrap_or_else(|error| panic!("`{source}` was refused: {error}"));
        assert_eq!(
            report.gradient,
            GradientCheck::Passed { points: 3 },
            "{source}"
        );
    }
}

#[test]
fn the_fourteen_denied_formulas_are_refused_with_code_and_position() {
    let denied = [
        ("__import__(x)", "EL-FORMULA-009", Some(at(1, 1))),
        ("x.real", "EL-FORMULA-004", Some(at(1, 2))),
        ("x[0]", "EL-FORMULA-004", Some(at(1, 2))),
        ("lambda x: x", "EL-FORMULA-008", Some(at(1, 1))),
        ("x / x", "EL-FORMULA-012", Some(at(1, 3))),
        ("x/0", "EL-FORMULA-013", Some(at(1, 2))),
        ("x**2", "EL-FORMULA-007", Some(at(1, 3))),
        ("x;1", "EL-FORMULA-004", Some(at(1, 2))),
        ("x//2", "EL-FORMULA-007", Some(at(1, 3))),
        ("relu(x, x)", "EL-FORMULA-010", Some(at(1, 1))),
        ("x + 1000", "EL-FORMULA-006", Some(at(1, 5))),
        ("2.0", "EL-FORMULA-015", None),
        ("x / 0.00001", "EL-FORMULA-013", Some(at(1, 3))),
        ("relu(x=x)", "EL-FORMULA-007", Some(at(1, 7))),
    ];
    for (source, code, position) in denied {
        let error = refused(source, BlockKind::Layer);
        assert_eq!(error.code(), code, "`{source}`: {error}");
        assert_eq!(error.position(), position, "`{source}`: {error}");
    }
}

#[test]
fn the_denials_say_what_is_wrong() {
    assert_eq!(
        refused("x + 1000", BlockKind::Layer).to_string(),
        "line 1, column 5: the number 1000 is outside the range from -100 to 100 that this \
         project allows"
    );
    assert_eq!(
        refused("x / x", BlockKind::Layer).to_string(),
        "line 1, column 3: the divisor depends on the input \"x\"; a formula divides only by \
         numbers and parameters, so that no input can make it divide by zero"
    );
    assert_eq!(
        refused("x / 0.00001", BlockKind::Layer).to_string(),
        "line 1, column 3: the divisor is 0.00001; this project needs a divisor that is at \
         least 0.01 away from zero"
    );
    assert_eq!(
        refused("relu(x, x)", BlockKind::Layer),
        FormulaError::ArgumentCount {
            position: at(1, 1),
            function: "relu",
            expected: 1,
            found: 2,
        }
    );
    assert_eq!(
        refused("2.0", BlockKind::Layer).to_string(),
        "a formula for a layer has to use the input \"x\""
    );
}
