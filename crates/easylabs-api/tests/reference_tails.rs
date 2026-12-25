//! Far out in their tails, sigmoid and GELU give small numbers with their relative
//! precision instead of 0, so that a logarithm or a ratio of them stays right.

use easylabs_api::{Ops, RefOps};

fn apply(
    input: f32,
    function: fn(&mut RefOps, easylabs_api::TensorHandle) -> easylabs_api::TensorHandle,
) -> f32 {
    let mut ops = RefOps::new(0);
    let x = ops.scalar(input).unwrap();
    let result = function(&mut ops, x);
    ops.item(result).unwrap()
}

fn assert_relative(found: f32, expected: f64, tolerance: f64, what: &str) {
    let error = (f64::from(found) - expected).abs() / expected.abs();
    assert!(
        error <= tolerance,
        "{what}: {found} vs {expected}, relative error {error}"
    );
}

#[test]
fn the_sigmoid_of_a_large_negative_number_is_small_not_zero() {
    // sigmoid(-90) = 8.19e-40, a subnormal f32; exp(90) does not fit an f32.
    let found = apply(-90.0, |ops, x| ops.sigmoid(x).unwrap());
    assert_relative(found, 8.194_012_623_990_515e-40, 1e-4, "sigmoid(-90)");
    let logarithm = apply(-90.0, |ops, x| {
        let share = ops.sigmoid(x).unwrap();
        ops.log(share).unwrap()
    });
    assert!(
        (logarithm + 90.0).abs() < 1e-3,
        "log(sigmoid(-90)) = {logarithm}"
    );
    // The other side and the middle.
    assert_eq!(apply(90.0, |ops, x| ops.sigmoid(x).unwrap()), 1.0);
    assert_eq!(apply(0.0, |ops, x| ops.sigmoid(x).unwrap()), 0.5);
    assert_relative(
        apply(-2.0, |ops, x| ops.sigmoid(x).unwrap()),
        0.119_202_922_022_117_57,
        1e-6,
        "sigmoid(-2)",
    );
}

#[test]
fn gelu_keeps_its_relative_precision_in_the_negative_tail() {
    // x * Phi(x), with Phi the normal distribution function, from tables.
    for (x, expected) in [
        (-10.0f32, -7.619_853_024_160_47e-23),
        (-5.0, -1.433_257_859_395_969_5e-6),
        (-3.0, -4.049_694_094_890_3e-3),
        (-1.0, -0.158_655_253_931_457_07),
        (0.5, 0.345_731_230_637_006_56),
        (2.0, 1.954_499_736_103_641_6),
    ] {
        let found = apply(x, |ops, x| ops.gelu(x).unwrap());
        assert_relative(found, expected, 1e-6, &format!("gelu({x})"));
    }
}
