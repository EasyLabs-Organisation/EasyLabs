//! The reference implementation adds up in more precision than `f32` and rounds the
//! result once: no summand is lost against a large partial sum, and no partial sum
//! overflows where the result fits.

use easylabs_api::{Ops, RefOps, TensorHandle};

fn floats(ops: &mut RefOps, shape: &[usize], values: &[f32]) -> TensorHandle {
    ops.tensor_f32(shape, values).unwrap()
}

/// 2^17 scores of -17 next to one score of 0. Every exp(-17) is below half the spacing of
/// `f32` next to 1, so a sum in `f32` that starts at 1 never moves.
const SMALL: usize = 1 << 17;

#[test]
fn a_softmax_line_with_many_small_shares_sums_to_one_in_either_order() {
    let total = 1.0 + SMALL as f64 * (-17.0f64).exp();
    let expected_log = -total.ln();
    let mut ops = RefOps::new(0);
    for zero_first in [true, false] {
        let mut scores = vec![-17.0f32; SMALL + 1];
        let zero = if zero_first { 0 } else { SMALL };
        scores[zero] = 0.0;
        let scores = floats(&mut ops, &[SMALL + 1], &scores);

        let shares = ops.softmax(scores, 0).unwrap();
        let shares = ops.read(shares).unwrap();
        let sum: f64 = shares.iter().map(|share| f64::from(*share)).sum();
        assert!((sum - 1.0).abs() < 1e-5, "the shares sum to {sum}");
        let expected = 1.0 / total;
        assert!(
            (f64::from(shares[zero]) - expected).abs() < 1e-7,
            "{} vs {expected}",
            shares[zero]
        );

        let logarithms = ops.log_softmax(scores, 0).unwrap();
        let logarithms = ops.read(logarithms).unwrap();
        assert!(
            (f64::from(logarithms[zero]) - expected_log).abs() < 1e-6,
            "{} vs {expected_log}",
            logarithms[zero]
        );
    }
}

#[test]
fn a_line_that_is_minus_infinity_everywhere_has_no_softmax() {
    // Every share would be 0 / 0: the result is not a number, which the finiteness checks
    // of a run catch, rather than a share made up for it.
    let mut ops = RefOps::new(0);
    let scores = floats(
        &mut ops,
        &[2, 2],
        &[f32::NEG_INFINITY, f32::NEG_INFINITY, 0.0, 1.0],
    );
    for logarithm in [false, true] {
        let result = if logarithm {
            ops.log_softmax(scores, 1)
        } else {
            ops.softmax(scores, 1)
        };
        let values = ops.read(result.unwrap()).unwrap();
        assert!(values[..2].iter().all(|value| value.is_nan()), "{values:?}");
        assert!(
            values[2..].iter().all(|value| value.is_finite()),
            "{values:?}"
        );
    }
}

#[test]
fn a_mean_of_large_values_that_fits_is_found() {
    let mut ops = RefOps::new(0);
    let large = floats(&mut ops, &[1, 2], &[2.0e38, 2.0e38]);
    let mean = ops.mean(large).unwrap();
    assert_eq!(ops.item(mean), Ok(2.0e38));
    let per_row = ops.mean_axis(large, 1).unwrap();
    assert_eq!(ops.read(per_row), Ok(vec![2.0e38]));
}

#[test]
fn sums_and_matrix_products_keep_a_small_summand_between_large_ones() {
    let mut ops = RefOps::new(0);
    let row = floats(&mut ops, &[1, 3], &[16_777_216.0, 1.0, -16_777_216.0]);
    let column = floats(&mut ops, &[3, 1], &[1.0, 1.0, 1.0]);
    let product = ops.matmul(row, column).unwrap();
    assert_eq!(ops.read(product), Ok(vec![1.0]));
    let total = ops.sum(row).unwrap();
    assert_eq!(ops.item(total), Ok(1.0));
    let per_row = ops.sum_axis(row, 1).unwrap();
    assert_eq!(ops.read(per_row), Ok(vec![1.0]));
}

#[test]
fn a_sum_too_large_for_an_f32_is_infinite() {
    // The result itself does not fit: it is infinite, as an f32 sum would be.
    let mut ops = RefOps::new(0);
    let large = floats(&mut ops, &[2], &[f32::MAX, f32::MAX]);
    let total = ops.sum(large).unwrap();
    assert_eq!(ops.item(total), Ok(f32::INFINITY));
}
