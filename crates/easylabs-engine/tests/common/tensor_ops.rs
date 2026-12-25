//! Helpers for the tests of the tensor operations.

use easylabs_api::{Ops, OpsError, RefOps, TensorHandle};
use easylabs_engine::BurnEngine;
use easylabs_ir::DeviceChoice;

/// Fresh tensor operations of the engine on the processor.
pub fn engine_ops(seed: u64) -> Box<dyn Ops> {
    BurnEngine::new().ops(DeviceChoice::Cpu, seed).unwrap()
}

/// Runs `compute` on both and requires both to refuse it with `code`.
pub fn assert_refused<T: std::fmt::Debug>(
    label: &str,
    code: &str,
    compute: impl Fn(&mut dyn Ops) -> Result<T, OpsError>,
) {
    let reference = compute(&mut RefOps::new(3)).expect_err(label);
    assert_eq!(reference.code(), code, "{label} (reference): {reference}");
    let engine = compute(engine_ops(3).as_mut()).expect_err(label);
    assert_eq!(engine.code(), code, "{label} (engine): {engine}");
}

/// Values without special cases: distinct, not whole, of both signs.
pub fn ramp(count: usize) -> Vec<f32> {
    (0..count).map(|place| place as f32 * 0.37 - 1.3).collect()
}

/// A tensor of `shape` with the values of [`ramp`].
pub fn float(ops: &mut dyn Ops, shape: &[usize]) -> Result<TensorHandle, OpsError> {
    ops.tensor_f32(shape, &ramp(shape.iter().product()))
}

/// A tensor of `shape` with whole numbers from 0 to below `modulus`.
pub fn whole(ops: &mut dyn Ops, shape: &[usize], modulus: i64) -> Result<TensorHandle, OpsError> {
    let count: usize = shape.iter().product();
    let values: Vec<i64> = (0..count as i64)
        .map(|place| (place * 5 + 1) % modulus)
        .collect();
    ops.tensor_i64(shape, &values)
}
