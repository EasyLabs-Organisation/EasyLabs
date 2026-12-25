//! Helpers shared by the integration tests.
#![allow(dead_code)]

/// The test double of `easylabs-api` that can derive. It lives with the tests of that
/// crate; this crate reuses the file instead of keeping a second copy.
#[path = "../../../easylabs-api/tests/common/recording.rs"]
pub mod recording;

use easylabs_api::{
    Block, BlockError, BlockKind, CheckError, CheckReport, CheckSettings, Forward, Ops, OpsError,
    RefOps, SchedulePoint, Tensors, UseError, check_block,
};
use easylabs_formula::{FormulaError, Position, compile};
use easylabs_ir::{FormulaLimits, Hardware, ParamValue, SafetyProfile};
use std::collections::BTreeMap;

/// Narrow limits that are easy to reach: 240 characters, 55 nodes, numbers up to 100 and
/// divisors of at least 0.01.
pub fn narrow_limits() -> FormulaLimits {
    FormulaLimits {
        max_source_bytes: 240,
        max_nodes: 55,
        max_constant: 100,
    }
}

/// The limits of a profile on a machine with 16 GiB of memory.
pub fn limits_of(profile: SafetyProfile) -> FormulaLimits {
    profile.limits(&Hardware { memory_mib: 16_384 }).formula
}

/// Fresh tensor operations of the reference implementation, which cannot derive.
pub fn reference_ops(seed: u64) -> Result<Box<dyn Ops>, OpsError> {
    Ok(Box::new(RefOps::new(seed)))
}

/// Fresh tensor operations of the test double, which can derive.
pub fn deriving_ops(seed: u64) -> Result<Box<dyn Ops>, OpsError> {
    Ok(Box::new(recording::RecordingOps::new(seed)))
}

/// Runs the acceptance check with tensor operations that can derive.
pub fn check_fully(block: &Block) -> Result<CheckReport, CheckError> {
    check_block(block, &mut deriving_ops, &CheckSettings::default())
}

/// The formula as a block of the registry, under the narrow limits.
pub fn block(source: &str, kind: BlockKind) -> Block {
    block_within(source, kind, &narrow_limits())
}

/// The formula as a block of the registry, under these limits.
pub fn block_within(source: &str, kind: BlockKind, limits: &FormulaLimits) -> Block {
    compile(source, kind, limits).unwrap().into_block(
        "test.formula",
        "Formula",
        "A formula under test.",
    )
}

/// The error of a formula that is refused under the narrow limits.
pub fn refused(source: &str, kind: BlockKind) -> FormulaError {
    compile(source, kind, &narrow_limits()).unwrap_err()
}

/// A position in a source.
pub fn at(line: u32, column: u32) -> Position {
    Position { line, column }
}

/// Parameter values by name.
pub fn floats(pairs: &[(&str, f64)]) -> BTreeMap<String, ParamValue> {
    pairs
        .iter()
        .map(|(name, value)| ((*name).to_owned(), ParamValue::Float(*value)))
        .collect()
}

/// What a block reported when it refused to be built.
pub fn rejection<T>(result: Result<T, UseError>) -> BlockError {
    match result {
        Err(UseError::Rejected { source, .. }) => source,
        Err(other) => panic!("expected a rejected block, found the error {other}"),
        Ok(_) => panic!("expected a rejected block, but it was built"),
    }
}

/// The values a layer formula gives for a tensor with one axis.
pub fn layer_values(
    block: &Block,
    params: &BTreeMap<String, ParamValue>,
    input: &[f32],
) -> Result<Vec<f32>, BlockError> {
    let mut ops = RefOps::new(0);
    let mut layer = block.build_layer(params).unwrap();
    let x = ops.tensor_f32(&[input.len()], input)?;
    let inputs = Tensors::one("x", x);
    let call = Forward {
        inputs: &inputs,
        params: &Tensors::new(),
        training: true,
    };
    let outputs = layer.forward(&mut ops, &call)?;
    Ok(ops.read(outputs.get("out")?)?)
}

/// The values the layer formula `source` gives for a tensor with one axis.
pub fn apply(source: &str, input: &[f32]) -> Vec<f32> {
    layer_values(&block(source, BlockKind::Layer), &BTreeMap::new(), input).unwrap()
}

/// The learning rates the schedule formula gives for a run of `steps` steps.
pub fn rates(
    block: &Block,
    params: &BTreeMap<String, ParamValue>,
    steps: u64,
) -> Result<Vec<f32>, BlockError> {
    let mut ops = RefOps::new(0);
    let mut schedule = block.build_schedule(params).unwrap();
    (0..steps)
        .map(|step| {
            let point = SchedulePoint {
                step,
                total_steps: steps,
            };
            schedule.learning_rate(&mut ops, &point)
        })
        .collect()
}

/// Asserts that two lists of numbers agree within the rounding of `f32`.
pub fn assert_close(found: &[f32], expected: &[f32]) {
    assert_eq!(
        found.len(),
        expected.len(),
        "{found:?} against {expected:?}"
    );
    for (one, other) in found.iter().zip(expected) {
        assert!(
            (one - other).abs() <= 1e-5,
            "{found:?} against {expected:?}"
        );
    }
}
