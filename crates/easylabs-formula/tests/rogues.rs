//! Formulas that once gave a wrong number without a word: a step in between left the range
//! of the numbers it was computed in, or a number of the source or of a run could not be
//! held exactly. Each is refused now, with the place in the source where that is known.

mod common;

use common::{block, check_fully, narrow_limits, rates};
use easylabs_api::{BlockKind, RefOps, SchedulePoint};
use easylabs_formula::compile;

const RANGE: &str = "rule: no step of a formula leaves the range of the numbers it is computed in";
const EXACT: &str = "rule: a number of the source or a step count is held exactly or refused";

/// Asserts that the acceptance check refused the formula with `code`.
fn check_refuses(source: &str, kind: BlockKind, code: &str, rule: &str) -> String {
    match check_fully(&block(source, kind)) {
        Err(error) => {
            assert_eq!(error.code(), code, "{rule}: `{source}` refused as {error}");
            error.to_string()
        }
        Ok(report) => panic!("{rule}: `{source}` was accepted: {report:?}"),
    }
}

/// `exp(pred + 100)` passes the largest `f32` on the way; the metric gave 1 for 0.5.
#[test]
fn a_metric_whose_step_in_between_overflows_is_refused() {
    let source = "mean(sigmoid(log(exp(pred + 100)) - 100))";
    let message = check_refuses(source, BlockKind::Metric, "EL-API-310", RANGE);
    assert!(message.contains("column"), "{message}");
}

/// A saturating function after the overflow hides it in the result.
#[test]
fn a_metric_that_saturates_an_overflow_is_refused() {
    check_refuses(
        "mean(tanh(exp(pred + 100)))",
        BlockKind::Metric,
        "EL-API-310",
        RANGE,
    );
}

/// `exp(pred - 110)` falls below the smallest `f32`; the root of it would be about 1e-24,
/// the metric gave 0.
#[test]
fn a_metric_whose_step_in_between_underflows_is_refused() {
    check_refuses(
        "mean(sqrt(exp(pred - 100 - 10)))",
        BlockKind::Metric,
        "EL-API-310",
        RANGE,
    );
}

/// `exp(-800)` is below the smallest `f64`; four roots of it would be exp(-50).
#[test]
fn a_schedule_whose_numbers_underflow_is_refused() {
    let source = "sqrt(sqrt(sqrt(sqrt(exp(-8 * 100))))) + 0 * step";
    let error = compile(source, BlockKind::Schedule, &narrow_limits()).unwrap_err();
    assert_eq!(error.code(), "EL-FORMULA-018", "{RANGE}: {error}");
}

/// A number of the source that is not 0 but too small for `f64`.
#[test]
fn a_number_too_small_to_hold_is_refused() {
    for source in [
        "x * 1e-400",
        "sqrt(sqrt(sqrt(sqrt(1e-400)))) * x",
        "x * 1e-310",
    ] {
        let error = compile(source, BlockKind::Layer, &narrow_limits()).unwrap_err();
        assert_eq!(
            error.code(),
            "EL-FORMULA-005",
            "{EXACT}: `{source}`: {error}"
        );
    }
}

/// A step count beyond 2^53 has no exact `f64`: `total_steps - step` gave 0 for 1.
#[test]
fn a_step_count_without_an_exact_value_is_refused() {
    let block = block("total_steps - step", BlockKind::Schedule);
    let mut schedule = block.build_schedule(&Default::default()).unwrap();
    let last = SchedulePoint {
        step: 1 << 53,
        total_steps: (1 << 53) + 1,
    };
    let refused = schedule.learning_rate(&mut RefOps::new(0), &last);
    assert!(refused.is_err(), "{EXACT}: {refused:?}");
    let exact = SchedulePoint {
        step: (1 << 53) - 1,
        total_steps: 1 << 53,
    };
    assert_eq!(schedule.learning_rate(&mut RefOps::new(0), &exact), Ok(1.0));
}

/// `1 / (8 - step)` divides by 0 at the ninth step: the check runs longer runs than the
/// example and finds it.
#[test]
fn a_schedule_that_breaks_in_a_longer_run_is_refused() {
    let source = "1 / (8 - step)";
    check_refuses(source, BlockKind::Schedule, "EL-API-307", RANGE);
    assert!(rates(&block(source, BlockKind::Schedule), &Default::default(), 8).is_ok());
}
