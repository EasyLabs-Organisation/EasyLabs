//! Tests of what the tensor operations keep and switch: blocks, steps and recording.

use super::*;
use crate::tensor::Value;

fn ops(seed: u64) -> BurnOps {
    BurnOps::new(Device::flex(), seed, Budget::unbounded())
}

fn uniform() -> Distribution {
    Distribution::Uniform {
        low: 0.0,
        high: 1.0,
    }
}

fn draw(ops: &mut BurnOps, block: &str) -> Vec<f32> {
    ops.control().enter(block);
    let tensor = ops.random(uniform(), &[4]).unwrap();
    ops.read(tensor).unwrap()
}

#[test]
fn random_numbers_belong_to_the_block_not_to_the_order_of_the_calls() {
    let mut first = ops(9);
    let a_then_b = (draw(&mut first, "node.a"), draw(&mut first, "node.b"));
    let mut second = ops(9);
    let b_then_a = (draw(&mut second, "node.b"), draw(&mut second, "node.a"));
    assert_eq!(a_then_b.0, b_then_a.1);
    assert_eq!(a_then_b.1, b_then_a.0);
    assert_ne!(a_then_b.0, a_then_b.1);
    // A block continues its own stream, whatever other blocks drew in between.
    assert_eq!(draw(&mut first, "node.a"), draw(&mut second, "node.a"));
    let mut other_seed = ops(10);
    assert_ne!(draw(&mut other_seed, "node.a"), a_then_b.0);
}

#[test]
fn every_block_has_its_own_state() {
    let mut ops = ops(0);
    let control = ops.control();
    control.enter("optimizer");
    let value = ops.scalar(1.5).unwrap();
    ops.set_state("kept", value).unwrap();
    control.enter("node.a");
    assert_eq!(ops.state("kept").unwrap(), None);
    let other = ops.scalar(-4.0).unwrap();
    ops.set_state("kept", other).unwrap();
    control.enter("optimizer");
    let kept = ops.state("kept").unwrap().unwrap();
    assert_eq!(ops.read(kept).unwrap(), [1.5]);
    assert_eq!(ops.kept().states.len(), 2);
}

#[test]
fn handles_end_with_the_step_and_state_does_not() {
    let mut ops = ops(0);
    let value = ops.scalar(2.0).unwrap();
    ops.set_state("kept", value).unwrap();
    ops.end_step();
    let error = ops.neg(value).unwrap_err();
    assert_eq!(error.code(), "EL-API-001");
    let fresh = ops.scalar(3.0).unwrap();
    assert_ne!(fresh, value);
    let kept = ops.state("kept").unwrap().unwrap();
    assert_eq!(ops.read(kept).unwrap(), [2.0]);
}

#[test]
fn without_a_recording_no_derivative_is_available_and_values_still_mix() {
    let mut ops = ops(0);
    let control = ops.control();
    let plain = ops.tensor_f32(&[2], &[1.0, 2.0]).unwrap();
    let variable = ops.watch(plain).unwrap();
    let doubled = ops.mul_scalar(variable, 2.0).unwrap();

    assert!(control.set_recording(false));
    for refused in [
        ops.watch(plain).err(),
        ops.gradients(doubled, &[variable]).err(),
    ] {
        let error = refused.unwrap();
        assert_eq!(error.code(), "EL-API-007");
        assert!(error.to_string().contains("not recorded"), "{error}");
    }
    // A value made while recording and one made without combine in either phase.
    let unrecorded = ops.tensor_f32(&[2], &[10.0, 20.0]).unwrap();
    let sum = ops.add(doubled, unrecorded).unwrap();
    assert_eq!(ops.read(sum).unwrap(), [12.0, 24.0]);

    assert!(!control.set_recording(true));
    let sum = ops.add(doubled, unrecorded).unwrap();
    let total = ops.sum(sum).unwrap();
    let gradients = ops.gradients(total, &[variable]).unwrap();
    assert_eq!(ops.read(gradients[0]).unwrap(), [2.0, 2.0]);
    // What was computed without a recording carries no derivative into a later one.
    assert!(control.set_recording(false));
    let apart = ops.mul_scalar(variable, 3.0).unwrap();
    control.set_recording(true);
    let total = ops.sum(apart).unwrap();
    let gradients = ops.gradients(total, &[variable]).unwrap();
    assert_eq!(ops.read(gradients[0]).unwrap(), [0.0, 0.0]);
}

/// Whether the tensor behind `handle` carries the recording of derivatives.
fn carries_recording(ops: &BurnOps, handle: TensorHandle) -> bool {
    match &ops.stored("test", handle).unwrap().value {
        Value::Float(tensor) => tensor.is_autodiff(),
        Value::Int(tensor) => tensor.is_autodiff(),
        Value::Bool(tensor) => tensor.is_autodiff(),
    }
}

#[test]
fn operations_are_recorded_from_the_first_starting_point_of_a_step_on() {
    let mut ops = ops(0);
    let plain = ops.tensor_f32(&[2], &[1.0, 2.0]).unwrap();
    let doubled = ops.mul_scalar(plain, 2.0).unwrap();
    assert!(!carries_recording(&ops, doubled));

    // What was computed before the starting point is a constant after it.
    let variable = ops.watch(plain).unwrap();
    let product = ops.mul(variable, doubled).unwrap();
    assert!(carries_recording(&ops, product));
    let total = ops.sum(product).unwrap();
    let gradients = ops.gradients(total, &[variable]).unwrap();
    assert_eq!(ops.read(gradients[0]).unwrap(), [2.0, 4.0]);

    // The next step has no starting point yet.
    ops.end_step();
    let plain = ops.scalar(3.0).unwrap();
    let doubled = ops.mul_scalar(plain, 2.0).unwrap();
    assert!(!carries_recording(&ops, doubled));

    // A session that turns the recording on has every operation recorded.
    assert!(ops.control().set_recording(true));
    let doubled = ops.mul_scalar(plain, 2.0).unwrap();
    assert!(carries_recording(&ops, doubled));
    assert!(ops.control().set_recording(false));
    let doubled = ops.mul_scalar(plain, 2.0).unwrap();
    assert!(!carries_recording(&ops, doubled));
}

/// What has been watched when an operation runs.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Watched {
    Nothing,
    /// A tensor the operation does not use: it is recorded, and nothing is derived from it.
    Another,
    /// The operands: a derivative flows through the operation.
    Operands,
}

/// The bits of the results of every operation that draws no random numbers, by name.
///
/// The operands have rows of 40 numbers, long enough for the library to take several of
/// them at a time.
fn bits_of_every_operation(watched: Watched) -> Vec<(String, Vec<u32>)> {
    let mut ops = ops(0);
    let ops = &mut ops;
    if watched == Watched::Another {
        let another = ops.scalar(1.0).unwrap();
        ops.watch(another).unwrap();
    }
    let mut generator = Generator::new(5);
    let mut operand = |ops: &mut BurnOps, shape: &[usize], low: f32, high: f32| {
        let count: usize = shape.iter().product();
        let values: Vec<f32> = (0..count).map(|_| generator.uniform(low, high)).collect();
        let tensor = ops.tensor_f32(shape, &values).unwrap();
        match watched {
            Watched::Operands => ops.watch(tensor).unwrap(),
            Watched::Nothing | Watched::Another => tensor,
        }
    };
    let x = operand(ops, &[3, 40], -3.0, 3.0);
    let y = operand(ops, &[3, 40], -3.0, 3.0);
    let size = operand(ops, &[3, 40], 0.1, 3.0);
    let weight = operand(ops, &[40, 7], -1.0, 1.0);
    let gain = operand(ops, &[40], 0.5, 1.5);
    let bias = operand(ops, &[40], -1.0, 1.0);
    // The largest of these is a zero, of either sign.
    let zeros = ops
        .tensor_f32(&[5], &[-1.0, -0.0, 0.0, -0.0, -2.0])
        .unwrap();
    let rows = ops.tensor_i64(&[4], &[2, 0, 0, 1]).unwrap();
    let places: Vec<i64> = (0..120).map(|place| place * 7 % 40).collect();
    let places = ops.tensor_i64(&[3, 40], &places).unwrap();
    let truths = ops.compare(Comparison::Greater, x, y).unwrap();

    let mut results = Vec::new();
    let mut note = |name: &str, result: Result<TensorHandle, OpsError>| {
        results.push((name.to_owned(), result.unwrap()));
    };
    for operation in [
        Unary::Neg,
        Unary::Abs,
        Unary::Exp,
        Unary::Tanh,
        Unary::Sigmoid,
        Unary::Relu,
        Unary::Gelu,
    ] {
        note(operation.name(), ops.unary(operation, x));
    }
    for operation in [Unary::Log, Unary::Sqrt] {
        note(operation.name(), ops.unary(operation, size));
    }
    for operation in [
        Binary::Add,
        Binary::Subtract,
        Binary::Multiply,
        Binary::Minimum,
        Binary::Maximum,
    ] {
        note(operation.name(), ops.binary(operation, x, y));
    }
    note("div", ops.div(x, size));
    note("greater", ops.compare(Comparison::Greater, x, y));
    note("equal", ops.compare(Comparison::Equal, x, x));
    note("where", ops.where_(truths, x, y));
    note("cast to whole numbers", ops.cast(x, DType::I64));
    note("cast to truth values", ops.cast(x, DType::Bool));
    note("cast of truth values", ops.cast(truths, DType::F32));
    note("cast of whole numbers", ops.cast(places, DType::F32));
    note("matmul", ops.matmul(x, weight));
    note("router_scores", ops.router_scores(x, weight));
    note("transpose", ops.transpose(x, 0, 1));
    note("reshape", ops.reshape(x, &[8, 15]));
    note("slice", ops.slice(x, 1, 3, 20));
    note("select", ops.select(x, 0, rows));
    note("gather", ops.gather(x, 1, places));
    for reduction in [Reduction::Sum, Reduction::Mean, Reduction::Max] {
        note(reduction.name(), ops.reduce(reduction, x, None));
        note(reduction.name(), ops.reduce(reduction, x, Some(0)));
        note(reduction.name(), ops.reduce(reduction, x, Some(1)));
    }
    note("max of zeros", ops.reduce(Reduction::Max, zeros, None));
    note("max of zeros", ops.reduce(Reduction::Max, zeros, Some(0)));
    note("argmax", ops.argmax(x, 1));
    note("softmax", ops.softmax(x, 0));
    note("softmax", ops.softmax(x, 1));
    note("log_softmax", ops.log_softmax(x, 0));
    note("log_softmax", ops.log_softmax(x, 1));
    note("full", ops.full(&[3], 0.1));
    note("detach", ops.detach(x));
    note("layer_norm", ops.layer_norm(x, gain, bias, 1e-5));
    note("rms_norm", ops.rms_norm(x, gain, 1e-5));

    results
        .into_iter()
        .map(|(name, result)| {
            let values = ops.read(result).unwrap();
            (name, values.into_iter().map(f32::to_bits).collect())
        })
        .collect()
}

#[test]
fn an_operation_gives_the_same_bits_before_the_first_starting_point_as_after_it() {
    let before = bits_of_every_operation(Watched::Nothing);
    assert!(before.iter().all(|(_, bits)| !bits.is_empty()));
    for watched in [Watched::Another, Watched::Operands] {
        let after = bits_of_every_operation(watched);
        assert_eq!(before.len(), after.len());
        for ((name, before), (_, after)) in before.iter().zip(&after) {
            assert_eq!(before, after, "{name}, watched: {watched:?}");
        }
    }
}

#[test]
fn a_failure_inside_the_library_becomes_an_error() {
    let failed = guarded("test", || -> Result<(), OpsError> {
        std::panic::panic_any("the library gave up".to_owned())
    });
    let error = failed.unwrap_err();
    assert_eq!(error.code(), "EL-API-008");
    assert!(error.to_string().contains("the library gave up"), "{error}");
    assert_eq!(guarded("test", || Ok(3)).unwrap(), 3);
}
