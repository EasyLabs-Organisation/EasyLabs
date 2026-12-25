//! Where a number meets a tensor it becomes an `f32`, once. A number that is not 0 but
//! becomes 0 there is refused at its place in the source, instead of silently changing
//! the formula.

mod common;

use common::{at, block, block_within, layer_values, limits_of, narrow_limits, rates, refused};
use easylabs_api::{BlockError, BlockKind};
use easylabs_formula::compile;
use easylabs_ir::SafetyProfile;
use std::collections::BTreeMap;

#[test]
fn a_number_that_vanishes_where_it_meets_a_tensor_is_refused() {
    let error = refused("x * 1e-50", BlockKind::Layer);
    assert_eq!(error.code(), "EL-FORMULA-017", "{error}");
    assert_eq!(error.position(), Some(at(1, 3)));
    assert!(error.to_string().contains("1e-50"), "{error}");
    assert_eq!(
        refused("x * 1e-46", BlockKind::Layer).code(),
        "EL-FORMULA-017"
    );

    // The smallest numbers an f32 still holds, and 0 itself, stay allowed.
    for source in ["x * 1e-44", "x * 1e-30", "x * 0", "x + 0 * 1e-50"] {
        assert!(
            compile(source, BlockKind::Layer, &narrow_limits()).is_ok(),
            "{source}"
        );
    }
}

#[test]
fn a_learning_rate_that_vanishes_is_refused() {
    let schedule = block("1e-50 * (step + 1)", BlockKind::Schedule);
    match rates(&schedule, &BTreeMap::new(), 1).unwrap_err() {
        BlockError::Source { message, .. } => assert!(message.contains("1e-50"), "{message}"),
        other => panic!("expected a fault at a place in the source, got {other:?}"),
    }
}

#[test]
fn numbers_round_once_where_they_meet_a_tensor() {
    let limits = limits_of(SafetyProfile::Standard);
    let values = |source: &str| {
        let block = block_within(source, BlockKind::Layer, &limits);
        layer_values(&block, &BTreeMap::new(), &[1.0]).unwrap()
    };
    // The numbers alone are computed in f64: 16777217 - 16777216 is 1.
    assert_eq!(values("x * ((16777216 + 1) - 16777216)"), [1.0]);
    // Once x is part of it, every step is an f32, which has no 16777217.
    assert_eq!(values("((x * 16777216) + 1) - 16777216"), [0.0]);
}
