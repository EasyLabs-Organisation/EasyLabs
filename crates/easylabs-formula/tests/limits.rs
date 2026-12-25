//! The bounds of a formula come from the limits of the project, not from the code.

mod common;

use common::{at, limits_of, narrow_limits, refused};
use easylabs_api::BlockKind;
use easylabs_formula::{FormulaError, compile};
use easylabs_ir::{FormulaLimits, SafetyProfile};

/// `x + x + ...` with this many `x`.
fn chain(terms: usize) -> String {
    format!("x{}", "+x".repeat(terms - 1))
}

#[test]
fn a_source_longer_than_the_limit_is_refused_before_it_is_read() {
    let padded = |bytes: usize| format!("x{}", " ".repeat(bytes - 1));
    assert!(compile(&padded(240), BlockKind::Layer, &narrow_limits()).is_ok());
    let error = refused(&padded(241), BlockKind::Layer);
    assert_eq!(
        error,
        FormulaError::TooLong {
            bytes: 241,
            limit: 240,
        }
    );
    assert_eq!(error.code(), "EL-FORMULA-002");
    assert_eq!(
        error.to_string(),
        "the formula is 241 bytes long, this project allows 240"
    );
    assert_eq!(
        refused(&"\u{e4}".repeat(121), BlockKind::Layer).code(),
        "EL-FORMULA-002"
    );
}

#[test]
fn an_expression_with_more_parts_than_the_limit_is_refused() {
    assert!(compile(&chain(28), BlockKind::Layer, &narrow_limits()).is_ok());
    let error = refused(&chain(29), BlockKind::Layer);
    assert_eq!(error.code(), "EL-FORMULA-003");
    assert_eq!(
        error.to_string(),
        "line 1, column 57: the formula has more than 55 parts, the limit of this project"
    );

    let none = FormulaLimits {
        max_nodes: 0,
        ..narrow_limits()
    };
    let error = compile("x", BlockKind::Layer, &none).unwrap_err();
    assert_eq!(
        error,
        FormulaError::TooManyNodes {
            position: at(1, 1),
            limit: 0,
        }
    );
}

#[test]
fn numbers_are_bound_by_the_largest_constant_of_the_project() {
    assert!(compile("x + 100", BlockKind::Layer, &narrow_limits()).is_ok());
    assert!(compile("x - 100.0", BlockKind::Layer, &narrow_limits()).is_ok());
    assert_eq!(
        refused("x + 100.5", BlockKind::Layer).code(),
        "EL-FORMULA-006"
    );
    assert_eq!(
        refused("x * -1e3", BlockKind::Layer).position(),
        Some(at(1, 6))
    );
    assert!(compile("x / 0.01", BlockKind::Layer, &narrow_limits()).is_ok());
    assert_eq!(
        refused("x / 0.009", BlockKind::Layer).code(),
        "EL-FORMULA-013"
    );
    assert_eq!(
        refused("x / (1 - 1)", BlockKind::Layer).code(),
        "EL-FORMULA-013"
    );

    let no_numbers = FormulaLimits {
        max_constant: 0,
        ..narrow_limits()
    };
    assert!(compile("x * 0", BlockKind::Layer, &no_numbers).is_ok());
    assert!(compile("x + 1", BlockKind::Layer, &no_numbers).is_err());
    assert!(compile("x / 1", BlockKind::Layer, &no_numbers).is_err());
}

#[test]
fn the_profiles_decide_what_a_formula_may_state() {
    let learning = limits_of(SafetyProfile::Learning);
    let free = limits_of(SafetyProfile::Free);
    let warmup = "lr * min(1, (step + 1) / 4000)";
    assert!(compile(warmup, BlockKind::Schedule, &learning).is_ok());
    assert!(compile(warmup, BlockKind::Schedule, &narrow_limits()).is_err());
    assert!(compile(&chain(150), BlockKind::Layer, &learning).is_err());
    assert!(compile(&chain(150), BlockKind::Layer, &free).is_ok());
    assert!(compile("x * 2000000000", BlockKind::Layer, &learning).is_err());
    assert!(compile("x * 2000000000", BlockKind::Layer, &free).is_ok());
}

#[test]
fn a_part_made_of_numbers_that_is_not_finite_is_refused_when_the_formula_is_read() {
    let error = refused("x + log(0)", BlockKind::Layer);
    assert_eq!(error, FormulaError::NotFinite { position: at(1, 5) });
    assert_eq!(
        error.to_string(),
        "line 1, column 5: this part of the formula gives a value that is not a finite number"
    );
    assert_eq!(
        refused("x * sqrt(-1)", BlockKind::Layer).code(),
        "EL-FORMULA-014"
    );
    assert_eq!(
        refused("x * exp(100)", BlockKind::Layer).position(),
        Some(at(1, 5))
    );
    assert_eq!(
        refused(
            "x + 100 * 100 * 100 * 100 * 100 * 100 * 100 * 100 * 100 * 100 * 100 * 100 * 100 \
                 * 100 * 100 * 100 * 100 * 100 * 100 * 100",
            BlockKind::Layer
        )
        .code(),
        "EL-FORMULA-014"
    );
}
