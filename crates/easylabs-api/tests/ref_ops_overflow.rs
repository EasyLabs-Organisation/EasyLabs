//! The reference implementation refuses sizes it cannot count or hold, instead of
//! panicking, wrapping around or ending the process.
//!
//! A tensor with an axis of length 0 holds no values, whatever the other axes are, so it
//! can be made with very long axes. The tests are in a file of their own: a process that
//! runs out of memory ends every test in it.

#![cfg(target_pointer_width = "64")]

use easylabs_api::{Ops, OpsError, Reduction, RefOps, TensorHandle};

fn empty(ops: &mut RefOps, shape: &[usize]) -> TensorHandle {
    ops.tensor_f32(shape, &[]).unwrap()
}

fn assert_shape_error(result: Result<TensorHandle, OpsError>, what: &str) {
    match result {
        Err(error @ OpsError::Shape { .. }) => assert_eq!(error.code(), "EL-API-002", "{what}"),
        other => panic!("{what}: expected a shape error, got {other:?}"),
    }
}

#[test]
fn a_matrix_product_whose_size_overflows_is_refused() {
    let mut ops = RefOps::new(0);
    let side = 1usize << 31;
    let left = empty(&mut ops, &[side, side, 0]);
    let right = empty(&mut ops, &[0, side]);
    assert_shape_error(ops.matmul(left, right), "matmul");
}

#[test]
fn a_reduction_whose_size_overflows_is_refused() {
    let mut ops = RefOps::new(0);
    let side = 1usize << 32;
    let input = empty(&mut ops, &[0, side, side]);
    for reduction in [Reduction::Sum, Reduction::Mean, Reduction::Max] {
        assert_shape_error(ops.reduce(reduction, input, Some(0)), "reduce");
    }
    assert_shape_error(ops.argmax(input, 0), "argmax");
    assert_shape_error(ops.softmax(input, 0), "softmax");
}

#[test]
fn broadcasting_to_a_size_that_overflows_is_refused() {
    let mut ops = RefOps::new(0);
    let side = 1usize << 32;
    let left = empty(&mut ops, &[side, 1, 0]);
    let right = empty(&mut ops, &[1, side, 0]);
    assert_shape_error(ops.add(left, right), "add");
}

#[test]
fn a_result_too_large_for_memory_is_an_error_not_the_end_of_the_process() {
    let mut ops = RefOps::new(0);
    // 2^46 values: they can be counted, but no program gets 256 TiB. A Mac hands out some TiB it
    // does not have, and ends the program that uses them.
    let side = 1usize << 23;
    let left = empty(&mut ops, &[side, 0]);
    let right = empty(&mut ops, &[0, side]);
    assert_shape_error(ops.matmul(left, right), "matmul");
    let input = empty(&mut ops, &[0, side, side]);
    assert_shape_error(ops.reduce(Reduction::Sum, input, Some(0)), "reduce");
}

#[test]
fn a_single_axis_too_long_for_memory_is_an_error_not_a_panic() {
    // The number of values can be counted, but four bytes each do not fit any memory.
    let mut ops = RefOps::new(0);
    for distribution in [
        easylabs_api::Distribution::Uniform {
            low: 0.0,
            high: 1.0,
        },
        easylabs_api::Distribution::Normal {
            mean: 0.0,
            deviation: 1.0,
        },
    ] {
        assert_shape_error(ops.random(distribution, &[usize::MAX]), "random");
    }
    assert_shape_error(ops.full(&[usize::MAX], 0.0), "full");
}

#[test]
fn an_empty_matrix_product_with_a_huge_inner_length_is_empty() {
    // The positions of the inputs in a batch overflow before they are multiplied by the
    // length 0. Before, the product panicked there; now an empty result needs no position.
    let mut ops = RefOps::new(0);
    let huge = usize::MAX / 2;
    let left = empty(&mut ops, &[4, 0, huge]);
    let right = ops.transpose(left, 1, 2).unwrap();
    assert_eq!(ops.shape(right).unwrap(), [4, huge, 0]);
    let product = ops.matmul(left, right).unwrap();
    assert_eq!(ops.shape(product).unwrap(), [4, 0, 0]);
    let right = empty(&mut ops, &[huge, 0]);
    let product = ops.matmul(left, right).unwrap();
    assert_eq!(ops.shape(product).unwrap(), [4, 0, 0]);
    // Rows and columns, but nothing to sum over: zeros.
    let left = empty(&mut ops, &[3, 2, 0]);
    let right = empty(&mut ops, &[3, 0, 2]);
    let product = ops.matmul(left, right).unwrap();
    assert_eq!(ops.read(product).unwrap(), [0.0; 12]);
}
