//! Every tensor operation of the engine keeps to the limit a caller sets for a single
//! tensor, without exception: under a limit of exactly the largest tensor of a case the
//! case runs, under one byte less it is refused, by the operation itself where its result
//! is the largest tensor. That includes the results that are wider than their operands,
//! such as the positions `argmax` gives: whole numbers, twice as wide as the numbers they
//! come from. Shapes with an axis of length 0 or with more values than can be counted are
//! refused by every operation that takes a shape. The copies the operations hand to main
//! memory keep to the same limit, also where they are wider than the tensor: truth values
//! read as numbers or whole numbers.

use easylabs_api::{Comparison, Distribution, Ops, OpsError, TensorHandle};
use easylabs_engine::BurnEngine;
use easylabs_ir::{DType, DeviceChoice};

/// The words of every refusal by the limit.
const OVER: &str = "bytes a tensor may take";

/// Operations on the processor that refuse a tensor of more than `limit` bytes.
fn limited(limit: u64) -> Box<dyn Ops> {
    BurnEngine::new()
        .with_tensor_limit(limit)
        .ops(DeviceChoice::Cpu, 0)
        .unwrap()
}

/// The bytes a tensor takes.
fn bytes(ops: &dyn Ops, tensor: TensorHandle) -> u64 {
    let count: usize = ops.shape(tensor).unwrap().iter().product();
    let width = match ops.dtype(tensor).unwrap() {
        DType::F32 => 4,
        DType::I64 => 8,
        DType::Bool => 1,
    };
    count as u64 * width
}

/// One case: the operation under test, the bytes of the largest tensor the case makes,
/// whether the result of the operation is larger than every other tensor of the case (so
/// that the operation itself has to refuse one byte less), and the case itself, which
/// returns the result of the operation.
struct Case {
    operation: &'static str,
    largest: u64,
    result_is_largest: bool,
    run: fn(&mut dyn Ops) -> Result<TensorHandle, OpsError>,
}

fn case(
    operation: &'static str,
    largest: u64,
    result_is_largest: bool,
    run: fn(&mut dyn Ops) -> Result<TensorHandle, OpsError>,
) -> Case {
    Case {
        operation,
        largest,
        result_is_largest,
        run,
    }
}

/// A case for every operation of [`Ops`] that makes a tensor.
fn cases() -> Vec<Case> {
    vec![
        case("tensor", 16, true, |ops| ops.tensor_f32(&[4], &[1.0; 4])),
        case("tensor", 16, true, |ops| ops.tensor_i64(&[2], &[1, 2])),
        case("full", 16, true, |ops| ops.full(&[4], 0.5)),
        case("random", 16, true, |ops| {
            ops.random(
                Distribution::Uniform {
                    low: 0.0,
                    high: 1.0,
                },
                &[4],
            )
        }),
        case("exp", 16, false, |ops| {
            let x = ops.full(&[4], 0.5)?;
            ops.exp(x)
        }),
        case("add", 64, true, |ops| {
            let left = ops.full(&[4, 1], 1.0)?;
            let right = ops.full(&[1, 4], 2.0)?;
            ops.add(left, right)
        }),
        case("greater", 256, true, |ops| {
            let left = ops.full(&[16, 1], 1.0)?;
            let right = ops.full(&[1, 16], 2.0)?;
            ops.compare(Comparison::Greater, left, right)
        }),
        case("where", 1024, true, |ops| {
            let line = ops.full(&[16, 1], 1.0)?;
            let zero = ops.scalar(0.0)?;
            let condition = ops.compare(Comparison::Greater, line, zero)?;
            let chosen = ops.full(&[1, 16], 2.0)?;
            ops.where_(condition, chosen, zero)
        }),
        case("cast", 32, true, |ops| {
            let x = ops.full(&[4], 3.0)?;
            ops.cast(x, DType::I64)
        }),
        case("matmul", 64, true, |ops| {
            let left = ops.full(&[4, 1], 1.0)?;
            let right = ops.full(&[1, 4], 2.0)?;
            ops.matmul(left, right)
        }),
        case("transpose", 24, false, |ops| {
            let x = ops.full(&[2, 3], 1.0)?;
            ops.transpose(x, 0, 1)
        }),
        case("reshape", 24, false, |ops| {
            let x = ops.full(&[6], 1.0)?;
            ops.reshape(x, &[2, 3])
        }),
        case("slice", 24, false, |ops| {
            let x = ops.full(&[6], 1.0)?;
            ops.slice(x, 0, 2, 3)
        }),
        case("select", 128, true, |ops| {
            let x = ops.full(&[1, 8], 1.0)?;
            let indices = ops.tensor_i64(&[4], &[0; 4])?;
            ops.select(x, 0, indices)
        }),
        case("gather", 32, false, |ops| {
            let x = ops.full(&[4], 1.0)?;
            let indices = ops.tensor_i64(&[4], &[3, 2, 1, 0])?;
            ops.gather(x, 0, indices)
        }),
        case("sum", 16, false, |ops| {
            let x = ops.full(&[4], 1.0)?;
            ops.sum(x)
        }),
        case("max", 16, false, |ops| {
            let x = ops.full(&[2, 2], 1.0)?;
            ops.max_axis(x, 1)
        }),
        // The positions are whole numbers: [4, 1] of them take 32 bytes, from 16.
        case("argmax", 32, true, |ops| {
            let x = ops.full(&[4, 1], 1.0)?;
            ops.argmax(x, 1)
        }),
        case("softmax", 16, false, |ops| {
            let x = ops.full(&[4], 1.0)?;
            ops.softmax(x, 0)
        }),
        case("log_softmax", 16, false, |ops| {
            let x = ops.full(&[4], 1.0)?;
            ops.log_softmax(x, 0)
        }),
        case("detach", 16, false, |ops| {
            let x = ops.full(&[4], 1.0)?;
            ops.detach(x)
        }),
        case("watch", 16, false, |ops| {
            let x = ops.full(&[4], 1.0)?;
            ops.watch(x)
        }),
        case("gradients", 16, false, |ops| {
            let start = ops.full(&[4], 1.0)?;
            let x = ops.watch(start)?;
            let total = ops.sum(x)?;
            Ok(ops.gradients(total, &[x])?[0])
        }),
        case("state", 16, false, |ops| {
            let x = ops.full(&[4], 1.0)?;
            ops.set_state("kept", x)?;
            Ok(ops.state("kept")?.unwrap())
        }),
    ]
}

#[test]
fn every_operation_makes_a_result_at_the_limit_and_refuses_one_byte_more() {
    let cases = cases();
    assert_eq!(cases.len(), 24);
    for case in &cases {
        let label = case.operation;
        // Exactly at the limit: the case runs, and its result fits.
        let mut ops = limited(case.largest);
        let result = (case.run)(ops.as_mut()).unwrap_or_else(|error| panic!("{label}: {error}"));
        let made = bytes(ops.as_ref(), result);
        assert!(made <= case.largest, "{label}: {made} bytes");
        if case.result_is_largest {
            assert_eq!(made, case.largest, "{label}");
        }

        // One byte less: refused, before the result is made.
        let mut ops = limited(case.largest - 1);
        let error = (case.run)(ops.as_mut()).unwrap_err();
        let message = error.to_string();
        assert!(message.contains(OVER), "{label}: {message}");
        assert!(
            message.contains(&format!("{} bytes", case.largest - 1)),
            "{label}: {message}"
        );
        if case.result_is_largest {
            assert!(
                message.starts_with(&format!("{label} is not available here")),
                "{label}: refused by another operation: {message}"
            );
        }
    }
}

#[test]
fn the_positions_of_argmax_count_twice_the_bytes_of_the_numbers() {
    // Under a limit of 16 bytes a [4, 1] tensor of numbers fits, the [4, 1] positions of
    // its largest elements, 32 bytes of whole numbers, do not.
    let mut ops = limited(16);
    let x = ops.full(&[4, 1], 1.0).unwrap();
    let error = ops.argmax(x, 1).unwrap_err();
    assert_eq!(error.code(), "EL-API-007", "{error}");
    assert!(error.to_string().contains(OVER), "{error}");
    // Over another axis the result is [1, 1]: 8 bytes.
    let positions = ops.argmax(x, 0).unwrap();
    assert_eq!(ops.read_i64(positions).unwrap(), [0]);
}

/// Truth values in the pattern of `[4, 1]` and `[1, 4]`, so that every pair of 1 and 0
/// meets once in a `[4, 4]` result.
fn truth_pair(ops: &mut dyn Ops) -> (TensorHandle, TensorHandle) {
    let one = ops.tensor_f32(&[4, 1], &[0.0, 1.0, 0.0, 1.0]).unwrap();
    let other = ops.tensor_f32(&[1, 4], &[0.0, 0.0, 1.0, 1.0]).unwrap();
    (
        ops.cast(one, DType::Bool).unwrap(),
        ops.cast(other, DType::Bool).unwrap(),
    )
}

/// Requires `refusal` to come from the limit, for `operation` and a limit of `limit` bytes.
fn assert_over(operation: &str, limit: u64, refusal: Result<impl std::fmt::Debug, OpsError>) {
    let error = refusal.expect_err(operation);
    let message = error.to_string();
    assert_eq!(error.code(), "EL-API-007", "{operation}: {message}");
    assert!(message.contains(OVER), "{operation}: {message}");
    assert!(
        message.contains(&format!("{limit} bytes")),
        "{operation}: {message}"
    );
    assert!(
        message.starts_with(&format!("{operation} is not available here")),
        "{operation}: {message}"
    );
}

#[test]
fn truth_values_keep_to_the_limit_in_every_operation_and_in_main_memory() {
    // [4, 4] truth values take 16 bytes: comparing, choosing and picking make them under a
    // limit of 16 bytes.
    let mut ops = limited(16);
    let (one, other) = truth_pair(ops.as_mut());
    let greater = ops.compare(Comparison::Greater, one, other).unwrap();
    let equal = ops.compare(Comparison::Equal, one, other).unwrap();
    let chosen = ops.where_(greater, one, other).unwrap();
    let rows = ops.tensor_i64(&[2], &[3, 0]).unwrap();
    let picked = ops.select(chosen, 0, rows).unwrap();
    assert_eq!(ops.shape(picked).unwrap(), [2, 4]);
    let places = ops.tensor_i64(&[2, 1], &[3, 0]).unwrap();
    let gathered = ops.gather(one, 0, places).unwrap();
    // In main memory a truth value is a number of 4 bytes or a whole number of 8: the
    // copies of [4, 4] of them, 64 and 128 bytes, are refused.
    for tensor in [greater, equal, chosen] {
        assert_over("read", 16, ops.read(tensor));
        assert_over("read_i64", 16, ops.read_i64(tensor));
    }
    // [2, 1] of them as whole numbers take 16 bytes.
    assert_eq!(ops.read_i64(gathered).unwrap(), [1, 0]);

    // Under 128 bytes both copies fit, under 127 only the numbers do; and the values are
    // those of 1 and 0.
    let truth = |value: bool| i64::from(value);
    let (left, right) = ([0, 1, 0, 1], [0, 0, 1, 1]);
    let mut expected_greater = Vec::new();
    let mut expected_equal = Vec::new();
    let mut expected_chosen = Vec::new();
    for row in left {
        for column in right {
            expected_greater.push(truth(row > column));
            expected_equal.push(truth(row == column));
            expected_chosen.push(if row > column { row } else { column });
        }
    }
    for limit in [128, 127] {
        let mut ops = limited(limit);
        let (one, other) = truth_pair(ops.as_mut());
        let greater = ops.compare(Comparison::Greater, one, other).unwrap();
        let equal = ops.compare(Comparison::Equal, one, other).unwrap();
        let chosen = ops.where_(greater, one, other).unwrap();
        let cases = [
            (greater, &expected_greater),
            (equal, &expected_equal),
            (chosen, &expected_chosen),
        ];
        for (tensor, expected) in cases {
            let numbers: Vec<f32> = expected.iter().map(|value| *value as f32).collect();
            assert_eq!(ops.read(tensor).unwrap(), numbers);
            match limit {
                128 => assert_eq!(&ops.read_i64(tensor).unwrap(), expected),
                _ => assert_over("read_i64", limit, ops.read_i64(tensor)),
            }
        }
    }
}

#[test]
fn shapes_without_values_or_with_too_many_are_refused_by_every_operation_that_takes_one() {
    let empty: &[usize] = &[2, 0];
    let uncountable: &[usize] = &[usize::MAX, 2];
    for shape in [empty, uncountable] {
        let mut ops = limited(1 << 20);
        let ops = ops.as_mut();
        let uniform = Distribution::Uniform {
            low: 0.0,
            high: 1.0,
        };
        let six = ops.full(&[6], 1.0).unwrap();
        let refusals = [
            ("tensor", ops.tensor_f32(shape, &[]).err()),
            ("tensor", ops.tensor_i64(shape, &[]).err()),
            ("full", ops.full(shape, 0.0).err()),
            ("random", ops.random(uniform, shape).err()),
            ("reshape", ops.reshape(six, shape).err()),
        ];
        for (operation, refusal) in refusals {
            let error = refusal.unwrap_or_else(|| panic!("{operation} {shape:?}: made"));
            assert!(
                matches!(error.code(), "EL-API-002" | "EL-API-007"),
                "{operation} {shape:?}: {error}"
            );
        }
        // A slice of length 0 holds no values either.
        let error = ops.slice(six, 0, 0, 0).unwrap_err();
        assert_eq!(error.code(), "EL-API-007", "{error}");
    }
}
