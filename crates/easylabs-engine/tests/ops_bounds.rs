//! The tensor operations of the engine beyond the reference: the bounds of the engine,
//! derivatives, kept state, random numbers, and that no misuse reaches the library.

mod common;

use common::tensor_ops::{assert_refused, engine_ops, float, whole};
use easylabs_api::{
    Binary, Comparison, Distribution, Generator, Ops, Reduction, RefOps, TensorHandle, Unary,
};
use easylabs_ir::DType;

#[test]
fn the_bounds_of_the_engine_are_errors() {
    let mut ops = engine_ops(0);
    let ops = ops.as_mut();
    let six = ops
        .tensor_f32(&[1, 1, 2, 1, 1, 2], &[1.0, 2.0, 3.0, 4.0])
        .unwrap();
    assert_eq!(ops.shape(six).unwrap(), [1, 1, 2, 1, 1, 2]);
    let summed = ops.sum_axis(six, 2).unwrap();
    assert_eq!(ops.read(summed).unwrap(), [4.0, 6.0]);

    let seven = ops.tensor_f32(&[1; 7], &[1.0]).unwrap_err();
    assert_eq!(seven.code(), "EL-API-007");
    assert!(seven.to_string().contains("up to 6 axes"), "{seven}");
    assert_eq!(ops.reshape(six, &[1; 7]).unwrap_err().code(), "EL-API-007");

    let empty = ops.tensor_f32(&[2, 0], &[]).unwrap_err();
    assert_eq!(empty.code(), "EL-API-007");
    assert!(empty.to_string().contains("no empty tensors"), "{empty}");
    assert_eq!(ops.slice(six, 2, 0, 0).unwrap_err().code(), "EL-API-007");

    let large = ops.tensor_i64(&[1], &[1 << 31]).unwrap_err();
    assert_eq!(large.code(), "EL-API-007");
    let largest = ops
        .tensor_i64(&[2], &[i64::from(i32::MAX), -i64::from(i32::MAX)])
        .unwrap();
    assert_eq!(ops.dtype(largest).unwrap(), DType::I64);
    let beyond = ops.tensor_f32(&[1], &[3.0e9]).unwrap();
    assert_eq!(
        ops.cast(beyond, DType::I64).unwrap_err().code(),
        "EL-API-006"
    );

    assert_eq!(
        ops.tensor_f32(&[2, 2], &[1.0]).unwrap_err().code(),
        "EL-API-002"
    );
    assert_eq!(
        ops.tensor_f32(&[usize::MAX, 2], &[]).unwrap_err().code(),
        "EL-API-002"
    );
}

#[test]
fn a_handle_that_was_never_given_out_is_refused() {
    assert_refused("unknown handle", "EL-API-001", |ops| {
        ops.neg(TensorHandle::from_raw(u64::MAX - 5))
    });
    assert_refused("unknown handle", "EL-API-001", |ops| {
        ops.shape(TensorHandle::from_raw(77_000))
    });
    assert_refused("unknown handle", "EL-API-001", |ops| {
        ops.set_state("key", TensorHandle::from_raw(77_000))
    });
}

#[test]
fn derivatives_are_those_of_the_operations() {
    let mut ops = engine_ops(0);
    let ops = ops.as_mut();
    let plain = ops.tensor_f32(&[2, 2], &[1.0, -2.0, 3.0, 0.5]).unwrap();
    let variable = ops.watch(plain).unwrap();
    let unused = ops.watch(plain).unwrap();

    // d/dx sum(x * x) = 2x
    let squares = ops.square(variable).unwrap();
    let total = ops.sum(squares).unwrap();
    let gradients = ops.gradients(total, &[variable, unused]).unwrap();
    assert_eq!(ops.read(gradients[0]).unwrap(), [2.0, -4.0, 6.0, 1.0]);
    assert_eq!(ops.shape(gradients[0]).unwrap(), [2, 2]);
    // A tensor the result does not depend on has a gradient of zeros.
    assert_eq!(ops.read(gradients[1]).unwrap(), [0.0; 4]);

    // No gradient flows through a detached value: d/dx sum(x * detach(x)) = x.
    let variable = ops.watch(plain).unwrap();
    let constant = ops.detach(variable).unwrap();
    let product = ops.mul(variable, constant).unwrap();
    let total = ops.sum(product).unwrap();
    let gradients = ops.gradients(total, &[variable]).unwrap();
    assert_eq!(ops.read(gradients[0]).unwrap(), [1.0, -2.0, 3.0, 0.5]);

    // The largest element takes the whole gradient; a matrix product passes it on.
    let variable = ops.watch(plain).unwrap();
    let weights = ops.tensor_f32(&[2, 1], &[2.0, -1.0]).unwrap();
    let mixed = ops.matmul(variable, weights).unwrap();
    let largest = ops.reduce(Reduction::Max, mixed, None).unwrap();
    let gradients = ops.gradients(largest, &[variable]).unwrap();
    assert_eq!(ops.read(mixed).unwrap(), [4.0, 5.5]);
    assert_eq!(ops.read(gradients[0]).unwrap(), [0.0, 0.0, 2.0, -1.0]);

    // A result that depends on no starting point at all.
    let apart = ops.sum(plain).unwrap();
    let gradients = ops.gradients(apart, &[variable]).unwrap();
    assert_eq!(ops.read(gradients[0]).unwrap(), [0.0; 4]);
}

#[test]
fn a_derivative_that_makes_no_sense_is_refused() {
    let mut ops = engine_ops(0);
    let ops = ops.as_mut();
    let plain = ops.tensor_f32(&[2], &[1.0, 2.0]).unwrap();
    let variable = ops.watch(plain).unwrap();
    let total = ops.sum(variable).unwrap();

    let not_watched = ops.gradients(total, &[plain]).unwrap_err();
    assert_eq!(not_watched.code(), "EL-API-006");
    assert!(not_watched.to_string().contains("does not come from watch"));
    let many = ops.gradients(variable, &[variable]).unwrap_err();
    assert_eq!(many.code(), "EL-API-002");
    let whole = ops.tensor_i64(&[2], &[1, 2]).unwrap();
    assert_eq!(ops.watch(whole).unwrap_err().code(), "EL-API-003");
    assert_eq!(
        ops.gradients(whole, &[variable]).unwrap_err().code(),
        "EL-API-003"
    );
}

#[test]
fn state_is_kept_under_its_key() {
    let mut ops = engine_ops(0);
    let ops = ops.as_mut();
    assert_eq!(ops.state("velocity").unwrap(), None);
    let value = ops.tensor_f32(&[2], &[1.5, -2.0]).unwrap();
    ops.set_state("velocity", value).unwrap();
    let flags = ops.tensor_i64(&[2], &[3, 4]).unwrap();
    ops.set_state("seen", flags).unwrap();
    let kept = ops.state("velocity").unwrap().unwrap();
    assert_eq!(ops.read(kept).unwrap(), [1.5, -2.0]);
    let kept = ops.state("seen").unwrap().unwrap();
    assert_eq!(ops.dtype(kept).unwrap(), DType::I64);
    assert_eq!(ops.read(kept).unwrap(), [3.0, 4.0]);
    assert_eq!(ops.state("other").unwrap(), None);

    // Kept state is a plain value: nothing is derived through it.
    let variable = ops.watch(value).unwrap();
    let doubled = ops.mul_scalar(variable, 2.0).unwrap();
    ops.set_state("doubled", doubled).unwrap();
    let kept = ops.state("doubled").unwrap().unwrap();
    let total = ops.sum(kept).unwrap();
    let gradients = ops.gradients(total, &[variable]).unwrap();
    assert_eq!(ops.read(gradients[0]).unwrap(), [0.0, 0.0]);
}

#[test]
fn random_numbers_follow_the_seed_and_the_distribution() {
    let draw = |seed: u64, distribution: Distribution| {
        let mut ops = engine_ops(seed);
        let tensor = ops.random(distribution, &[50, 40]).unwrap();
        ops.read(tensor).unwrap()
    };
    let uniform = Distribution::Uniform {
        low: -2.0,
        high: 3.0,
    };
    let values = draw(5, uniform);
    assert_eq!(values, draw(5, uniform));
    assert_ne!(values, draw(6, uniform));
    assert!(values.iter().all(|value| (-2.0..3.0).contains(value)));

    let normal = Distribution::Normal {
        mean: 1.0,
        deviation: 0.5,
    };
    let values = draw(5, normal);
    let mean = values.iter().sum::<f32>() / values.len() as f32;
    let spread = (values
        .iter()
        .map(|value| (value - mean).powi(2))
        .sum::<f32>()
        / values.len() as f32)
        .sqrt();
    assert!((mean - 1.0).abs() < 0.05, "mean {mean}");
    assert!((spread - 0.5).abs() < 0.05, "deviation {spread}");

    // A second draw continues the stream instead of repeating it.
    let mut ops = engine_ops(5);
    let first = ops.random(uniform, &[4]).unwrap();
    let second = ops.random(uniform, &[4]).unwrap();
    assert_ne!(ops.read(first).unwrap(), ops.read(second).unwrap());

    assert_refused("a range without numbers", "EL-API-006", |ops| {
        ops.random(
            Distribution::Uniform {
                low: 1.0,
                high: 1.0,
            },
            &[2],
        )
    });
    assert_refused("a negative deviation", "EL-API-006", |ops| {
        ops.random(
            Distribution::Normal {
                mean: 0.0,
                deviation: -1.0,
            },
            &[2],
        )
    });
}

#[test]
fn uniform_numbers_stay_below_an_adjacent_bound_and_within_the_widest_range() {
    // The cases: the range from 1 to the next number holds only 1, and the
    // width of the widest range passes the largest f32.
    let mut implementations: [(&str, Box<dyn Ops>); 2] = [
        ("engine", engine_ops(0)),
        ("reference", Box::new(RefOps::new(0))),
    ];
    for (name, ops) in &mut implementations {
        for low in [1.0f32, -1.0, 0.0, 1e-38, -3e38, 1e30, f32::MAX.next_down()] {
            let narrow = Distribution::Uniform {
                low,
                high: low.next_up(),
            };
            let tensor = ops.random(narrow, &[1000]).unwrap();
            let values = ops.read(tensor).unwrap();
            assert!(
                values.iter().all(|value| *value == low),
                "{name}, {low}: {values:?}"
            );
        }
        let widest = Distribution::Uniform {
            low: -f32::MAX,
            high: f32::MAX,
        };
        let tensor = ops.random(widest, &[1000]).unwrap();
        let values = ops.read(tensor).unwrap();
        assert!(
            values
                .iter()
                .all(|value| (-f32::MAX..f32::MAX).contains(value)),
            "{name}: {:?}",
            values
                .iter()
                .find(|value| !(-f32::MAX..f32::MAX).contains(*value))
        );
        assert!(values.iter().any(|value| *value < -1e38), "{name}");
        assert!(values.iter().any(|value| *value > 1e38), "{name}");
    }
}

/// A pool of tensors of several element types and shapes, and operations picked at random
/// with operands and arguments picked at random: most calls are misuse. Each has to end as
/// a value or as an error of the operations themselves. An error of the kind "the engine
/// failed" would mean that a misuse reached the library unchecked.
#[test]
fn no_misuse_reaches_the_library() {
    let mut ops = engine_ops(1);
    let ops = ops.as_mut();
    let mut generator = Generator::new(2024);
    let shapes: [&[usize]; 7] = [&[], &[1], &[3], &[2, 3], &[3, 2], &[2, 1, 3], &[2, 3, 2, 1]];
    let mut pool = Vec::new();
    for shape in shapes {
        pool.push(float(ops, shape).unwrap());
        let numbers = whole(ops, shape, 3).unwrap();
        pool.push(numbers);
        pool.push(ops.cast(numbers, DType::Bool).unwrap());
    }
    let unaries = [Unary::Neg, Unary::Exp, Unary::Log, Unary::Sqrt, Unary::Gelu];
    let binaries = [Binary::Add, Binary::Divide, Binary::Maximum];
    let dtypes = [DType::F32, DType::I64, DType::Bool];
    let (mut values, mut refusals) = (0, 0);
    for _ in 0..3_000 {
        let mut pick = |count: usize| (generator.next_u64() % count as u64) as usize;
        let (one, other, third) = (
            pool[pick(pool.len())],
            pool[pick(pool.len())],
            pool[pick(pool.len())],
        );
        let (axis, start, length) = (pick(5), pick(4), pick(4));
        let shape = shapes[pick(shapes.len())];
        let result = match pick(19) {
            0 => ops.unary(unaries[pick(unaries.len())], one),
            1 => ops.binary(binaries[pick(binaries.len())], one, other),
            2 => ops.compare(Comparison::Greater, one, other),
            3 => ops.where_(one, other, third),
            4 => ops.cast(one, dtypes[pick(dtypes.len())]),
            5 => ops.matmul(one, other),
            6 => ops.transpose(one, axis, start),
            7 => ops.reshape(one, shape),
            8 => ops.slice(one, axis, start, length),
            9 => ops.select(one, axis, other),
            10 => ops.gather(one, axis, other),
            11 => ops.reduce(Reduction::Mean, one, (axis < 4).then_some(axis)),
            12 => ops.argmax(one, axis),
            13 => ops.softmax(one, axis),
            14 => ops.log_softmax(one, axis),
            15 => ops.detach(one),
            16 => ops.watch(one),
            17 => ops.gradients(one, &[other]).map(|gradients| gradients[0]),
            _ => ops.layer_norm(one, other, third, 1e-5),
        };
        match result {
            Ok(tensor) => {
                values += 1;
                ops.read(tensor).unwrap();
                if pool.len() < 200 {
                    pool.push(tensor);
                }
            }
            Err(error) => {
                refusals += 1;
                assert_ne!(error.code(), "EL-API-008", "{error}");
            }
        }
    }
    assert!(
        values > 300 && refusals > 300,
        "{values} values, {refusals} refusals"
    );
}

#[test]
fn whole_numbers_are_read_exactly() {
    // Above 2^24 an `f32` cannot tell neighbouring whole numbers apart. The engine reads
    // them exactly; the default of the interface refuses what it cannot read exactly.
    let large = [16_777_217_i64, -16_777_219, 0, 5];
    let mut engine = engine_ops(0);
    let tensor = engine.tensor_i64(&[4], &large).unwrap();
    assert_eq!(engine.read_i64(tensor).unwrap(), large);
    assert_eq!(engine.read(tensor).unwrap()[0], 16_777_216.0);

    let mut reference = RefOps::new(0);
    let small = [16_777_215_i64, -3, 0];
    let tensor = reference.tensor_i64(&[3], &small).unwrap();
    assert_eq!(reference.read_i64(tensor).unwrap(), small);
    // A whole number beyond those the reference keeps is refused as it is given, with
    // the same error as anywhere else.
    let edge = reference.tensor_i64(&[1], &[16_777_216]);
    assert_eq!(edge.unwrap_err().code(), "EL-API-007");

    // Truth values are 1 and 0; floating point numbers are refused.
    for ops in [engine.as_mut(), &mut reference as &mut dyn Ops] {
        let values = ops.tensor_i64(&[3], &[4, -2, 0]).unwrap();
        let zero = ops.tensor_i64(&[1], &[0]).unwrap();
        let positive = ops.compare(Comparison::Greater, values, zero).unwrap();
        assert_eq!(ops.read_i64(positive).unwrap(), [1, 0, 0]);
        let float = ops.scalar(1.5).unwrap();
        assert_eq!(ops.read_i64(float).unwrap_err().code(), "EL-API-003");
    }
}
