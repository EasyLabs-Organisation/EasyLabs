//! A weight file as the source of a session: names, types and shapes from the header alone,
//! the numbers bit for bit, and only the tensors that were chosen.

mod common;

use common::{f32_bytes, reader_of, roomy_limits};
use easylabs_api::{WeightDType, WeightSource};
use easylabs_weights::{Dtype, WeightFile, WeightsBuilder};

/// A file with two matrices, a half precision vector and the state of an optimizer.
fn file() -> Vec<u8> {
    let mut builder = WeightsBuilder::new();
    builder
        .add_f32("a/weight", vec![2, 3], &[1.0, -0.0, 3.5, 4.0, 5.0, 6.0])
        .unwrap();
    builder
        .add_raw("b/bias", Dtype::Bf16, vec![2], vec![0x80, 0x3f, 0x00, 0xc0])
        .unwrap();
    builder
        .add_i64("state:optimizer:step", vec![1], &[7])
        .unwrap();
    builder.to_bytes(&roomy_limits()).unwrap()
}

#[test]
fn the_chosen_tensors_are_listed_and_read_bit_for_bit() {
    let mut source =
        WeightFile::new(reader_of(file()), |name| !name.starts_with("state:")).unwrap();
    assert_eq!(source.names(), ["a/weight", "b/bias"]);
    let info = source.info("a/weight").unwrap();
    assert_eq!((info.dtype, info.shape), (WeightDType::F32, vec![2, 3]));
    let info = source.info("b/bias").unwrap();
    assert_eq!((info.dtype, info.shape), (WeightDType::BF16, vec![2]));

    let mut bytes = [0xff; 24];
    source.read("a/weight", &mut bytes).unwrap();
    assert_eq!(bytes.to_vec(), f32_bytes(&[1.0, -0.0, 3.5, 4.0, 5.0, 6.0]));
    let mut bytes = [0; 4];
    source.read("b/bias", &mut bytes).unwrap();
    assert_eq!(bytes, [0x80, 0x3f, 0x00, 0xc0]);

    // A tensor that was left out does not exist for the session.
    assert_eq!(source.info("state:optimizer:step"), None);
    assert!(source.read("state:optimizer:step", &mut [0; 8]).is_err());
}

#[test]
fn a_buffer_of_another_size_is_refused() {
    let mut source =
        WeightFile::new(reader_of(file()), |name| !name.starts_with("state:")).unwrap();
    assert!(source.read("a/weight", &mut [0; 23]).is_err());
    assert!(source.read("a/weight", &mut [0; 25]).is_err());
}

#[test]
fn a_type_a_session_does_not_take_is_refused_before_a_number_is_read() {
    let error = WeightFile::new(reader_of(file()), |_| true).unwrap_err();
    assert_eq!(error.code(), "EL-WEIGHTS-026", "{error}");
    assert!(
        error.to_string().contains("state:optimizer:step"),
        "{error}"
    );
}
