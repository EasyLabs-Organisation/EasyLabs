//! The reference implementation where a rounding decides at the very edge: a sum just
//! below the largest `f32`, a mean decided by a remainder far below the precision of `f32`,
//! a layer norm of two neighbouring numbers, and empty results behind a long outer axis.
//! Every expected value is written out as bits or computed independently in `f64`.

use easylabs_api::{Ops, RefOps, TensorHandle};
use std::time::{Duration, Instant};

fn floats(ops: &mut RefOps, shape: &[usize], values: &[f32]) -> TensorHandle {
    ops.tensor_f32(shape, values).unwrap()
}

#[test]
fn a_sum_just_below_the_largest_number_rounds_to_it() {
    // f32::MAX + 2^103 - 1 is 1 below 2^128 - 2^103, the bound from which on a sum
    // rounds to infinity: it rounds to f32::MAX.
    let values = [f32::MAX, 2.0f32.powi(103), -1.0, 0.0];
    let mut ops = RefOps::new(0);
    let line = floats(&mut ops, &[4], &values);
    let sum = ops.sum(line).unwrap();
    assert_eq!(ops.item(sum).unwrap().to_bits(), f32::MAX.to_bits());
    let row = floats(&mut ops, &[1, 4], &values);
    let ones = ops.full(&[4, 1], 1.0).unwrap();
    let product = ops.matmul(row, ones).unwrap();
    assert_eq!(ops.read(product).unwrap()[0].to_bits(), f32::MAX.to_bits());
}

#[test]
fn a_mean_is_decided_by_a_remainder_below_the_precision_of_f32() {
    // (1 + 2^-24 + 2^-80) / 4 lies just above the middle between 0.25 and the next f32.
    let values = [1.0, 2.0f32.powi(-24), 2.0f32.powi(-80), 0.0];
    let mut ops = RefOps::new(0);
    let line = floats(&mut ops, &[4], &values);
    let mean = ops.mean(line).unwrap();
    assert_eq!(
        ops.item(mean).unwrap().to_bits(),
        0.25f32.next_up().to_bits()
    );
    let sum = ops.sum(line).unwrap();
    assert_eq!(ops.item(sum).unwrap().to_bits(), 1.0f32.next_up().to_bits());
}

/// The layer norm of the line `[a, b]` with gain 1 and bias 0, computed in `f64`: the two
/// values are `-d` and `d` over the root of `d^2 + epsilon`, with `d` half their distance.
fn normalized_pair(a: f32, b: f32, epsilon: f32) -> [f64; 2] {
    let half = (f64::from(b) - f64::from(a)) / 2.0;
    let root = half.hypot(f64::from(epsilon).sqrt());
    if root == 0.0 {
        return [0.0, 0.0];
    }
    [-half / root, half / root]
}

#[test]
fn a_layer_norm_of_two_neighbouring_numbers_keeps_its_centre_and_its_epsilon() {
    let mut ops = RefOps::new(0);
    for a in [1.0f32, 1.0e30, 1.0e-30, 1.0e38, -3.0e20] {
        for epsilon in [0.0f32, 1.0e-5] {
            let b = a.next_up();
            let expected = normalized_pair(a, b, epsilon);
            let line = floats(&mut ops, &[1, 2], &[a, b]);
            let gain = ops.full(&[2], 1.0).unwrap();
            let bias = ops.full(&[2], 0.0).unwrap();
            let normed = ops.layer_norm(line, gain, bias, epsilon).unwrap();
            let found = ops.read(normed).unwrap();
            for (found, expected) in found.iter().zip(expected) {
                let allowed = 4.0 * f64::from(f32::EPSILON) * expected.abs() + 1.0e-44;
                assert!(
                    (f64::from(*found) - expected).abs() <= allowed,
                    "[{a:e}, next] with epsilon {epsilon:e}: {found:e}, expected {expected:e}"
                );
            }
        }
    }
}

#[test]
fn a_constant_line_of_huge_values_with_a_tiny_epsilon_normalizes_to_zero() {
    let mut ops = RefOps::new(0);
    let line = floats(&mut ops, &[1, 2], &[1.0e38, 1.0e38]);
    let gain = ops.full(&[2], 1.0).unwrap();
    let bias = ops.full(&[2], 0.0).unwrap();
    let normed = ops.layer_norm(line, gain, bias, 1.0e-20).unwrap();
    assert_eq!(ops.read(normed).unwrap(), vec![0.0, 0.0]);
}

#[test]
fn empty_results_behind_a_long_outer_axis_cost_nothing() {
    // Shapes [m, 1, 0] and [m, 0, 1]: no element in or out, whatever m is.
    let long = 100_000_000;
    let mut ops = RefOps::new(0);
    let x = floats(&mut ops, &[long, 1, 0], &[]);
    let y = floats(&mut ops, &[long, 0, 1], &[]);
    let started = Instant::now();
    let best = ops.argmax(x, 1).unwrap();
    assert_eq!(ops.shape(best).unwrap(), vec![long, 1, 0]);
    let product = ops.matmul(y, x).unwrap();
    assert_eq!(ops.shape(product).unwrap(), vec![long, 0, 0]);
    let summed = ops.sum_axis(x, 1).unwrap();
    assert_eq!(ops.shape(summed).unwrap(), vec![long, 1, 0]);
    let spent = started.elapsed();
    assert!(
        spent < Duration::from_millis(100),
        "three empty operations took {spent:?}"
    );
}
