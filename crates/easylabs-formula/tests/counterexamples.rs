//! Formulas whose number the reference once confirmed although it was wrong: the
//! reference computed it the same wrong way, or allowed more than the number itself. Each
//! is refused now, as is a schedule whose fault lies between the runs once asked about.
//! Next to them stand formulas of the same make whose number is right, which have to pass.

mod common;

use common::{block, check_fully, narrow_limits};
use easylabs_api::BlockKind;
use easylabs_formula::compile;

/// Asserts that the formula is refused, when it is read or by the acceptance check, and
/// returns the code of the error.
fn assert_refused(source: &str, kind: BlockKind) -> String {
    if let Err(error) = compile(source, kind, &narrow_limits()) {
        return error.code().to_owned();
    }
    match check_fully(&block(source, kind)) {
        Err(error) => error.code().to_owned(),
        Ok(report) => panic!("`{source}` was accepted: {report:?}"),
    }
}

#[test]
fn a_metric_that_loses_its_whole_value_to_a_large_sum_is_refused() {
    // 10^8 is added and taken away again: in f32 the prediction is lost on the way, the
    // metric gives 0 where it should give the mean of the prediction.
    let code = assert_refused(
        "mean((pred + square(square(100))) - square(square(100)))",
        BlockKind::Metric,
    );
    assert_eq!(code, "EL-API-310");
}

#[test]
fn a_metric_whose_value_falls_below_every_number_on_the_way_is_refused() {
    // exp(pred - 800) is 0 in f64 as well; four roots of the true value are about 2e-22.
    for source in [
        "mean(sqrt(sqrt(sqrt(sqrt(exp(pred - 8 * 100))))))",
        "mean(sqrt(sqrt(sqrt(sqrt(sigmoid(pred - 8 * 100))))))",
    ] {
        let code = assert_refused(source, BlockKind::Metric);
        assert_eq!(code, "EL-API-310", "{source}");
    }
}

#[test]
fn a_metric_whose_step_overflows_in_f32_but_not_in_f64_is_refused() {
    // exp(88.722839) is just below the largest f32 in f64, but the argument rounds up in
    // f32 and exp of it is infinite there; tanh hides it in the result.
    let code = assert_refused("mean(tanh(exp(pred * 0 + 88.722839)))", BlockKind::Metric);
    assert_eq!(code, "EL-API-310");
}

#[test]
fn a_schedule_that_loses_a_number_in_f64_is_refused() {
    // 10^16 + 1 is 10^16 in f64: the schedule and a reference computed the same way both
    // give 0 where the rate is 1.
    for source in [
        "(square(square(square(100))) + 1) - square(square(square(100))) + 0 * step",
        "(total_steps + 1) - total_steps",
    ] {
        assert_refused(source, BlockKind::Schedule);
    }
}

#[test]
fn a_schedule_whose_number_is_below_the_smallest_normal_f64_is_refused() {
    // exp(-745) is a subnormal f64 with a single bit: four roots of it are 3.6 % off.
    assert_refused(
        "sqrt(sqrt(sqrt(sqrt(exp(-7 * 100 - 45))))) + 0 * step",
        BlockKind::Schedule,
    );
}

#[test]
fn a_schedule_that_breaks_between_the_runs_once_asked_about_is_refused() {
    // The example runs 8 steps; the step 20 lies beyond its runs of 8, 9 and 17 steps and
    // before the steps a very long run was asked about.
    assert_refused("1 / square(step - 20)", BlockKind::Schedule);
}

#[test]
fn the_same_kinds_of_formula_with_a_right_number_pass() {
    for (source, kind) in [
        ("mean((pred + 100) - 100)", BlockKind::Metric),
        ("mean(sqrt(sqrt(exp(pred - 8 * 10))))", BlockKind::Metric),
        ("mean(tanh(exp(pred * 0 + 80)))", BlockKind::Metric),
        (
            "(square(100) + 1) - square(100) + 0 * step",
            BlockKind::Schedule,
        ),
        ("1 / square(step + 20)", BlockKind::Schedule),
        ("lr * (1 - step / total_steps)", BlockKind::Schedule),
    ] {
        check_fully(&block(source, kind)).unwrap_or_else(|error| panic!("`{source}`: {error}"));
    }
}
