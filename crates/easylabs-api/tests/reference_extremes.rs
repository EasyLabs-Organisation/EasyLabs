//! The reference implementation at the edges of `f32`: sums and means that are exact up to
//! one rounding in any order, norms of extreme lines that stay finite, empty tensors that
//! cost nothing, and one rule for whole numbers in every operation.

use easylabs_api::{Ops, RefOps, TensorHandle};
use easylabs_ir::DType;
use std::time::{Duration, Instant};

fn floats(ops: &mut RefOps, shape: &[usize], values: &[f32]) -> TensorHandle {
    ops.tensor_f32(shape, values).unwrap()
}

/// Every order of the elements of `values`.
fn orders(values: &[f32]) -> Vec<Vec<f32>> {
    if values.len() <= 1 {
        return vec![values.to_vec()];
    }
    let mut all = Vec::new();
    for place in 0..values.len() {
        let mut rest = values.to_vec();
        let first = rest.remove(place);
        for mut order in orders(&rest) {
            order.insert(0, first);
            all.push(order);
        }
    }
    all
}

/// Sum, mean and the product with a column of ones of `values`, in every order, against
/// the exact sum rounded once.
fn assert_exact_sums(values: &[f32], exact: f64) {
    let mut ops = RefOps::new(0);
    let count = values.len();
    for order in orders(values) {
        let line = floats(&mut ops, &[count], &order);
        let sum = ops.sum(line).unwrap();
        assert_eq!(ops.item(sum), Ok(exact as f32), "sum of {order:?}");
        let mean = ops.mean(line).unwrap();
        assert_eq!(
            ops.item(mean),
            Ok((exact / count as f64) as f32),
            "mean of {order:?}"
        );
        let row = floats(&mut ops, &[1, count], &order);
        let ones = ops.full(&[count, 1], 1.0).unwrap();
        let product = ops.matmul(row, ones).unwrap();
        assert_eq!(
            ops.read(product),
            Ok(vec![exact as f32]),
            "product of {order:?} with ones"
        );
        let column = floats(&mut ops, &[count, 1], &order);
        let along = ops.sum_axis(column, 0).unwrap();
        assert_eq!(
            ops.read(along),
            Ok(vec![exact as f32]),
            "sum along {order:?}"
        );
    }
}

#[test]
fn a_small_summand_between_two_that_cancel_counts_in_every_order() {
    assert_exact_sums(&[1e20, 1.0, -1e20], 1.0);
    assert_exact_sums(&[1e30, 1e-30, -1e30, 3.0], 3.0);
    assert_exact_sums(
        &[f32::MAX, f32::MAX, -f32::MAX, 0.5],
        f64::from(f32::MAX) + 0.5,
    );
}

#[test]
fn a_sum_of_spread_numbers_is_the_exact_sum_rounded_once() {
    // 2^100 + 2^-100 + 1 - 2^100: the exact sum is 1 + 2^-100, which rounds to 1.
    let big = 2f32.powi(100);
    let tiny = 2f32.powi(-100);
    assert_exact_sums(&[big, tiny, 1.0, -big], 1.0);
    // Half of the spacing of f32 at 1, twice, next to 1: the exact sum 1 + 2^-23 is an f32.
    let half = 2f32.powi(-24);
    assert_exact_sums(&[1.0, half, half, 1e25, -1e25], 1.0 + 2f64.powi(-23));
}

#[test]
fn a_constant_line_of_huge_values_normalizes_to_its_bias() {
    let mut ops = RefOps::new(0);
    for value in [1e30f32, -1e30, f32::MAX, 1e-30, 0.0] {
        let line = ops.full(&[2], value).unwrap();
        let gain = ops.full(&[2], 1.0).unwrap();
        let bias = floats(&mut ops, &[2], &[0.0, 0.25]);
        let normalized = ops.layer_norm(line, gain, bias, 1e-5).unwrap();
        assert_eq!(
            ops.read(normalized),
            Ok(vec![0.0, 0.25]),
            "line of {value:e}"
        );
    }
}

#[test]
fn a_line_of_huge_values_that_differ_normalizes_like_its_scaled_copy() {
    let mut ops = RefOps::new(0);
    let huge = floats(&mut ops, &[3], &[1e30, 2e30, 3e30]);
    let plain = floats(&mut ops, &[3], &[1.0, 2.0, 3.0]);
    let gain = ops.full(&[3], 1.0).unwrap();
    let bias = ops.full(&[3], 0.0).unwrap();
    let from_huge = ops.layer_norm(huge, gain, bias, 1e-5).unwrap();
    let from_plain = ops.layer_norm(plain, gain, bias, 0.0).unwrap();
    let (huge, plain) = (ops.read(from_huge).unwrap(), ops.read(from_plain).unwrap());
    for (one, other) in huge.iter().zip(&plain) {
        assert!((one - other).abs() < 1e-6, "{huge:?} against {plain:?}");
    }
}

/// Reductions and copies over a tensor without elements return at once, whatever the
/// length of its other axes.
#[test]
fn an_empty_tensor_with_a_long_axis_costs_nothing() {
    let mut ops = RefOps::new(0);
    let long = 1usize << 31;
    let empty = ops.full(&[long, 1, 0], 0.0).unwrap();
    let start = Instant::now();
    let summed = ops.sum_axis(empty, 1).unwrap();
    assert_eq!(ops.shape(summed), Ok(vec![long, 1, 0]));
    let wider = ops.transpose(empty, 1, 2).unwrap();
    assert_eq!(ops.shape(wider), Ok(vec![long, 0, 1]));
    let part = ops.slice(empty, 1, 0, 1).unwrap();
    assert_eq!(ops.shape(part), Ok(vec![long, 1, 0]));
    let rows = ops.tensor_i64(&[2], &[0, 0]).unwrap();
    let picked = ops.select(empty, 1, rows).unwrap();
    assert_eq!(ops.shape(picked), Ok(vec![long, 2, 0]));
    let shares = ops.softmax(empty, 1).unwrap();
    assert_eq!(ops.shape(shares), Ok(vec![long, 1, 0]));
    assert!(
        start.elapsed() < Duration::from_millis(500),
        "took {:?}",
        start.elapsed()
    );
}

/// One rule for whole numbers: from -(2^24 - 1) to 2^24 - 1 every operation keeps them
/// exactly, beyond that every operation refuses them. 2^24 itself is refused, because an
/// `f32` read cannot tell it from 2^24 + 1.
#[test]
fn whole_numbers_follow_one_rule_in_every_operation() {
    const LAST: i64 = (1 << 24) - 1;
    let mut ops = RefOps::new(0);
    for value in [LAST, -LAST] {
        let kept = ops.tensor_i64(&[1], &[value]).unwrap();
        assert_eq!(ops.read_i64(kept), Ok(vec![value]));
        let float = ops.tensor_f32(&[1], &[value as f32]).unwrap();
        let cast = ops.cast(float, DType::I64).unwrap();
        assert_eq!(ops.read_i64(cast), Ok(vec![value]));
    }
    for value in [LAST + 1, -(LAST + 1), LAST + 2] {
        let stored = ops.tensor_i64(&[1], &[value]);
        assert_eq!(
            stored.map(|_| ()).map_err(|error| error.code()),
            Err("EL-API-007"),
            "tensor_i64 with {value}"
        );
        let float = ops.tensor_f32(&[1], &[value as f32]).unwrap();
        let cast = ops.cast(float, DType::I64);
        assert_eq!(
            cast.map(|_| ()).map_err(|error| error.code()),
            Err("EL-API-007"),
            "cast of {value}"
        );
    }
}
