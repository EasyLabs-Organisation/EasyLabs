//! The reference implementation of the tensor operations: what each operation means.

use easylabs_api::{
    Binary, Comparison, Distribution, HostTensor, Ops, OpsError, Reduction, RefOps, TensorHandle,
    Unary,
};
use easylabs_ir::DType;

fn floats(ops: &mut RefOps, shape: &[usize], values: &[f32]) -> TensorHandle {
    ops.tensor_f32(shape, values).unwrap()
}

fn whole_numbers(ops: &mut RefOps, shape: &[usize], values: &[i64]) -> TensorHandle {
    ops.tensor_i64(shape, values).unwrap()
}

/// Shape and values of a tensor.
fn read(ops: &mut RefOps, tensor: TensorHandle) -> (Vec<usize>, Vec<f32>) {
    (ops.shape(tensor).unwrap(), ops.read(tensor).unwrap())
}

fn assert_close(found: &[f32], expected: &[f32]) {
    assert_eq!(found.len(), expected.len(), "{found:?} vs {expected:?}");
    for (one, other) in found.iter().zip(expected) {
        assert!((one - other).abs() <= 1e-5, "{found:?} vs {expected:?}");
    }
}

#[test]
fn tensors_keep_shape_type_and_values() {
    let mut ops = RefOps::new(0);
    let matrix = floats(&mut ops, &[2, 3], &[1.0, 2.0, 3.0, 4.0, 5.0, 6.0]);
    assert_eq!(ops.dtype(matrix), Ok(DType::F32));
    assert_eq!(
        read(&mut ops, matrix),
        (vec![2, 3], vec![1.0, 2.0, 3.0, 4.0, 5.0, 6.0])
    );

    let ids = whole_numbers(&mut ops, &[3], &[4, 0, 7]);
    assert_eq!(ops.dtype(ids), Ok(DType::I64));
    assert_eq!(ops.read(ids), Ok(vec![4.0, 0.0, 7.0]));

    let scalar = ops.scalar(2.5).unwrap();
    assert_eq!(read(&mut ops, scalar), (vec![], vec![2.5]));
    assert_eq!(ops.item(scalar), Ok(2.5));

    let filled = ops.full(&[2, 2], 7.0).unwrap();
    assert_eq!(read(&mut ops, filled), (vec![2, 2], vec![7.0; 4]));
    let zeros = ops.zeros_like(matrix).unwrap();
    assert_eq!(read(&mut ops, zeros), (vec![2, 3], vec![0.0; 6]));

    let host = HostTensor::i64(vec![2], vec![1, 2]).unwrap();
    let uploaded = ops.tensor(&host).unwrap();
    assert_eq!(ops.dtype(uploaded), Ok(DType::I64));
    let host = HostTensor::f32(vec![1], vec![0.5]).unwrap();
    let uploaded = ops.tensor(&host).unwrap();
    assert_eq!(ops.read(uploaded), Ok(vec![0.5]));
}

#[test]
fn values_that_do_not_match_the_shape_are_refused() {
    let mut ops = RefOps::new(0);
    let error = ops.tensor_f32(&[2, 2], &[1.0, 2.0, 3.0]).unwrap_err();
    assert_eq!(error.code(), "EL-API-002");
    assert_eq!(
        error.to_string(),
        "tensor: the shape [2, 2] holds 4 values, 3 were given"
    );
    assert_eq!(
        ops.tensor_f32(&[usize::MAX, 2], &[]).unwrap_err().code(),
        "EL-API-002"
    );
    assert_eq!(
        ops.full(&[usize::MAX, 2], 0.0).unwrap_err().code(),
        "EL-API-002"
    );

    let error = ops.tensor_i64(&[1], &[1 << 30]).unwrap_err();
    assert_eq!(error.code(), "EL-API-007");
    let many = floats(&mut ops, &[2], &[1.0, 2.0]);
    assert_eq!(ops.item(many).unwrap_err().code(), "EL-API-002");
}

#[test]
fn a_handle_ends_with_its_step() {
    let mut ops = RefOps::new(0);
    let before = floats(&mut ops, &[1], &[1.0]);
    assert!(ops.read(before).is_ok());

    ops.end_step();

    let error = ops.read(before).unwrap_err();
    assert_eq!(error.code(), "EL-API-001");
    assert!(
        error
            .to_string()
            .contains("a handle ends with the step that made it")
    );
    // A new tensor takes the place of the old one, and the old handle still does not
    // reach it.
    let after = floats(&mut ops, &[1], &[2.0]);
    assert_ne!(before, after);
    assert!(ops.read(before).is_err());
    assert_eq!(ops.read(after), Ok(vec![2.0]));
    assert!(ops.neg(before).is_err());
    assert!(ops.add(after, before).is_err());
    assert!(ops.read(TensorHandle::from_raw(u64::MAX)).is_err());
}

#[test]
fn state_outlives_the_step_that_kept_it() {
    let mut ops = RefOps::new(0);
    assert_eq!(ops.state("velocity"), Ok(None));
    let velocity = floats(&mut ops, &[2], &[0.5, -0.5]);
    ops.set_state("velocity", velocity).unwrap();
    ops.end_step();

    let kept = ops.state("velocity").unwrap().unwrap();
    assert_eq!(read(&mut ops, kept), (vec![2], vec![0.5, -0.5]));
    assert_eq!(ops.state_keys().collect::<Vec<_>>(), ["velocity"]);

    // Keeping a handle of an earlier step is refused.
    ops.end_step();
    assert_eq!(
        ops.set_state("velocity", kept).unwrap_err().code(),
        "EL-API-001"
    );
}

#[test]
fn the_shape_of_a_state_is_told_without_a_copy() {
    let mut ops = RefOps::new(0);
    assert_eq!(ops.state_shape("velocity"), Ok(None));
    let velocity = floats(&mut ops, &[2, 3], &[0.5; 6]);
    ops.set_state("velocity", velocity).unwrap();
    ops.end_step();
    let before = ops.scalar(0.0).unwrap();
    assert_eq!(ops.state_shape("velocity"), Ok(Some(vec![2, 3])));
    // No tensor was made between the two scalars: the state was not copied.
    let after = ops.scalar(0.0).unwrap();
    assert_eq!(after.raw(), before.raw() + 1);
}

#[test]
fn unary_functions_apply_to_every_element() {
    let mut ops = RefOps::new(0);
    let x = floats(&mut ops, &[4], &[-2.0, -0.5, 0.0, 1.5]);
    let apply = |ops: &mut RefOps, operation| {
        let result = ops.unary(operation, x).unwrap();
        ops.read(result).unwrap()
    };
    assert_close(&apply(&mut ops, Unary::Neg), &[2.0, 0.5, 0.0, -1.5]);
    assert_close(&apply(&mut ops, Unary::Abs), &[2.0, 0.5, 0.0, 1.5]);
    assert_close(&apply(&mut ops, Unary::Relu), &[0.0, 0.0, 0.0, 1.5]);
    assert_close(
        &apply(&mut ops, Unary::Exp),
        &[0.135_335_28, 0.606_530_66, 1.0, 4.481_689],
    );
    assert_close(
        &apply(&mut ops, Unary::Tanh),
        &[-0.964_027_6, -0.462_117_16, 0.0, 0.905_148_27],
    );
    assert_close(
        &apply(&mut ops, Unary::Sigmoid),
        &[0.119_202_92, 0.377_540_67, 0.5, 0.817_574_5],
    );
    // Reference values of the exact GELU, x * Phi(x).
    assert_close(
        &apply(&mut ops, Unary::Gelu),
        &[-0.045_500_26, -0.154_268_77, 0.0, 1.399_789_3],
    );

    let positive = floats(&mut ops, &[3], &[1.0, 4.0, 0.25]);
    let roots = ops.sqrt(positive).unwrap();
    assert_close(&ops.read(roots).unwrap(), &[1.0, 2.0, 0.5]);
    let logarithms = ops.log(positive).unwrap();
    assert_close(
        &ops.read(logarithms).unwrap(),
        &[0.0, 1.386_294_4, -1.386_294_4],
    );
    let squares = ops.square(x).unwrap();
    assert_close(&ops.read(squares).unwrap(), &[4.0, 0.25, 0.0, 2.25]);
}

#[test]
fn values_that_are_not_numbers_are_passed_on_not_hidden() {
    let mut ops = RefOps::new(0);
    let x = floats(&mut ops, &[2], &[f32::NAN, -1.0]);
    let relu = ops.relu(x).unwrap();
    assert!(ops.read(relu).unwrap()[0].is_nan());
    let logarithm = ops.log(x).unwrap();
    assert!(ops.read(logarithm).unwrap()[1].is_nan());
    let zero = ops.scalar(0.0).unwrap();
    let largest = ops.maximum(x, zero).unwrap();
    assert!(ops.read(largest).unwrap()[0].is_nan());
    let smallest = ops.minimum(zero, x).unwrap();
    assert!(ops.read(smallest).unwrap()[0].is_nan());
    let total = ops.max_axis(x, 0).unwrap();
    assert!(ops.read(total).unwrap()[0].is_nan());
}

#[test]
fn binary_functions_broadcast() {
    let mut ops = RefOps::new(0);
    let matrix = floats(&mut ops, &[2, 3], &[1.0, 2.0, 3.0, 4.0, 5.0, 6.0]);
    let row = floats(&mut ops, &[3], &[10.0, 20.0, 30.0]);
    let column = floats(&mut ops, &[2, 1], &[100.0, 200.0]);

    let sum = ops.add(matrix, row).unwrap();
    assert_eq!(
        read(&mut ops, sum),
        (vec![2, 3], vec![11.0, 22.0, 33.0, 14.0, 25.0, 36.0])
    );
    let sum = ops.add(column, matrix).unwrap();
    assert_eq!(
        read(&mut ops, sum),
        (vec![2, 3], vec![101.0, 102.0, 103.0, 204.0, 205.0, 206.0])
    );
    let outer = ops.mul(column, row).unwrap();
    assert_eq!(
        read(&mut ops, outer),
        (
            vec![2, 3],
            vec![1000.0, 2000.0, 3000.0, 2000.0, 4000.0, 6000.0]
        )
    );
    let difference = ops.sub(matrix, row).unwrap();
    assert_eq!(ops.read(difference).unwrap()[..3], [-9.0, -18.0, -27.0]);
    let quotient = ops.div(row, matrix).unwrap();
    assert_eq!(ops.read(quotient).unwrap()[..3], [10.0, 10.0, 10.0]);
    let smaller = ops.binary(Binary::Minimum, matrix, row).unwrap();
    assert_eq!(ops.read(smaller).unwrap(), [1.0, 2.0, 3.0, 4.0, 5.0, 6.0]);
    let four = ops.scalar(4.0).unwrap();
    let larger = ops.maximum(matrix, four).unwrap();
    assert_eq!(ops.read(larger).unwrap(), [4.0, 4.0, 4.0, 4.0, 5.0, 6.0]);
    let shifted = ops.add_scalar(row, 1.0).unwrap();
    assert_eq!(ops.read(shifted).unwrap(), [11.0, 21.0, 31.0]);
    let scaled = ops.mul_scalar(row, 0.5).unwrap();
    assert_eq!(ops.read(scaled).unwrap(), [5.0, 10.0, 15.0]);
}

#[test]
fn shapes_and_types_that_do_not_fit_are_refused_not_a_panic() {
    let mut ops = RefOps::new(0);
    let matrix = floats(&mut ops, &[2, 3], &[0.0; 6]);
    let pair = floats(&mut ops, &[2], &[0.0; 2]);
    let ids = whole_numbers(&mut ops, &[2, 3], &[0; 6]);

    let error = ops.add(matrix, pair).unwrap_err();
    assert_eq!(error.code(), "EL-API-002");
    assert_eq!(
        error.to_string(),
        "add: the shapes [2, 3] and [2] cannot be combined"
    );

    let error = ops.add(matrix, ids).unwrap_err();
    assert_eq!(
        error,
        OpsError::DType {
            operation: "add",
            expected: DType::F32,
            found: DType::I64,
        }
    );
    assert_eq!(error.code(), "EL-API-003");
    assert_eq!(
        error.to_string(),
        "add: the tensor holds i64 values, f32 is needed"
    );
    assert_eq!(ops.exp(ids).unwrap_err().code(), "EL-API-003");
    assert_eq!(ops.sum(ids).unwrap_err().code(), "EL-API-003");
    assert_eq!(ops.softmax(ids, 1).unwrap_err().code(), "EL-API-003");
    assert_eq!(
        ops.compare(Comparison::Greater, matrix, ids)
            .unwrap_err()
            .code(),
        "EL-API-003"
    );

    let error = ops.softmax(matrix, 2).unwrap_err();
    assert_eq!(
        error,
        OpsError::Axis {
            operation: "softmax",
            axis: 2,
            rank: 2,
        }
    );
    assert_eq!(error.code(), "EL-API-004");
    assert_eq!(ops.sum_axis(matrix, 5).unwrap_err().code(), "EL-API-004");
    assert_eq!(ops.argmax(matrix, 2).unwrap_err().code(), "EL-API-004");
    assert_eq!(
        ops.transpose(matrix, 0, 2).unwrap_err().code(),
        "EL-API-004"
    );
    assert_eq!(ops.slice(matrix, 2, 0, 1).unwrap_err().code(), "EL-API-004");
    assert_eq!(ops.reshape(matrix, &[4]).unwrap_err().code(), "EL-API-002");
    assert_eq!(ops.slice(matrix, 1, 2, 2).unwrap_err().code(), "EL-API-002");
    assert_eq!(
        ops.slice(matrix, 1, usize::MAX, 2).unwrap_err().code(),
        "EL-API-002"
    );
    assert_eq!(ops.matmul(matrix, matrix).unwrap_err().code(), "EL-API-002");
    assert_eq!(ops.matmul(matrix, pair).unwrap_err().code(), "EL-API-002");
    let scalar = ops.scalar(1.0).unwrap();
    assert_eq!(
        ops.layer_norm(scalar, scalar, scalar, 1e-5)
            .unwrap_err()
            .code(),
        "EL-API-002"
    );
    assert_eq!(
        ops.rms_norm(scalar, scalar, 1e-5).unwrap_err().code(),
        "EL-API-002"
    );
}

#[test]
fn comparisons_give_truth_values_that_choose_between_two_tensors() {
    let mut ops = RefOps::new(0);
    let x = floats(&mut ops, &[4], &[-1.0, 0.0, 2.0, 3.0]);
    let zero = ops.scalar(0.0).unwrap();

    let positive = ops.compare(Comparison::Greater, x, zero).unwrap();
    assert_eq!(ops.dtype(positive), Ok(DType::Bool));
    assert_eq!(ops.read(positive), Ok(vec![0.0, 0.0, 1.0, 1.0]));
    let is_zero = ops.compare(Comparison::Equal, x, zero).unwrap();
    assert_eq!(ops.read(is_zero), Ok(vec![0.0, 1.0, 0.0, 0.0]));

    let hundred = ops.scalar(100.0).unwrap();
    let chosen = ops.where_(positive, x, hundred).unwrap();
    assert_eq!(
        read(&mut ops, chosen),
        (vec![4], vec![100.0, 100.0, 2.0, 3.0])
    );

    // The condition has to hold truth values, and both sources the same element type.
    assert_eq!(ops.where_(x, x, x).unwrap_err().code(), "EL-API-003");
    let ids = whole_numbers(&mut ops, &[4], &[1, 2, 3, 4]);
    assert_eq!(
        ops.where_(positive, x, ids).unwrap_err().code(),
        "EL-API-003"
    );
    let chosen = ops.where_(positive, ids, ids).unwrap();
    assert_eq!(ops.dtype(chosen), Ok(DType::I64));

    let same = ops.compare(Comparison::Equal, ids, ids).unwrap();
    assert_eq!(ops.read(same), Ok(vec![1.0; 4]));
}

#[test]
fn casts_convert_between_the_element_types() {
    let mut ops = RefOps::new(0);
    let x = floats(&mut ops, &[4], &[-1.7, 0.0, 0.4, 2.9]);
    let whole = ops.cast(x, DType::I64).unwrap();
    assert_eq!(ops.dtype(whole), Ok(DType::I64));
    assert_eq!(ops.read(whole), Ok(vec![-1.0, 0.0, 0.0, 2.0]));
    let truth = ops.cast(x, DType::Bool).unwrap();
    assert_eq!(ops.read(truth), Ok(vec![1.0, 0.0, 1.0, 1.0]));
    let back = ops.cast(truth, DType::F32).unwrap();
    assert_eq!(ops.dtype(back), Ok(DType::F32));
    let sum = ops.sum(back).unwrap();
    assert_eq!(ops.item(sum), Ok(3.0));

    let broken = floats(&mut ops, &[1], &[f32::INFINITY]);
    assert_eq!(
        ops.cast(broken, DType::I64).unwrap_err().code(),
        "EL-API-006"
    );
}

#[test]
fn matmul_multiplies_the_last_two_axes() {
    let mut ops = RefOps::new(0);
    let left = floats(&mut ops, &[2, 3], &[1.0, 2.0, 3.0, 4.0, 5.0, 6.0]);
    let right = floats(&mut ops, &[3, 2], &[7.0, 8.0, 9.0, 10.0, 11.0, 12.0]);
    let product = ops.matmul(left, right).unwrap();
    assert_eq!(
        read(&mut ops, product),
        (vec![2, 2], vec![58.0, 64.0, 139.0, 154.0])
    );

    // A batch of two matrices times one matrix: the single matrix is used for both.
    let batch = floats(
        &mut ops,
        &[2, 2, 3],
        &[1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0],
    );
    let product = ops.matmul(batch, right).unwrap();
    assert_eq!(
        read(&mut ops, product),
        (
            vec![2, 2, 2],
            vec![58.0, 64.0, 139.0, 154.0, 7.0, 8.0, 9.0, 10.0]
        )
    );
    let identities = floats_identity(&mut ops);
    let product = ops.matmul(left, identities).unwrap();
    assert_eq!(read(&mut ops, product).0, vec![2, 2, 3]);
}

/// Two identity matrices of size 3 as one batch.
fn floats_identity(ops: &mut RefOps) -> TensorHandle {
    let one = [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0];
    floats(ops, &[2, 3, 3], &[one, one].concat())
}

#[test]
fn layout_operations_move_elements() {
    let mut ops = RefOps::new(0);
    let matrix = floats(&mut ops, &[2, 3], &[1.0, 2.0, 3.0, 4.0, 5.0, 6.0]);

    let turned = ops.transpose(matrix, 0, 1).unwrap();
    assert_eq!(
        read(&mut ops, turned),
        (vec![3, 2], vec![1.0, 4.0, 2.0, 5.0, 3.0, 6.0])
    );
    let same = ops.transpose(matrix, 1, 1).unwrap();
    assert_eq!(
        read(&mut ops, same),
        (vec![2, 3], vec![1.0, 2.0, 3.0, 4.0, 5.0, 6.0])
    );

    let cube = ops.reshape(matrix, &[1, 3, 2]).unwrap();
    assert_eq!(
        read(&mut ops, cube),
        (vec![1, 3, 2], vec![1.0, 2.0, 3.0, 4.0, 5.0, 6.0])
    );
    let swapped = ops.transpose(cube, 0, 2).unwrap();
    assert_eq!(
        read(&mut ops, swapped),
        (vec![2, 3, 1], vec![1.0, 3.0, 5.0, 2.0, 4.0, 6.0])
    );

    let middle = ops.slice(matrix, 1, 1, 2).unwrap();
    assert_eq!(
        read(&mut ops, middle),
        (vec![2, 2], vec![2.0, 3.0, 5.0, 6.0])
    );
    let last_row = ops.slice(matrix, 0, 1, 1).unwrap();
    assert_eq!(read(&mut ops, last_row), (vec![1, 3], vec![4.0, 5.0, 6.0]));
    let nothing = ops.slice(matrix, 1, 3, 0).unwrap();
    assert_eq!(read(&mut ops, nothing), (vec![2, 0], vec![]));

    let ids = whole_numbers(&mut ops, &[2, 2], &[1, 0, 0, 1]);
    let reshaped = ops.reshape(ids, &[4]).unwrap();
    assert_eq!(ops.dtype(reshaped), Ok(DType::I64));
}

#[test]
fn select_looks_up_rows_and_gather_picks_elements() {
    let mut ops = RefOps::new(0);
    let table = floats(&mut ops, &[3, 2], &[1.0, 2.0, 3.0, 4.0, 5.0, 6.0]);

    let ids = whole_numbers(&mut ops, &[4], &[2, 0, 2, 1]);
    let rows = ops.select(table, 0, ids).unwrap();
    assert_eq!(
        read(&mut ops, rows),
        (vec![4, 2], vec![5.0, 6.0, 1.0, 2.0, 5.0, 6.0, 3.0, 4.0])
    );
    let columns = whole_numbers(&mut ops, &[1], &[1]);
    let second = ops.select(table, 1, columns).unwrap();
    assert_eq!(read(&mut ops, second), (vec![3, 1], vec![2.0, 4.0, 6.0]));

    let answers = whole_numbers(&mut ops, &[3, 1], &[1, 0, 1]);
    let picked = ops.gather(table, 1, answers).unwrap();
    assert_eq!(read(&mut ops, picked), (vec![3, 1], vec![2.0, 3.0, 6.0]));

    let beyond = whole_numbers(&mut ops, &[1], &[3]);
    let error = ops.select(table, 0, beyond).unwrap_err();
    assert_eq!(
        error,
        OpsError::Index {
            operation: "select",
            index: 3,
            length: 3,
        }
    );
    assert_eq!(error.code(), "EL-API-005");
    let negative = whole_numbers(&mut ops, &[3, 1], &[0, -1, 0]);
    assert_eq!(
        ops.gather(table, 1, negative).unwrap_err().code(),
        "EL-API-005"
    );

    // Indices are whole numbers with one axis for select and the rank of the tensor for
    // gather.
    assert_eq!(
        ops.select(table, 0, table).unwrap_err().code(),
        "EL-API-003"
    );
    assert_eq!(
        ops.select(table, 0, answers).unwrap_err().code(),
        "EL-API-002"
    );
    assert_eq!(ops.gather(table, 1, ids).unwrap_err().code(), "EL-API-002");
}

#[test]
fn reductions_fold_all_elements_or_one_axis() {
    let mut ops = RefOps::new(0);
    let matrix = floats(&mut ops, &[2, 3], &[1.0, 5.0, 3.0, 4.0, 2.0, 6.0]);

    let total = ops.sum(matrix).unwrap();
    assert_eq!(read(&mut ops, total), (vec![], vec![21.0]));
    let mean = ops.mean(matrix).unwrap();
    assert_eq!(read(&mut ops, mean), (vec![], vec![3.5]));
    let largest = ops.reduce(Reduction::Max, matrix, None).unwrap();
    assert_eq!(ops.item(largest), Ok(6.0));

    let per_row = ops.sum_axis(matrix, 1).unwrap();
    assert_eq!(read(&mut ops, per_row), (vec![2, 1], vec![9.0, 12.0]));
    let per_column = ops.mean_axis(matrix, 0).unwrap();
    assert_eq!(
        read(&mut ops, per_column),
        (vec![1, 3], vec![2.5, 3.5, 4.5])
    );
    let largest = ops.max_axis(matrix, 1).unwrap();
    assert_eq!(read(&mut ops, largest), (vec![2, 1], vec![5.0, 6.0]));

    let best = ops.argmax(matrix, 1).unwrap();
    assert_eq!(ops.dtype(best), Ok(DType::I64));
    assert_eq!(read(&mut ops, best), (vec![2, 1], vec![1.0, 2.0]));
    let ties = floats(&mut ops, &[3], &[2.0, 2.0, 1.0]);
    let first = ops.argmax(ties, 0).unwrap();
    assert_eq!(ops.read(first), Ok(vec![0.0]));

    let three_four = floats(&mut ops, &[2], &[3.0, 4.0]);
    let norm = ops.norm(three_four).unwrap();
    assert_eq!(ops.item(norm), Ok(5.0));
}

#[test]
fn the_mean_and_the_maximum_of_nothing_are_refused() {
    let mut ops = RefOps::new(0);
    let empty = floats(&mut ops, &[2, 0], &[]);
    let total = ops.sum(empty).unwrap();
    assert_eq!(ops.item(total), Ok(0.0));
    assert_eq!(ops.mean(empty).unwrap_err().code(), "EL-API-002");
    assert_eq!(ops.max_axis(empty, 1).unwrap_err().code(), "EL-API-002");
    assert_eq!(ops.argmax(empty, 1).unwrap_err().code(), "EL-API-002");
    let per_row = ops.sum_axis(empty, 1).unwrap();
    assert_eq!(read(&mut ops, per_row), (vec![2, 1], vec![0.0, 0.0]));
}

#[test]
fn softmax_gives_shares_and_stays_finite_for_large_scores() {
    let mut ops = RefOps::new(0);
    let scores = floats(&mut ops, &[2, 3], &[1.0, 2.0, 3.0, 1000.0, 1000.0, 1000.0]);

    let shares = ops.softmax(scores, 1).unwrap();
    let third = 1.0 / 3.0;
    assert_close(
        &ops.read(shares).unwrap(),
        &[
            0.090_030_57,
            0.244_728_48,
            0.665_240_94,
            third,
            third,
            third,
        ],
    );
    let logarithms = ops.log_softmax(scores, 1).unwrap();
    let log_third = third.ln();
    assert_close(
        &ops.read(logarithms).unwrap(),
        &[
            -2.407_606, -1.407_606, -0.407_606, log_third, log_third, log_third,
        ],
    );

    // Along the other axis each column is normalized.
    let shares = ops.softmax(scores, 0).unwrap();
    let values = ops.read(shares).unwrap();
    assert_close(&[values[0] + values[3]], &[1.0]);
    assert!(values.iter().all(|value| value.is_finite()));
}

#[test]
fn the_norms_normalize_the_last_axis() {
    let mut ops = RefOps::new(0);
    let x = floats(&mut ops, &[2, 2], &[1.0, 3.0, -2.0, 2.0]);
    let gain = floats(&mut ops, &[2], &[1.0, 2.0]);
    let bias = floats(&mut ops, &[2], &[0.5, 0.0]);

    // Each row has mean m and deviation s; (x - m) / s is -1 and 1.
    let normalized = ops.layer_norm(x, gain, bias, 0.0).unwrap();
    assert_eq!(read(&mut ops, normalized).0, vec![2, 2]);
    assert_close(&ops.read(normalized).unwrap(), &[-0.5, 2.0, -0.5, 2.0]);

    // The root mean square of [1, 3] is sqrt(5), of [-2, 2] it is 2.
    let normalized = ops.rms_norm(x, gain, 0.0).unwrap();
    let root = 5f32.sqrt();
    assert_close(
        &ops.read(normalized).unwrap(),
        &[1.0 / root, 6.0 / root, -1.0, 2.0],
    );
}

#[test]
fn the_norms_of_very_large_and_very_small_values_stay_right() {
    let mut ops = RefOps::new(0);
    // The squares of 1e20 pass the largest f32, those of 1e-30 vanish below the smallest.
    for size in [1e20f32, 1e38, 1e-30] {
        let x = floats(&mut ops, &[2], &[size, -size]);
        let gain = floats(&mut ops, &[2], &[1.0, 1.0]);
        let bias = floats(&mut ops, &[2], &[0.0, 0.0]);
        let normalized = ops.layer_norm(x, gain, bias, 0.0).unwrap();
        assert_close(&ops.read(normalized).unwrap(), &[1.0, -1.0]);
        let normalized = ops.rms_norm(x, gain, 0.0).unwrap();
        assert_close(&ops.read(normalized).unwrap(), &[1.0, -1.0]);
        let pair = floats(&mut ops, &[2], &[size, size]);
        let norm = ops.norm(pair).unwrap();
        let found = ops.item(norm).unwrap();
        let expected = 2f32.sqrt() * size;
        assert!(
            (found - expected).abs() <= 1e-6 * expected,
            "{found} vs {expected}"
        );
    }
    // The norm of zeros, and of nothing, is 0.
    let zeros = floats(&mut ops, &[3], &[0.0; 3]);
    let norm = ops.norm(zeros).unwrap();
    assert_eq!(ops.item(norm), Ok(0.0));
    let nothing = floats(&mut ops, &[0], &[]);
    let norm = ops.norm(nothing).unwrap();
    assert_eq!(ops.item(norm), Ok(0.0));
}

#[test]
fn random_numbers_repeat_with_the_seed_and_carry_on_across_steps() {
    let draw = |ops: &mut RefOps, distribution| {
        let tensor = ops.random(distribution, &[2, 50]).unwrap();
        (ops.shape(tensor).unwrap(), ops.read(tensor).unwrap())
    };
    let uniform = Distribution::Uniform {
        low: -1.0,
        high: 3.0,
    };
    let normal = Distribution::Normal {
        mean: 0.0,
        deviation: 0.5,
    };

    let mut first = RefOps::new(42);
    let mut second = RefOps::new(42);
    let mut other = RefOps::new(43);
    let (shape, values) = draw(&mut first, uniform);
    assert_eq!(shape, [2, 50]);
    assert!(values.iter().all(|value| (-1.0..3.0).contains(value)));
    assert_eq!(values, draw(&mut second, uniform).1);
    assert_ne!(values, draw(&mut other, uniform).1);

    first.end_step();
    let next = draw(&mut first, uniform).1;
    assert_ne!(values, next, "a new step draws new numbers");
    assert_eq!(
        next,
        draw(&mut second, uniform).1,
        "with or without a step in between"
    );

    let bell = draw(&mut first, normal).1;
    assert!(
        bell.iter()
            .all(|value| value.is_finite() && value.abs() < 5.0)
    );
    assert_eq!(bell, draw(&mut second, normal).1);
}

#[test]
fn distributions_that_hold_no_number_are_refused() {
    let mut ops = RefOps::new(0);
    for distribution in [
        Distribution::Uniform {
            low: 1.0,
            high: 1.0,
        },
        Distribution::Uniform {
            low: 0.0,
            high: f32::INFINITY,
        },
        Distribution::Normal {
            mean: 0.0,
            deviation: -1.0,
        },
        Distribution::Normal {
            mean: f32::NAN,
            deviation: 1.0,
        },
    ] {
        let error = ops.random(distribution, &[2]).unwrap_err();
        assert_eq!(error.code(), "EL-API-006", "{distribution:?}");
    }
}

#[test]
fn the_reference_implementation_does_not_derive() {
    let mut ops = RefOps::new(0);
    let x = floats(&mut ops, &[2], &[1.0, 2.0]);
    let watched = ops.watch(x).unwrap();
    assert_ne!(watched, x);
    assert_eq!(ops.read(watched), Ok(vec![1.0, 2.0]));
    let constant = ops.detach(x).unwrap();
    assert_eq!(ops.read(constant), Ok(vec![1.0, 2.0]));
    let total = ops.sum(watched).unwrap();

    let error = ops.gradients(total, &[watched]).unwrap_err();
    assert_eq!(error.code(), "EL-API-007");
    assert_eq!(
        error.to_string(),
        "gradients is not available here: the reference implementation computes values only, \
         no derivatives"
    );
    // A handle that is not valid is reported as that, not as a missing feature.
    let stale = TensorHandle::from_raw(999);
    assert_eq!(
        ops.gradients(stale, &[watched]).unwrap_err().code(),
        "EL-API-001"
    );
}

#[test]
fn an_index_outside_its_axis_is_refused_even_where_nothing_is_picked() {
    // With no rows there is nothing to copy, but 2 is still no position on an axis of
    // length 2.
    let mut ops = RefOps::new(0);
    let empty = floats(&mut ops, &[0, 2], &[]);
    let beyond = whole_numbers(&mut ops, &[1], &[2]);
    assert_eq!(
        ops.select(empty, 1, beyond).unwrap_err(),
        OpsError::Index {
            operation: "select",
            index: 2,
            length: 2,
        }
    );
    let negative = whole_numbers(&mut ops, &[1], &[-1]);
    assert_eq!(
        ops.select(empty, 1, negative).unwrap_err().code(),
        "EL-API-005"
    );
    // Inside the axis, the result has no rows either.
    let inside = whole_numbers(&mut ops, &[1], &[1]);
    let picked = ops.select(empty, 1, inside).unwrap();
    assert_eq!(read(&mut ops, picked), (vec![0, 1], vec![]));
}
