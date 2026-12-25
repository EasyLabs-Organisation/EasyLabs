//! Finite inputs give the finite results they have: the norms and means of very large
//! and very small numbers are computed without their squares or sums leaving the range
//! of `f32`. The expected values are computed here in `f64`.

mod common;

use common::{block_use, tensor_ops::engine_ops};
use easylabs_api::{Ops, RefOps, TensorHandle};

/// The layer norm and the root mean square norm of `row`, in `f64`.
fn expected_norms(row: &[f32], epsilon: f64) -> (Vec<f64>, Vec<f64>) {
    let row: Vec<f64> = row.iter().map(|value| f64::from(*value)).collect();
    norms_of(&row, epsilon)
}

/// The layer norm and the root mean square norm of `row`.
fn norms_of(row: &[f64], epsilon: f64) -> (Vec<f64>, Vec<f64>) {
    let count = row.len() as f64;
    let mean = row.iter().sum::<f64>() / count;
    let variance = row.iter().map(|value| (value - mean).powi(2)).sum::<f64>() / count;
    let layer = row
        .iter()
        .map(|value| (value - mean) / (variance + epsilon).sqrt())
        .collect();
    let square = row.iter().map(|value| value * value).sum::<f64>() / count;
    let root = row
        .iter()
        .map(|value| value / (square + epsilon).sqrt())
        .collect();
    (layer, root)
}

/// Requires every value to be within `relative` of the expected one, relative to it.
fn assert_near(label: &str, found: &[f32], expected: &[f64], relative: f64) {
    assert_eq!(found.len(), expected.len(), "{label}");
    for (place, (found, expected)) in found.iter().zip(expected).enumerate() {
        let error = (f64::from(*found) - expected).abs();
        assert!(
            error <= relative * expected.abs(),
            "{label}: element {place} is {found}, it should be {expected}"
        );
    }
}

/// Both implementations of the tensor operations: the engine and the reference.
fn implementations() -> Vec<(&'static str, Box<dyn Ops>)> {
    vec![
        ("engine", engine_ops(0)),
        ("reference", Box::new(RefOps::new(0))),
    ]
}

fn norms(ops: &mut dyn Ops, row: &[f32], epsilon: f32) -> (Vec<f32>, Vec<f32>) {
    let width = row.len();
    let input = ops.tensor_f32(&[1, width], row).unwrap();
    let gain = ops.full(&[width], 1.0).unwrap();
    let bias = ops.full(&[width], 0.0).unwrap();
    let layer = ops.layer_norm(input, gain, bias, epsilon).unwrap();
    let root = ops.rms_norm(input, gain, epsilon).unwrap();
    (ops.read(layer).unwrap(), ops.read(root).unwrap())
}

#[test]
fn the_norms_of_very_large_and_very_small_rows_are_right() {
    // The case: the squares of 1e20 pass the largest f32.
    let mut rows = vec![vec![1e20, -1e20], vec![3e38, -3e38], vec![f32::MAX, 1.0]];
    let pattern = [1.0f32, -3.0, 0.5, 2.0];
    for scale in [1e-30f32, 1e-12, 1.0, 1e12, 1e20, 1e30, 1e37] {
        rows.push(pattern.iter().map(|value| value * scale).collect());
    }
    for (name, mut ops) in implementations() {
        for row in &rows {
            for epsilon in [1e-5f32, 0.0] {
                let label = format!("{name}, {row:?}, epsilon {epsilon}");
                let (layer, root) = norms(ops.as_mut(), row, epsilon);
                let (expected_layer, expected_root) = expected_norms(row, f64::from(epsilon));
                assert_near(
                    &format!("layer norm, {label}"),
                    &layer,
                    &expected_layer,
                    1e-5,
                );
                assert_near(&format!("rms norm, {label}"), &root, &expected_root, 1e-5);
            }
        }
    }
}

#[test]
fn the_derivatives_of_the_norms_of_large_rows_are_right() {
    // The derivative of the sum of `weights` times the norm of a row, against central
    // differences of the f64 formula.
    let row = [1e20f32, -3e20, 0.5e20, 2e20];
    let weights = [1.0f32, 2.0, -1.5, 0.5];
    let epsilon = 1e-5;
    let mut ops = engine_ops(0);
    let ops = ops.as_mut();
    for layer in [true, false] {
        let input = ops.tensor_f32(&[1, 4], &row).unwrap();
        let input = ops.watch(input).unwrap();
        let gain = ops.full(&[4], 1.0).unwrap();
        let bias = ops.full(&[4], 0.0).unwrap();
        let normalized = if layer {
            ops.layer_norm(input, gain, bias, epsilon).unwrap()
        } else {
            ops.rms_norm(input, gain, epsilon).unwrap()
        };
        let weighted = ops.tensor_f32(&[4], &weights).unwrap();
        let product = ops.mul(normalized, weighted).unwrap();
        let total = ops.sum(product).unwrap();
        let gradient = ops.gradients(total, &[input]).unwrap()[0];
        let found = ops.read(gradient).unwrap();
        let value = |row: &[f64]| {
            let (layer_norm, root) = norms_of(row, f64::from(epsilon));
            let normalized = if layer { layer_norm } else { root };
            normalized
                .iter()
                .zip(weights)
                .map(|(value, weight)| value * f64::from(weight))
                .sum::<f64>()
        };
        let expected: Vec<f64> = (0..4)
            .map(|place| {
                let mut up: Vec<f64> = row.iter().map(|value| f64::from(*value)).collect();
                let mut down = up.clone();
                let step = 1e-3 * f64::from(row[place]).abs();
                up[place] += step;
                down[place] -= step;
                (value(&up) - value(&down)) / (2.0 * step)
            })
            .collect();
        // Single derivatives can be near 0; the error is measured against the largest.
        let largest = expected
            .iter()
            .fold(0.0f64, |largest, value| largest.max(value.abs()));
        for (place, (found, expected)) in found.iter().zip(&expected).enumerate() {
            let error = (f64::from(*found) - expected).abs();
            assert!(
                error <= 1e-4 * largest,
                "layer {layer}: derivative {place} is {found}, it should be {expected}"
            );
        }
    }
}

fn read(ops: &mut dyn Ops, tensor: TensorHandle) -> Vec<f32> {
    ops.read(tensor).unwrap()
}

#[test]
fn a_mean_whose_sum_passes_the_largest_number_is_right() {
    let mut ops = engine_ops(0);
    let ops = ops.as_mut();
    let large = ops.tensor_f32(&[2], &[2e38, 2e38]).unwrap();
    let mean = ops.mean(large).unwrap();
    assert_eq!(read(ops, mean), vec![2e38]);
    let largest = ops.full(&[4], f32::MAX).unwrap();
    let mean = ops.mean(largest).unwrap();
    assert_eq!(read(ops, mean), vec![f32::MAX]);
    let rows = ops.tensor_f32(&[2, 2], &[3e38, 3e38, 1.0, 2.0]).unwrap();
    let means = ops.mean_axis(rows, 1).unwrap();
    assert_eq!(read(ops, means), vec![3e38, 1.5]);
    // A sum that is truly not finite stays so.
    let infinite = ops.tensor_f32(&[2], &[f32::INFINITY, 1.0]).unwrap();
    let mean = ops.mean(infinite).unwrap();
    assert_eq!(read(ops, mean), vec![f32::INFINITY]);
}

#[test]
fn a_mean_is_right_to_the_size_of_its_values_not_of_itself() {
    // What a mean promises: as exact as a sum in f32, off by up to about n units in the
    // last place of the largest value. Where values cancel, the mean itself can lose every
    // digit: [2^24, 1, -2^24] has the mean 1/3, and one unit in the last place of 2^24 is
    // 2. The bound holds; no relative accuracy is promised, and none is checked here.
    let mut ops = engine_ops(0);
    let ops = ops.as_mut();
    let unit = f64::from(f32::EPSILON) / 2.0;
    let rows: [&[f32]; 4] = [
        &[16_777_216.0, 1.0, -16_777_216.0],
        &[1e30, 3.0, -1e30, 5.0],
        &[3e38, -3e38, 1e-45],
        &[1.0, 2.0, 3.0],
    ];
    for row in rows {
        let wide: Vec<f64> = row.iter().map(|value| f64::from(*value)).collect();
        let exact = wide.iter().sum::<f64>() / wide.len() as f64;
        let largest = wide
            .iter()
            .fold(0.0f64, |most, value| most.max(value.abs()));
        let bound = row.len() as f64 * unit * largest + f64::from(f32::MIN_POSITIVE);
        let input = ops.tensor_f32(&[1, row.len()], row).unwrap();
        for (label, mean) in [
            ("mean", ops.mean(input).unwrap()),
            ("mean along the line", ops.mean_axis(input, 1).unwrap()),
        ] {
            let found = read(ops, mean)[0];
            println!("{label} of {row:?}: {found}, exactly {exact}");
            assert!(
                (f64::from(found) - exact).abs() <= bound,
                "{label} of {row:?}: {found}, exactly {exact}, bound {bound}"
            );
        }
    }
}

#[test]
fn gelu_has_its_value_and_derivative_for_every_input_and_a_zero_gradient_stays_zero() {
    // x Phi(x) and Phi(x) + x phi(x), worked out in f64; beyond 10 they are x and 1 above,
    // 0 and 0 below, to the precision of f32. The elements that are not finite get a
    // factor of 0: zero times their derivative has to stay zero, not become NaN, so that
    // a later position cannot spoil the gradient of an earlier one.
    // The input, the factor of its gradient, and its exact value and derivative if it has
    // them.
    type Case = (f32, f32, Option<(f64, f64)>);
    let max = f32::MAX;
    let cases: [Case; 17] = [
        (f32::INFINITY, 0.0, None),
        (f32::NEG_INFINITY, 0.0, None),
        (f32::NAN, 0.0, None),
        (max, 1.0, Some((f64::from(max), 1.0))),
        (-max, 1.0, Some((0.0, 0.0))),
        (1e20, 1.0, Some((1e20, 1.0))),
        (-1e20, 1.0, Some((0.0, 0.0))),
        (1e13, 1.0, Some((1e13, 1.0))),
        (-1e13, 1.0, Some((0.0, 0.0))),
        (10.5, 1.0, Some((10.5, 1.0))),
        (-10.5, 1.0, Some((0.0, 0.0))),
        (10.0, 1.0, Some((10.0, 1.0))),
        (3.0, 1.0, Some((2.995_950_305_905_11, 1.011_945_647_204_18))),
        (
            -3.0,
            1.0,
            Some((-0.004_049_694_094_890_3, -0.011_945_647_204_18)),
        ),
        (0.0, 1.0, Some((0.0, 0.5))),
        (1e-45, 1.0, Some((5e-46, 0.5))),
        (-1e-45, 1.0, Some((-5e-46, 0.5))),
    ];
    let mut ops = engine_ops(0);
    let ops = ops.as_mut();
    let inputs: Vec<f32> = cases.iter().map(|case| case.0).collect();
    let factors: Vec<f32> = cases.iter().map(|case| case.1).collect();
    let start = ops.tensor_f32(&[cases.len()], &inputs).unwrap();
    let input = ops.watch(start).unwrap();
    let bent = ops.gelu(input).unwrap();
    let factors = ops.tensor_f32(&[cases.len()], &factors).unwrap();
    let weighted = ops.mul(bent, factors).unwrap();
    // The elements that are not finite would make the sum NaN; their weighted values are
    // dropped, their derivative is not.
    let zero = ops.scalar(0.0).unwrap();
    let kept = ops
        .compare(easylabs_api::Comparison::Equal, factors, zero)
        .unwrap();
    let weighted = ops.where_(kept, zero, weighted).unwrap();
    let total = ops.sum(weighted).unwrap();
    let gradient = ops.gradients(total, &[input]).unwrap()[0];
    let values = read(ops, bent);
    let gradient = read(ops, gradient);
    for (place, (input, _, expected)) in cases.iter().enumerate() {
        let (value, derivative) = (values[place], gradient[place]);
        let label = format!("gelu({input}): value {value}, derivative {derivative}");
        match expected {
            None => {
                assert_eq!(derivative, 0.0, "{label}");
                if *input == f32::INFINITY {
                    assert_eq!(value, f32::INFINITY, "{label}");
                } else {
                    assert!(value.is_nan(), "{label}");
                }
            }
            Some((wanted, slope)) => {
                // Phi is computed as (1 + erf) / 2 in f32: it is known to a few units in
                // the last place of 1, which below zero is much more than its own size.
                // So the value is right to that times |x|, the derivative to that, besides
                // a few units in their own last place; and to the smallest normal number
                // where the result is zero in f32.
                let unit = f64::from(f32::EPSILON);
                let close = |found: f32, wanted: f64, absolute: f64| {
                    (f64::from(found) - wanted).abs() <= 1e-6 * wanted.abs() + absolute + 1e-38
                };
                let size = f64::from(input.abs());
                assert!(
                    close(value, *wanted, 2.0 * unit * size),
                    "{label}: value should be {wanted}"
                );
                assert!(
                    close(derivative, *slope, 2.0 * unit),
                    "{label}: derivative should be {slope}"
                );
            }
        }
    }
}

#[test]
fn the_cross_entropy_of_two_equal_large_rows_is_finite() {
    // The case: each row puts a score of -2e38 on its target, so the loss
    // of each is 2e38, and so is their mean.
    let registry = easylabs_engine::standard_registry().unwrap();
    let mut loss = registry.loss(&block_use("std.cross_entropy", &[])).unwrap();
    let mut ops = engine_ops(0);
    let ops = ops.as_mut();
    let scores = ops.tensor_f32(&[2, 2], &[0.0, -2e38, 0.0, -2e38]).unwrap();
    let target = ops.tensor_i64(&[2], &[1, 1]).unwrap();
    let value = loss.loss(ops, scores, target).unwrap();
    assert_eq!(read(ops, value), vec![2e38]);
}
