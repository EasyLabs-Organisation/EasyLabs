//! A handle names one tensor of one instance of the tensor operations: another instance
//! refuses it, also when it holds a tensor of the same shape.

mod common;

use common::tensor_ops::engine_ops;

#[test]
fn a_handle_of_another_instance_is_refused() {
    // The case: the first handle of a second instance once named the first
    // tensor of the first one.
    let mut first = engine_ops(0);
    let mut second = engine_ops(4);
    let mine = first.tensor_f32(&[2], &[50000.0, 100000.0]).unwrap();
    let foreign = second.scalar(1234.0).unwrap();
    assert_eq!(first.read(foreign).unwrap_err().code(), "EL-API-001");
    assert_eq!(second.read(mine).unwrap_err().code(), "EL-API-001");

    // The same between tensors of the same shape with other values.
    let same_shape = second.tensor_f32(&[2], &[1.0, 2.0]).unwrap();
    assert_eq!(first.neg(same_shape).unwrap_err().code(), "EL-API-001");
    assert_eq!(
        second.add(mine, same_shape).unwrap_err().code(),
        "EL-API-001"
    );
    assert_eq!(
        first.set_state("kept", same_shape).unwrap_err().code(),
        "EL-API-001"
    );

    // Each instance still reads its own tensors.
    assert_eq!(first.read(mine).unwrap(), [50000.0, 100000.0]);
    assert_eq!(second.read(same_shape).unwrap(), [1.0, 2.0]);
    assert_eq!(second.read(foreign).unwrap(), [1234.0]);
}

#[test]
fn handles_of_many_instances_never_meet() {
    // Instances made one after the other and side by side: no handle of one is known to
    // another.
    let mut instances: Vec<_> = (0..8).map(engine_ops).collect();
    let handles: Vec<_> = instances
        .iter_mut()
        .map(|ops| ops.scalar(1.0).unwrap())
        .collect();
    for (place, ops) in instances.iter_mut().enumerate() {
        for (other, handle) in handles.iter().enumerate() {
            let known = ops.read(*handle).is_ok();
            assert_eq!(known, place == other, "instance {place}, handle of {other}");
        }
    }
}
