//! Counts beyond the whole numbers of the script language, results the `f32` of a
//! learning rate cannot hold, and sums of the tensor operations that would leave the range
//! of `f32` on the way are refused instead of passed on changed.

mod common;

use common::*;
use easylabs_api::{
    BlockKind, Optimizer, ParamGroup, ParamStep, RefOps, Schedule, SchedulePoint, StepInfo,
};

/// The learning rate a schedule with this body gives at `step` of `total_steps`, or the
/// code it fails with.
fn rate(body: &str, step: u64, total_steps: u64) -> Result<f32, String> {
    let mut schedule = instance(
        &format!("fn learning_rate(step, total_steps) {{\n    {body}\n}}"),
        BlockKind::Schedule,
    );
    let at = SchedulePoint { step, total_steps };
    schedule
        .learning_rate(&mut RefOps::new(0), &at)
        .map_err(|_| match schedule.last_error() {
            Some(error) => error.code().to_owned(),
            None => "no error kept".to_owned(),
        })
}

#[test]
fn a_step_count_beyond_the_whole_numbers_of_the_script_is_refused() {
    // Both counts were cut to 2^63 - 1, so step 2^63 of 2^64 - 1 steps gave 1 instead of
    // about one half.
    let fraction = "step.to_float() / total_steps.to_float()";
    assert_eq!(
        rate(fraction, 1 << 63, u64::MAX),
        Err("EL-SCRIPT-022".to_owned())
    );
    assert_eq!(rate(fraction, 1, 1 << 63), Err("EL-SCRIPT-022".to_owned()));
    assert_eq!(rate(fraction, 5, 10), Ok(0.5));
    let largest = i64::MAX as u64;
    assert_eq!(
        rate(
            "if step == total_steps { 1.0 } else { 0.0 }",
            largest,
            largest
        ),
        Ok(1.0)
    );
}

#[test]
fn a_learning_rate_an_f32_cannot_hold_is_refused() {
    // 1e-50 is below the smallest f32 and became 0, which stops training silently.
    assert_eq!(rate("1e-50", 0, 1), Err("EL-SCRIPT-022".to_owned()));
    assert_eq!(rate("16777217", 0, 1), Err("EL-SCRIPT-022".to_owned()));
    // Too large for f32 stays the error for a result that is not finite.
    assert_eq!(rate("1e39", 0, 1), Err("EL-SCRIPT-016".to_owned()));
    assert_eq!(rate("0.1", 0, 1), Ok(0.1));
    assert_eq!(rate("3", 0, 1), Ok(3.0));
}

#[test]
fn the_step_number_beyond_the_whole_numbers_of_the_script_is_refused() {
    let source =
        "fn step(param, grad, lr) {\n    let at = step_number();\n    param - grad * lr\n}";
    let mut optimizer = instance(source, BlockKind::Optimizer);
    let mut ops = RefOps::new(0);
    let value = tensor(&mut ops, &[1], &[1.0]);
    let param = ParamStep {
        name: "w",
        group: ParamGroup::Weight,
        value,
        gradient: value,
    };
    for (step, code) in [
        (1_u64 << 63, Some("EL-SCRIPT-022")),
        (i64::MAX as u64, None),
    ] {
        let info = StepInfo {
            step,
            learning_rate: 0.5,
        };
        let result = optimizer.step(&mut ops, &param, &info);
        match code {
            Some(code) => {
                assert!(result.is_err(), "step {step}");
                let error = optimizer.last_error().expect("the error is kept");
                assert_eq!(error.code(), code, "{}", error.report());
                // The count is refused before the script runs, whether it reads it or
                // not, so the report has no line of the script; it names the count.
                assert_eq!(error.report().line, None, "{}", error.report());
                assert!(error.report().what.contains("`step`"), "{}", error.report());
            }
            None => assert!(result.is_ok(), "step {step}"),
        }
    }
}

#[test]
fn sums_that_would_leave_the_range_of_f32_on_the_way_are_refused() {
    // Each true result is finite, or the sum itself is too large: before, the reference
    // operations gave infinity for the first three and silently 0 for the normalizations,
    // whose squares 9e38 and 4e38 are beyond f32::MAX, about 3.4028235e38.
    for body in [
        "mean(tensor([2e38, 2e38]))",
        "norm(tensor([1e20]))",
        "sum(tensor([2e38, 2e38]))",
        "mean(tensor([2, 2], [2e38, 2e38, 1.0, 1.0]), 1)",
        "sum(tensor([2, 2], [3e38, 1.0, 3e38, 1.0]), 0)",
        "rms_norm(tensor([1, 2], [3e19, 3e19]), ones([2]), 0.0)",
        "layer_norm(tensor([1, 2], [2e19, -2e19]), ones([2]), zeros([2]), 0.0)",
        // The squares fit, but their mean 1e38 plus epsilon 3.4e38 does not.
        "rms_norm(tensor([1, 2], [1e19, 1e19]), ones([2]), 3.4e38)",
    ] {
        let error = loss_failure(body);
        assert_eq!(error.code(), "EL-SCRIPT-022", "{body}: {}", error.report());
    }
}

#[test]
fn sums_that_stay_in_range_or_start_from_an_infinity_pass() {
    assert_eq!(loss_values("mean(tensor([1e38, 1e38]))"), [1e38]);
    assert_close(&loss_values("norm(tensor([3e18, 4e18]))"), &[5e18]);
    // The positive and the negative values each sum to less than f32::MAX, so no order of
    // adding them leaves the range.
    assert_eq!(loss_values("sum(tensor([3.0e38, -3.0e38, 1.0]))"), [1.0]);
    assert_eq!(loss_values("mean(x, 1)"), [1.5, 3.5]);
    // The mean square is (9 + 16) / 2 = 12.5 times 1e36.
    let root = 12.5_f32.sqrt();
    assert_close(
        &loss_values("rms_norm(tensor([1, 2], [3e18, 4e18]), ones([2]), 0.0)"),
        &[3.0 / root, 4.0 / root],
    );
    // An infinite value makes an infinite mean; that is the true result, not an overflow.
    assert_eq!(
        loss_values("mean(tensor([1.0 / 0.0, 1.0]))"),
        [f32::INFINITY]
    );
}

#[test]
fn the_sigmoid_of_a_large_negative_number_keeps_its_small_value() {
    // sigmoid(-90) = 1 / (1 + e^90) = 8.194012623990515e-40, a subnormal f32; the reference
    // operations compute 1 / (1 + inf) = 0, so the script takes exp(x) below -80.
    let values = loss_values("sigmoid(tensor([-90.0]))");
    let expected = 8.194_012_623_990_515e-40_f64;
    assert!(
        (f64::from(values[0]) - expected).abs() <= 2.0_f64.powi(-149),
        "{values:?}"
    );
}

/// The values agree with `expected` to a few units in the last place of `f32`.
fn assert_close(values: &[f32], expected: &[f32]) {
    assert_eq!(values.len(), expected.len(), "{values:?}");
    for (value, wanted) in values.iter().zip(expected) {
        assert!(
            (value - wanted).abs() <= 4.0 * f32::EPSILON * wanted.abs(),
            "{values:?} against {expected:?}"
        );
    }
}
