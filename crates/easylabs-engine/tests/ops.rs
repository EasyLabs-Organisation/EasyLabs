//! The tensor operations of the engine compute what the reference implementation computes,
//! and refuse what it refuses.

mod common;

use common::tensor_ops::{assert_refused, engine_ops, float, whole};
use easylabs_api::{Binary, Comparison, Ops, OpsError, Reduction, RefOps, TensorHandle, Unary};
use easylabs_ir::DType;

/// What an operation gave: element type, shape and values.
#[derive(Debug, PartialEq)]
struct Outcome {
    dtype: DType,
    shape: Vec<usize>,
    values: Vec<f32>,
}

fn outcome(ops: &mut dyn Ops, tensor: TensorHandle) -> Outcome {
    Outcome {
        dtype: ops.dtype(tensor).unwrap(),
        shape: ops.shape(tensor).unwrap(),
        values: ops.read(tensor).unwrap(),
    }
}

/// Runs `compute` on the reference implementation and on the engine and requires the same
/// element type, the same shape and values that agree to the rounding of `f32`.
fn assert_same(label: &str, compute: impl Fn(&mut dyn Ops) -> Result<TensorHandle, OpsError>) {
    let mut reference = RefOps::new(3);
    let expected = compute(&mut reference).unwrap_or_else(|error| panic!("{label}: {error}"));
    let expected = outcome(&mut reference, expected);
    let mut engine = engine_ops(3);
    let found = compute(engine.as_mut()).unwrap_or_else(|error| panic!("{label}: {error}"));
    let found = outcome(engine.as_mut(), found);
    assert_eq!(found.dtype, expected.dtype, "{label}");
    assert_eq!(found.shape, expected.shape, "{label}");
    assert_eq!(found.values.len(), expected.values.len(), "{label}");
    for (place, (one, other)) in found.values.iter().zip(&expected.values).enumerate() {
        let slack = 1e-5 * other.abs().max(1.0);
        assert!(
            (one - other).abs() <= slack,
            "{label}: element {place} is {one}, the reference gives {other}"
        );
    }
}

#[test]
fn every_function_of_one_tensor_agrees_with_the_reference() {
    for operation in [
        Unary::Neg,
        Unary::Abs,
        Unary::Exp,
        Unary::Tanh,
        Unary::Sigmoid,
        Unary::Relu,
        Unary::Gelu,
    ] {
        assert_same(operation.name(), |ops| {
            let input = float(ops, &[2, 3])?;
            ops.unary(operation, input)
        });
    }
    for operation in [Unary::Log, Unary::Sqrt] {
        assert_same(operation.name(), |ops| {
            let input = ops.tensor_f32(&[4], &[0.25, 1.0, 2.5, 9.0])?;
            ops.unary(operation, input)
        });
    }
}

#[test]
fn every_function_of_two_tensors_broadcasts_like_the_reference() {
    let shapes: [(&[usize], &[usize]); 5] = [
        (&[2, 3], &[2, 3]),
        (&[2, 3], &[3]),
        (&[2, 1], &[1, 3]),
        (&[], &[2, 2]),
        (&[4, 1, 2], &[3, 1]),
    ];
    for operation in [
        Binary::Add,
        Binary::Subtract,
        Binary::Multiply,
        Binary::Divide,
        Binary::Minimum,
        Binary::Maximum,
    ] {
        for (left, right) in shapes {
            assert_same(&format!("{} {left:?} {right:?}", operation.name()), |ops| {
                let one = float(ops, left)?;
                let other = float(ops, right)?;
                let shifted = ops.add_scalar(other, 0.21)?;
                ops.binary(operation, one, shifted)
            });
        }
    }
    assert_refused("shapes that do not fit", "EL-API-002", |ops| {
        let (one, other) = (float(ops, &[2, 3])?, float(ops, &[2])?);
        ops.add(one, other)
    });
    assert_refused("whole numbers in arithmetic", "EL-API-003", |ops| {
        let (one, other) = (float(ops, &[2])?, whole(ops, &[2], 5)?);
        ops.add(one, other)
    });
}

#[test]
fn comparing_and_choosing_agree_with_the_reference() {
    for comparison in [Comparison::Greater, Comparison::Equal] {
        assert_same(comparison.name(), |ops| {
            let one = ops.tensor_f32(&[2, 2], &[1.0, 2.0, 3.0, 4.0])?;
            let other = ops.tensor_f32(&[2], &[2.0, 2.0])?;
            ops.compare(comparison, one, other)
        });
        assert_same("whole numbers", |ops| {
            let one = ops.tensor_i64(&[3], &[1, 5, 3])?;
            let other = ops.tensor_i64(&[], &[3])?;
            ops.compare(comparison, one, other)
        });
        assert_same("truth values", |ops| {
            let one = ops.tensor_i64(&[4], &[0, 1, 0, 1])?;
            let other = ops.tensor_i64(&[4], &[0, 0, 1, 1])?;
            let one = ops.cast(one, DType::Bool)?;
            let other = ops.cast(other, DType::Bool)?;
            ops.compare(comparison, one, other)
        });
    }
    let condition = |ops: &mut dyn Ops| {
        let pattern = ops.tensor_i64(&[2, 1], &[1, 0])?;
        ops.cast(pattern, DType::Bool)
    };
    assert_same("where on numbers", |ops| {
        let condition = condition(ops)?;
        let (chosen, otherwise) = (float(ops, &[2, 3])?, ops.scalar(9.0)?);
        ops.where_(condition, chosen, otherwise)
    });
    assert_same("where on whole numbers", |ops| {
        let condition = condition(ops)?;
        let (chosen, otherwise) = (whole(ops, &[3], 7)?, whole(ops, &[2, 3], 11)?);
        ops.where_(condition, chosen, otherwise)
    });
    assert_same("where on truth values", |ops| {
        let condition = condition(ops)?;
        let chosen = ops.tensor_i64(&[3], &[1, 0, 1])?;
        let chosen = ops.cast(chosen, DType::Bool)?;
        let otherwise = ops.tensor_i64(&[], &[0])?;
        let otherwise = ops.cast(otherwise, DType::Bool)?;
        ops.where_(condition, chosen, otherwise)
    });
    assert_refused("two element types compared", "EL-API-003", |ops| {
        let (one, other) = (float(ops, &[2])?, whole(ops, &[2], 5)?);
        ops.compare(Comparison::Equal, one, other)
    });
    assert_refused("a condition of numbers", "EL-API-003", |ops| {
        let numbers = float(ops, &[2])?;
        ops.where_(numbers, numbers, numbers)
    });
    assert_refused("sources of two element types", "EL-API-003", |ops| {
        let condition = condition(ops)?;
        let (one, other) = (float(ops, &[3])?, whole(ops, &[3], 5)?);
        ops.where_(condition, one, other)
    });
}

/// Makes one tensor.
type Make = fn(&mut dyn Ops) -> Result<TensorHandle, OpsError>;

#[test]
fn every_conversion_agrees_with_the_reference() {
    let sources: [Make; 3] = [
        |ops| ops.tensor_f32(&[5], &[-2.7, -0.4, 0.0, 0.6, 3.9]),
        |ops| ops.tensor_i64(&[4], &[-3, 0, 1, 7]),
        |ops| {
            let pattern = ops.tensor_i64(&[3], &[1, 0, 1])?;
            ops.cast(pattern, DType::Bool)
        },
    ];
    for (place, source) in sources.iter().enumerate() {
        for target in [DType::F32, DType::I64, DType::Bool] {
            assert_same(&format!("source {place} to {target}"), |ops| {
                let input = source(ops)?;
                ops.cast(input, target)
            });
        }
    }
    for value in [f32::NAN, f32::INFINITY] {
        assert_refused("a number without a whole number", "EL-API-006", |ops| {
            let input = ops.tensor_f32(&[2], &[1.0, value])?;
            ops.cast(input, DType::I64)
        });
    }
}

#[test]
fn the_matrix_product_agrees_with_the_reference() {
    let shapes: [(&[usize], &[usize]); 4] = [
        (&[2, 3], &[3, 4]),
        (&[5, 2, 3], &[3, 2]),
        (&[2, 1, 3, 4], &[5, 4, 2]),
        (&[1, 1], &[1, 1]),
    ];
    for (left, right) in shapes {
        assert_same(&format!("matmul {left:?} {right:?}"), |ops| {
            let (one, other) = (float(ops, left)?, float(ops, right)?);
            ops.matmul(one, other)
        });
    }
    assert_refused("a vector", "EL-API-002", |ops| {
        let (one, other) = (float(ops, &[3])?, float(ops, &[3, 2])?);
        ops.matmul(one, other)
    });
    assert_refused("inner lengths that differ", "EL-API-002", |ops| {
        let (one, other) = (float(ops, &[2, 3])?, float(ops, &[4, 2])?);
        ops.matmul(one, other)
    });
}

#[test]
fn moving_elements_agrees_with_the_reference() {
    assert_same("transpose", |ops| {
        let input = float(ops, &[2, 3, 4])?;
        ops.transpose(input, 0, 2)
    });
    assert_same("reshape", |ops| {
        let input = float(ops, &[2, 3, 4])?;
        ops.reshape(input, &[4, 6])
    });
    assert_same("reshape to no axes", |ops| {
        let input = float(ops, &[1, 1])?;
        ops.reshape(input, &[])
    });
    assert_same("slice", |ops| {
        let input = float(ops, &[3, 4])?;
        ops.slice(input, 1, 1, 2)
    });
    assert_same("reshape after transpose", |ops| {
        let input = float(ops, &[2, 3])?;
        let turned = ops.transpose(input, 0, 1)?;
        ops.reshape(turned, &[6])
    });
    assert_refused("another number of elements", "EL-API-002", |ops| {
        let input = float(ops, &[2, 3])?;
        ops.reshape(input, &[4])
    });
    assert_refused("an axis that is not there", "EL-API-004", |ops| {
        let input = float(ops, &[2, 3])?;
        ops.transpose(input, 0, 2)
    });
    assert_refused("a slice beyond the end", "EL-API-002", |ops| {
        let input = float(ops, &[2, 3])?;
        ops.slice(input, 1, 2, 2)
    });
    assert_refused("a slice along no axis", "EL-API-004", |ops| {
        let input = ops.scalar(1.0)?;
        ops.slice(input, 0, 0, 1)
    });
}

#[test]
fn picking_by_index_agrees_with_the_reference() {
    let truth = |ops: &mut dyn Ops, shape: &[usize]| {
        let pattern = whole(ops, shape, 2)?;
        ops.cast(pattern, DType::Bool)
    };
    for axis in [0, 1] {
        assert_same("select numbers", |ops| {
            let (input, indices) = (float(ops, &[3, 3])?, ops.tensor_i64(&[4], &[2, 0, 0, 1])?);
            ops.select(input, axis, indices)
        });
        assert_same("select whole numbers", |ops| {
            let (input, indices) = (whole(ops, &[3, 3], 9)?, ops.tensor_i64(&[2], &[1, 1])?);
            ops.select(input, axis, indices)
        });
        assert_same("select truth values", |ops| {
            let (input, indices) = (truth(ops, &[3, 3])?, ops.tensor_i64(&[2], &[2, 0])?);
            ops.select(input, axis, indices)
        });
        assert_same("gather numbers", |ops| {
            let mut shape = [3, 3];
            shape[axis] = 2;
            let (input, indices) = (float(ops, &[3, 3])?, whole(ops, &shape, 3)?);
            ops.gather(input, axis, indices)
        });
    }
    assert_same("gather whole numbers", |ops| {
        let (input, indices) = (whole(ops, &[2, 4], 9)?, whole(ops, &[2, 1], 4)?);
        ops.gather(input, 1, indices)
    });
    assert_same("gather truth values", |ops| {
        let (input, indices) = (truth(ops, &[2, 4])?, whole(ops, &[2, 3], 4)?);
        ops.gather(input, 1, indices)
    });
    assert_same("indices that were computed", |ops| {
        let input = float(ops, &[3, 3])?;
        let largest = ops.argmax(input, 1)?;
        ops.gather(input, 1, largest)
    });

    for index in [3, -1] {
        assert_refused("select outside the axis", "EL-API-005", |ops| {
            let (input, indices) = (float(ops, &[3, 2])?, ops.tensor_i64(&[2], &[0, index])?);
            ops.select(input, 0, indices)
        });
        assert_refused("gather outside the axis", "EL-API-005", |ops| {
            let input = float(ops, &[2, 3])?;
            let indices = ops.tensor_i64(&[2, 1], &[0, index])?;
            ops.gather(input, 1, indices)
        });
    }
    assert_refused("computed indices outside the axis", "EL-API-005", |ops| {
        let input = float(ops, &[2, 3])?;
        let far = ops.tensor_f32(&[2, 1], &[1.0, 7.9])?;
        let indices = ops.cast(far, DType::I64)?;
        ops.gather(input, 1, indices)
    });
    assert_refused("indices with two axes", "EL-API-002", |ops| {
        let (input, indices) = (float(ops, &[3, 2])?, whole(ops, &[1, 2], 3)?);
        ops.select(input, 0, indices)
    });
    assert_refused("indices of numbers", "EL-API-003", |ops| {
        let (input, indices) = (float(ops, &[3, 2])?, float(ops, &[2])?);
        ops.select(input, 0, indices)
    });
    assert_refused("gather with another shape elsewhere", "EL-API-002", |ops| {
        let (input, indices) = (float(ops, &[2, 3])?, whole(ops, &[1, 1], 3)?);
        ops.gather(input, 1, indices)
    });
}

#[test]
fn folding_agrees_with_the_reference() {
    for reduction in [Reduction::Sum, Reduction::Mean, Reduction::Max] {
        for axis in [None, Some(0), Some(1), Some(2)] {
            assert_same(&format!("{} {axis:?}", reduction.name()), |ops| {
                let input = float(ops, &[2, 3, 4])?;
                ops.reduce(reduction, input, axis)
            });
        }
        assert_same("a single number", |ops| {
            let input = ops.scalar(-2.5)?;
            ops.reduce(reduction, input, None)
        });
    }
    assert_same("argmax", |ops| {
        let input = ops.tensor_f32(&[2, 3], &[1.0, 5.0, 5.0, -1.0, -3.0, -2.0])?;
        ops.argmax(input, 1)
    });
    for axis in [0, 1] {
        assert_same("softmax", |ops| {
            let input = float(ops, &[3, 4])?;
            ops.softmax(input, axis)
        });
        assert_same("log_softmax", |ops| {
            let input = float(ops, &[3, 4])?;
            let spread = ops.mul_scalar(input, 40.0)?;
            ops.log_softmax(spread, axis)
        });
    }
    assert_refused("an axis that is not there", "EL-API-004", |ops| {
        let input = float(ops, &[2, 3])?;
        ops.sum_axis(input, 2)
    });
    assert_refused("whole numbers", "EL-API-003", |ops| {
        let input = whole(ops, &[2, 3], 5)?;
        ops.softmax(input, 1)
    });
}

#[test]
fn the_composed_operations_agree_with_the_reference() {
    assert_same("layer_norm", |ops| {
        let input = float(ops, &[2, 3, 4])?;
        let gain = ops.tensor_f32(&[4], &[1.0, 0.5, 2.0, -1.0])?;
        let bias = ops.tensor_f32(&[4], &[0.0, 0.1, -0.2, 0.3])?;
        ops.layer_norm(input, gain, bias, 1e-5)
    });
    assert_same("rms_norm", |ops| {
        let input = float(ops, &[2, 4])?;
        let gain = ops.tensor_f32(&[4], &[1.0, 0.5, 2.0, -1.0])?;
        ops.rms_norm(input, gain, 1e-5)
    });
    assert_same("norm", |ops| {
        let input = float(ops, &[2, 4])?;
        ops.norm(input)
    });
    assert_same("zeros_like", |ops| {
        let input = float(ops, &[2, 4])?;
        ops.zeros_like(input)
    });
}
