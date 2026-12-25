//! Shapes without tensors: broadcasting, named lengths and the check of a tensor against a
//! type.

mod common;

use common::{floats, named};
use easylabs_api::shape::{ShapeFault, bind, broadcast, broadcast_fixed, describe, resolve};
use easylabs_ir::{DType, Dim};
use std::collections::BTreeMap;

fn fixed(length: usize) -> Dim {
    Dim::Fixed(length)
}

#[test]
fn shapes_are_described_like_a_signature() {
    assert_eq!(describe(&[named("batch"), fixed(32)]), "[batch, 32]");
    assert_eq!(describe(&[]), "[]");
}

#[test]
fn equal_shapes_combine_to_themselves() {
    let shape = [named("batch"), named("seq"), fixed(32)];
    assert_eq!(broadcast(&shape, &shape), Ok(shape.to_vec()));
}

#[test]
fn an_axis_of_length_one_and_a_missing_axis_take_the_other_length() {
    let full = [named("batch"), named("seq"), fixed(32)];
    assert_eq!(broadcast(&full, &[fixed(32)]), Ok(full.to_vec()));
    assert_eq!(broadcast(&[fixed(32)], &full), Ok(full.to_vec()));
    assert_eq!(broadcast(&full, &[fixed(1), fixed(32)]), Ok(full.to_vec()));
    assert_eq!(broadcast(&full, &[]), Ok(full.to_vec()));
    assert_eq!(
        broadcast(&[fixed(4), fixed(1)], &[fixed(1), fixed(5)]),
        Ok(vec![fixed(4), fixed(5)])
    );
}

#[test]
fn lengths_that_nothing_proves_equal_do_not_combine() {
    let fault = broadcast(&[named("batch"), fixed(4)], &[named("batch"), fixed(3)]).unwrap_err();
    assert_eq!(
        fault,
        ShapeFault::Incompatible {
            left: "[batch, 4]".to_owned(),
            right: "[batch, 3]".to_owned(),
        }
    );
    assert_eq!(fault.code(), "EL-API-121");
    assert!(broadcast(&[named("batch")], &[named("seq")]).is_err());
    assert!(broadcast(&[named("batch")], &[fixed(8)]).is_err());
}

#[test]
fn fixed_shapes_follow_the_same_rule() {
    assert_eq!(broadcast_fixed(&[2, 3], &[3]), Some(vec![2, 3]));
    assert_eq!(broadcast_fixed(&[2, 1], &[1, 3]), Some(vec![2, 3]));
    assert_eq!(broadcast_fixed(&[], &[2, 3]), Some(vec![2, 3]));
    assert_eq!(broadcast_fixed(&[0, 3], &[1, 3]), Some(vec![0, 3]));
    assert_eq!(broadcast_fixed(&[2, 3], &[2]), None);
    assert_eq!(broadcast_fixed(&[2, 3], &[4, 3]), None);
}

#[test]
fn named_lengths_are_replaced_by_their_values() {
    let sizes = BTreeMap::from([("batch".to_owned(), 8), ("seq".to_owned(), 16)]);
    let shape = [named("batch"), named("seq"), fixed(32)];
    assert_eq!(resolve(&shape, &sizes), Ok(vec![8, 16, 32]));

    let fault = resolve(&[named("heads")], &sizes).unwrap_err();
    assert_eq!(
        fault,
        ShapeFault::UnknownSymbol {
            symbol: "heads".to_owned()
        }
    );
    assert_eq!(fault.code(), "EL-API-122");
    assert_eq!(fault.to_string(), "nothing states the length \"heads\"");
}

#[test]
fn the_first_tensor_decides_a_named_length_and_later_ones_are_held_to_it() {
    let expected = floats(&[named("batch"), named("seq"), fixed(4)]);
    let mut sizes = BTreeMap::new();

    bind(&expected, DType::F32, &[8, 16, 4], &mut sizes).unwrap();
    assert_eq!(
        sizes,
        BTreeMap::from([("batch".to_owned(), 8), ("seq".to_owned(), 16)])
    );
    bind(&expected, DType::F32, &[8, 16, 4], &mut sizes).unwrap();

    let fault = bind(&expected, DType::F32, &[9, 16, 4], &mut sizes).unwrap_err();
    assert_eq!(
        fault,
        ShapeFault::Conflict {
            symbol: "batch".to_owned(),
            bound: 8,
            found: 9,
        }
    );
    assert_eq!(fault.code(), "EL-API-126");
}

#[test]
fn a_tensor_of_the_wrong_type_rank_or_length_is_refused() {
    let expected = floats(&[named("batch"), fixed(4)]);
    let mut sizes = BTreeMap::new();

    let fault = bind(&expected, DType::I64, &[8, 4], &mut sizes).unwrap_err();
    assert_eq!(fault.code(), "EL-API-123");
    assert_eq!(
        fault.to_string(),
        "the tensor holds i64 values, f32 is needed"
    );

    let fault = bind(&expected, DType::F32, &[8, 2, 4], &mut sizes).unwrap_err();
    assert_eq!(
        fault,
        ShapeFault::Rank {
            expected: 2,
            found: 3
        }
    );
    assert_eq!(fault.code(), "EL-API-124");

    let fault = bind(&expected, DType::F32, &[8, 5], &mut sizes).unwrap_err();
    assert_eq!(
        fault,
        ShapeFault::Length {
            axis: 1,
            expected: 4,
            found: 5,
        }
    );
    assert_eq!(fault.code(), "EL-API-125");
    assert!(sizes.is_empty(), "a refused tensor binds no length");
}

#[test]
fn one_name_used_twice_in_a_shape_needs_one_length() {
    let square = floats(&[named("seq"), named("seq")]);
    let mut sizes = BTreeMap::new();
    assert!(bind(&square, DType::F32, &[4, 5], &mut sizes).is_err());
    assert!(sizes.is_empty());
    bind(&square, DType::F32, &[4, 4], &mut sizes).unwrap();
    assert_eq!(sizes["seq"], 4);
}
