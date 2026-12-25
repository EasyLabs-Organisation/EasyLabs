//! The recording of derivatives is walked back once: a derivation uses up the recording
//! of every result made before it, and a later use of one is refused with an error that
//! says so, before the library is reached.

mod common;

use common::tensor_ops::engine_ops;
use easylabs_api::{Ops, OpsError, TensorHandle};

/// Requires `result` to be the refusal of a result whose recording is used up.
fn used_up<T: std::fmt::Debug>(label: &str, result: Result<T, OpsError>) {
    let error = result.expect_err(label);
    assert_eq!(error.code(), "EL-API-007", "{label}: {error}");
    let message = error.to_string();
    assert!(message.contains("used up"), "{label}: {message}");
}

/// `sum(x * x)` with `x` watched from `[1, -2]`, and its intermediate `x * x`.
fn squares(ops: &mut dyn Ops) -> (TensorHandle, TensorHandle, TensorHandle) {
    let plain = ops.tensor_f32(&[2], &[1.0, -2.0]).unwrap();
    let variable = ops.watch(plain).unwrap();
    let squared = ops.square(variable).unwrap();
    let total = ops.sum(squared).unwrap();
    (variable, squared, total)
}

#[test]
fn a_result_whose_recording_a_derivation_used_up_is_refused() {
    let mut ops = engine_ops(0);
    let ops = ops.as_mut();

    // The same result twice: the second derivation finds nothing to walk back.
    let (variable, squared, total) = squares(ops);
    let gradients = ops.gradients(total, &[variable]).unwrap();
    assert_eq!(ops.read(gradients[0]).unwrap(), [2.0, -4.0]);
    used_up("the same result again", ops.gradients(total, &[variable]));
    // An operation on an intermediate of the used recording.
    used_up(
        "an operation on an intermediate",
        ops.mul(squared, variable),
    );
    // Their values can still be read and taken out of the recording.
    assert_eq!(ops.read(squared).unwrap(), [1.0, 4.0]);
    let constant = ops.detach(squared).unwrap();
    assert_eq!(ops.read(constant).unwrap(), [1.0, 4.0]);

    // Two results that share an intermediate, both made before the first derivation.
    let (variable, squared, total) = squares(ops);
    let other = ops.mean(squared).unwrap();
    ops.gradients(total, &[variable]).unwrap();
    used_up(
        "a second result made before",
        ops.gradients(other, &[variable]),
    );

    // A watched starting point stays usable, and a fresh recording can be derived.
    let tripled = ops.mul_scalar(variable, 3.0).unwrap();
    let again = ops.mul(tripled, variable).unwrap();
    let total = ops.sum(again).unwrap();
    let gradients = ops.gradients(total, &[variable]).unwrap();
    assert_eq!(ops.read(gradients[0]).unwrap(), [6.0, -12.0]);
    let (variable, _, total) = squares(ops);
    let gradients = ops.gradients(total, &[variable]).unwrap();
    assert_eq!(ops.read(gradients[0]).unwrap(), [2.0, -4.0]);
}

#[test]
fn a_derivation_that_is_refused_leaves_the_recording_as_it_was() {
    let mut ops = engine_ops(0);
    let ops = ops.as_mut();
    // Every way a derivation is refused before it walks back: a result of more than one
    // element, a tensor to derive by that does not come from `watch`, whole numbers.
    type Refusal = fn(&mut dyn Ops, TensorHandle, TensorHandle, TensorHandle) -> OpsError;
    let refusals: [(&str, Refusal); 5] = [
        ("a result of two elements", |ops, variable, squared, _| {
            ops.gradients(squared, &[variable]).unwrap_err()
        }),
        ("a tensor not from watch", |ops, _, squared, total| {
            ops.gradients(total, &[squared]).unwrap_err()
        }),
        (
            "one of two tensors not from watch",
            |ops, variable, _, total| {
                let plain = ops.tensor_f32(&[2], &[3.0, 4.0]).unwrap();
                ops.gradients(total, &[variable, plain]).unwrap_err()
            },
        ),
        ("a result of whole numbers", |ops, variable, _, _| {
            let whole = ops.tensor_i64(&[1], &[3]).unwrap();
            ops.gradients(whole, &[variable]).unwrap_err()
        }),
        (
            "a tensor of whole numbers to derive by",
            |ops, _, _, total| {
                let whole = ops.tensor_i64(&[2], &[3, 4]).unwrap();
                ops.gradients(total, &[whole]).unwrap_err()
            },
        ),
    ];
    for (label, refuse) in refusals {
        for repeats in 1..=3 {
            let (variable, squared, total) = squares(ops);
            for _ in 0..repeats {
                let error = refuse(ops, variable, squared, total);
                assert_ne!(error.code(), "EL-API-007", "{label}: {error}");
            }
            // The intermediate is still usable and the result can still be derived.
            let twice = ops.mul_scalar(squared, 2.0).unwrap();
            let doubled = ops.sum(twice).unwrap();
            let gradients = ops
                .gradients(total, &[variable])
                .unwrap_or_else(|error| panic!("{label}, {repeats} times: {error}"));
            assert_eq!(ops.read(gradients[0]).unwrap(), [2.0, -4.0], "{label}");
            // That derivation used the recording up, as every derivation does.
            used_up(label, ops.gradients(doubled, &[variable]));
        }
    }
}
