//! Helpers shared by the integration tests.
#![allow(dead_code)]

use easylabs_api::{
    Block, BlockKind, BlockSpec, CheckCase, CheckError, CheckReport, CheckSettings, ExampleInput,
    LOGITS, Loss, Ops, PARAMETER, PREDICTION, ParamSpec, Params, RefOps, TARGET, TensorHandle,
    check_block,
};
use easylabs_ir::{DType, Dim, ParamValue, TensorType};
use easylabs_script::{
    STACK_BYTES_PER_CALL_LEVEL, ScriptBlock, ScriptError, ScriptInstance, ScriptLimits, compile,
};
use std::collections::BTreeMap;

/// Limits that every test script fits in, and that stop runaway scripts quickly.
pub fn limits() -> ScriptLimits {
    ScriptLimits {
        max_source_bytes: 16_384,
        max_operations: 200_000,
        max_call_depth: 24,
        max_expression_depth: 64,
        max_string_bytes: 4_096,
        max_array_length: 1_000,
        max_map_entries: 256,
        max_variables: 256,
        max_functions: 64,
        max_tensor_values: 1_000_000,
        max_tensor_work: 100_000_000,
        max_state_values: 1_000_000,
        max_call_millis: Some(10_000),
        stack_bytes: 128 * STACK_BYTES_PER_CALL_LEVEL,
    }
}

/// Compiles a script that has to compile.
pub fn compiled(source: &str, kind: BlockKind) -> ScriptBlock {
    match compile(source, kind, &limits()) {
        Ok(script) => script,
        Err(error) => panic!(
            "the script does not compile: {} {}",
            error.code(),
            error.report()
        ),
    }
}

/// The error of a script that must not compile.
pub fn refused(source: &str, kind: BlockKind) -> ScriptError {
    match compile(source, kind, &limits()) {
        Ok(_) => panic!("the script compiled, but should not:\n{source}"),
        Err(error) => error,
    }
}

/// An instance without settings.
pub fn instance(source: &str, kind: BlockKind) -> ScriptInstance {
    compiled(source, kind)
        .instance(&Params::default())
        .expect("the instance starts")
}

/// The type of a tensor of `f32` values.
pub fn floats(shape: &[Dim]) -> TensorType {
    TensorType {
        dtype: DType::F32,
        shape: shape.to_vec(),
    }
}

/// A named length.
pub fn named(name: &str) -> Dim {
    Dim::Symbol(name.to_owned())
}

/// An example tensor with probe values from `low` up to `high`.
pub fn input(tensor_type: TensorType, low: f32, high: f32) -> ExampleInput {
    ExampleInput {
        tensor_type,
        low,
        high,
    }
}

/// An example with these tensors, a batch of 3, 4 steps at a rate of 0.1.
pub fn example(inputs: &[(&str, ExampleInput)], params: &[(&str, ParamValue)]) -> CheckCase {
    CheckCase {
        params: params
            .iter()
            .map(|(name, value)| ((*name).to_owned(), value.clone()))
            .collect(),
        inputs: inputs
            .iter()
            .map(|(name, input)| ((*name).to_owned(), input.clone()))
            .collect(),
        sizes: BTreeMap::from([("batch".to_owned(), 3)]),
        steps: 4,
        learning_rate: 0.1,
    }
}

/// The example of a loss or metric: prediction and target of shape `[batch, 4]`.
pub fn comparison_example(params: &[(&str, ParamValue)]) -> CheckCase {
    let operand = || input(floats(&[named("batch"), Dim::Fixed(4)]), -2.0, 2.0);
    example(&[(PREDICTION, operand()), (TARGET, operand())], params)
}

/// The example of an optimizer: a tensor of shape `[2, 3]`.
pub fn optimizer_example(params: &[(&str, ParamValue)]) -> CheckCase {
    example(
        &[(
            PARAMETER,
            input(floats(&[Dim::Fixed(2), Dim::Fixed(3)]), -1.0, 1.0),
        )],
        params,
    )
}

/// The example of a sampler: scores of shape `[batch, 5]`.
pub fn sampler_example() -> CheckCase {
    example(
        &[(
            LOGITS,
            input(floats(&[named("batch"), Dim::Fixed(5)]), -2.0, 2.0),
        )],
        &[],
    )
}

/// The example of a schedule.
pub fn schedule_example(params: &[(&str, ParamValue)]) -> CheckCase {
    CheckCase {
        steps: 10,
        ..example(&[], params)
    }
}

/// A registry block `script.<name>` of `kind` from `source`.
pub fn block(
    name: &str,
    kind: BlockKind,
    source: &str,
    params: Vec<ParamSpec>,
    example: CheckCase,
) -> Block {
    let spec = BlockSpec {
        params,
        ..BlockSpec::native(
            &format!("script.{name}"),
            kind,
            "Script",
            "A block written as a script.",
        )
    };
    compiled(source, kind)
        .into_block(spec, example)
        .expect("the script makes a block")
}

/// Runs the acceptance check with the reference tensor operations.
pub fn check(block: &Block) -> Result<CheckReport, CheckError> {
    let mut make_ops = |seed: u64| -> Result<Box<dyn Ops>, easylabs_api::OpsError> {
        Ok(Box::new(RefOps::new(seed)))
    };
    check_block(block, &mut make_ops, &CheckSettings::default())
}

/// A tensor of `f32` values.
pub fn tensor(ops: &mut dyn Ops, shape: &[usize], values: &[f32]) -> TensorHandle {
    ops.tensor_f32(shape, values).expect("the tensor is made")
}

/// The values of a tensor.
pub fn read(ops: &mut dyn Ops, tensor: TensorHandle) -> Vec<f32> {
    ops.read(tensor).expect("the tensor is read")
}

/// Runs `loss` of a script without settings on two tensors of shape `[2, 2]` and returns
/// the error it fails with.
pub fn loss_error(source: &str) -> ScriptError {
    let mut script = instance(source, BlockKind::Loss);
    let mut ops = RefOps::new(0);
    let prediction = tensor(&mut ops, &[2, 2], &[1.0, 2.0, 3.0, 4.0]);
    let target = tensor(&mut ops, &[2, 2], &[0.5, 2.0, 2.0, 5.0]);
    match script.loss(&mut ops, prediction, target) {
        Ok(_) => panic!("the loss succeeded, but should not:\n{source}"),
        Err(error) => {
            assert_eq!(error.code(), "EL-API-106", "{error}");
            let full = script.last_error().expect("the instance keeps the error");
            assert!(
                error.to_string().contains(full.code()),
                "the block error names the script error: {error}"
            );
            full
        }
    }
}

/// What one call of `loss(x, x)` did, for `x = [[1, 2], [3, 4]]`.
pub struct Outcome {
    /// The values of the result, or the error the call stopped with.
    pub result: Result<Vec<f32>, ScriptError>,
    /// The place in the step the next new tensor gets. `x` is the first tensor of the step,
    /// at place 0, so this shows how many tensors the call made, including the ones of a
    /// refused operation. (A handle also carries the generation of its step, which differs
    /// from run to run; the places within one step do not.)
    pub next: u64,
}

/// Runs `loss(x, x)` of a script whose function body is `body` under `limits`.
pub fn loss_outcome(body: &str, limits: &ScriptLimits) -> Outcome {
    let source = format!("fn loss(x, y) {{\n    {body}\n}}");
    let mut script = compile(&source, BlockKind::Loss, limits)
        .unwrap_or_else(|error| panic!("{body}: {} {}", error.code(), error.report()))
        .instance(&Params::default())
        .expect("the instance starts");
    let mut ops = RefOps::new(0);
    let x = tensor(&mut ops, &[2, 2], &[1.0, 2.0, 3.0, 4.0]);
    let result = match script.loss(&mut ops, x, x) {
        Ok(value) => Ok(read(&mut ops, value)),
        Err(_) => Err(script.last_error().expect("the instance keeps the error")),
    };
    let next = ops.scalar(0.0).expect("a scalar is made");
    let next = next
        .raw()
        .checked_sub(x.raw())
        .expect("the next tensor belongs to the step of x");
    Outcome { result, next }
}

/// The values `loss(x, x)` gives with this body; it has to succeed.
pub fn loss_values(body: &str) -> Vec<f32> {
    match loss_outcome(body, &limits()).result {
        Ok(values) => values,
        Err(error) => panic!("{body}: {} {}", error.code(), error.report()),
    }
}

/// The error `loss(x, x)` stops with for this body; it has to fail.
pub fn loss_failure(body: &str) -> ScriptError {
    match loss_outcome(body, &limits()).result {
        Ok(values) => panic!("{body} gave {values:?}, but should fail"),
        Err(error) => error,
    }
}
