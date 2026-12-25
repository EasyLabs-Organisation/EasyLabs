//! A handle names a tensor of the reference implementation that made it, in the step
//! that made it, and nothing else.

use easylabs_api::{Ops, RefOps};

#[test]
fn a_handle_of_one_instance_is_unknown_to_another() {
    let mut first = RefOps::new(0);
    let mut second = RefOps::new(0);
    let two = first.scalar(2.0).unwrap();
    let five = second.scalar(5.0).unwrap();
    assert_eq!(first.item(two), Ok(2.0));
    assert_eq!(second.item(five), Ok(5.0));
    let error = second.item(two).unwrap_err();
    assert_eq!(error.code(), "EL-API-001", "{error}");
    let error = first.item(five).unwrap_err();
    assert_eq!(error.code(), "EL-API-001", "{error}");
}

#[test]
fn instances_that_have_ended_as_many_steps_do_not_share_handles() {
    let mut first = RefOps::new(0);
    let mut second = RefOps::new(0);
    for _ in 0..3 {
        first.end_step();
        second.end_step();
    }
    let two = first.scalar(2.0).unwrap();
    let five = second.scalar(5.0).unwrap();
    assert_eq!(second.item(two).unwrap_err().code(), "EL-API-001");
    assert_eq!(first.item(five).unwrap_err().code(), "EL-API-001");
    // A handle of an ended step of the other instance is unknown too.
    first.end_step();
    assert_eq!(second.item(two).unwrap_err().code(), "EL-API-001");
    // A copy carries on with the tensors it copied and makes handles of its own.
    let mut copy = second.clone();
    assert_eq!(copy.item(five), Ok(5.0));
    let seven = copy.scalar(7.0).unwrap();
    assert_eq!(second.item(seven).unwrap_err().code(), "EL-API-001");
}

#[test]
fn many_instances_side_by_side_keep_their_tensors_apart() {
    let mut instances: Vec<RefOps> = (0..8).map(RefOps::new).collect();
    let handles: Vec<_> = instances
        .iter_mut()
        .enumerate()
        .map(|(index, ops)| ops.scalar(index as f32).unwrap())
        .collect();
    for (index, ops) in instances.iter_mut().enumerate() {
        for (other, handle) in handles.iter().enumerate() {
            let read = ops.item(*handle);
            if index == other {
                assert_eq!(read, Ok(index as f32));
            } else {
                assert_eq!(read.unwrap_err().code(), "EL-API-001");
            }
        }
    }
}
