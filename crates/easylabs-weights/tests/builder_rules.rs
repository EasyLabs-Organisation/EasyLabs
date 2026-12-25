//! What the builder accepts is what the readers give back: every dtype, every shape and
//! every byte, and nothing a reader would refuse.

mod common;

use common::roomy_limits;
use easylabs_weights::{Dtype, Values, WeightsBuilder, WeightsError, WeightsReader};
use std::io::Cursor;

#[test]
fn a_bool_tensor_takes_only_the_bytes_zero_and_one() {
    let mut builder = WeightsBuilder::new();
    let refused = builder
        .add_raw("flags", Dtype::Bool, vec![3], vec![1, 0, 2])
        .unwrap_err();
    assert!(
        matches!(
            &refused,
            WeightsError::InvalidBool { name, index: 2, byte: 2 } if name == "flags"
        ),
        "{refused:?}"
    );
    assert_eq!(refused.code(), "EL-WEIGHTS-027");
    // Nothing was added: the name is still free.
    builder
        .add_raw("flags", Dtype::Bool, vec![3], vec![1, 0, 1])
        .unwrap();
    let bytes = builder.to_bytes(&roomy_limits()).unwrap();
    let mut reader = WeightsReader::new(Cursor::new(bytes), &roomy_limits()).unwrap();
    assert_eq!(
        reader.read_values("flags").unwrap(),
        Values::Bool(vec![true, false, true])
    );
}

#[test]
fn a_header_over_the_limit_is_refused_with_its_whole_length() {
    let value = "\u{1}".repeat(100_000);
    let mut builder = WeightsBuilder::new();
    builder.insert_metadata("note", value.as_str()).unwrap();
    builder.add_u8("x", vec![1], &[7]).unwrap();
    // Counted independently: the text the reader would see, padded to eight.
    let entry = r#"{"__metadata__":{"note":"#.len()
        + serde_json::to_string(&value).unwrap().len()
        + r#"},"x":{"dtype":"U8","shape":[1],"data_offsets":[0,1]}}"#.len();
    let padded = (entry as u64).next_multiple_of(8);
    let mut limits = roomy_limits();
    limits.max_header_bytes = 1_000;
    match builder.to_bytes(&limits).unwrap_err() {
        WeightsError::HeaderTooLarge { bytes, limit } => {
            assert_eq!((bytes, limit), (padded, 1_000));
        }
        other => panic!("{other:?}"),
    }
    // Exactly at the limit the header is written, and read back the same.
    limits.max_header_bytes = padded;
    let bytes = builder.to_bytes(&limits).unwrap();
    assert_eq!(u64::from_le_bytes(bytes[..8].try_into().unwrap()), padded);
    let reader = WeightsReader::new(Cursor::new(bytes), &limits).unwrap();
    assert_eq!(reader.header().metadata().get("note"), Some(&value));
}
