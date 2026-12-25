//! A function means the same for a single number as for a tensor.

mod common;

use common::*;
use easylabs_api::{BlockKind, Loss, RefOps, Schedule, SchedulePoint};

/// What `expression` gives for a single number: the learning rate a schedule returns with
/// it.
fn number_of(expression: &str) -> f32 {
    let mut schedule = instance(
        &format!("fn learning_rate(step, total_steps) {{\n    {expression}\n}}"),
        BlockKind::Schedule,
    );
    let mut ops = RefOps::new(0);
    let at = SchedulePoint {
        step: 0,
        total_steps: 1,
    };
    match schedule.learning_rate(&mut ops, &at) {
        Ok(rate) => rate,
        Err(error) => panic!(
            "{expression}: {error}: {:?}",
            schedule
                .last_error()
                .map(|error| format!("{} {}", error.code(), error.report()))
        ),
    }
}

/// What `log` gives for a tensor holding `value`.
fn tensor_log(value: f32) -> f32 {
    let mut loss = instance(
        "fn loss(prediction, target) {\n    mean(log(prediction))\n}",
        BlockKind::Loss,
    );
    let mut ops = RefOps::new(0);
    let values = tensor(&mut ops, &[1], &[value]);
    let result = loss.loss(&mut ops, values, values).expect("the loss runs");
    read(&mut ops, result)[0]
}

#[test]
fn log_is_the_natural_logarithm_of_a_number_and_of_a_tensor() {
    let natural = 100.0_f32.ln();
    let of_tensor = tensor_log(100.0);
    let of_number = number_of("log(100.0)");
    assert!((of_tensor - natural).abs() < 1e-5, "{of_tensor}");
    assert!(
        (of_number - natural).abs() < 1e-5,
        "log(100.0) is {of_number} for a number and {of_tensor} for a tensor"
    );
}

#[test]
fn the_logarithm_to_base_ten_has_its_own_name() {
    let of_number = number_of("log10(100.0)");
    assert!((of_number - 2.0).abs() < 1e-6, "{of_number}");
    // `ln` and the logarithm to a stated base stay as the language has them.
    let natural = number_of("ln(100.0)");
    assert!((natural - 100.0_f32.ln()).abs() < 1e-5, "{natural}");
    let to_base_two = number_of("log(8.0, 2.0)");
    assert!((to_base_two - 3.0).abs() < 1e-6, "{to_base_two}");
}
