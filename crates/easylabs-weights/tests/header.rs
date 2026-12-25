//! Reading the header of well-formed files: names, types, shapes, ranges and metadata.

mod common;

use common::{f32_bytes, file_with, header_of, roomy_limits};
use easylabs_weights::{Dtype, WeightLimits};

/// The file the upstream test `test_serialization` of huggingface/safetensors expects for
/// one F32 tensor `attn.0` of shape [1, 2, 3] holding 0.0 to 5.0.
pub const UPSTREAM_VECTOR: [u8; 96] = [
    64, 0, 0, 0, 0, 0, 0, 0, 123, 34, 97, 116, 116, 110, 46, 48, 34, 58, 123, 34, 100, 116, 121,
    112, 101, 34, 58, 34, 70, 51, 50, 34, 44, 34, 115, 104, 97, 112, 101, 34, 58, 91, 49, 44, 50,
    44, 51, 93, 44, 34, 100, 97, 116, 97, 95, 111, 102, 102, 115, 101, 116, 115, 34, 58, 91, 48,
    44, 50, 52, 93, 125, 125, 0, 0, 0, 0, 0, 0, 128, 63, 0, 0, 0, 64, 0, 0, 64, 64, 0, 0, 128, 64,
    0, 0, 160, 64,
];

#[test]
fn the_upstream_example_file_is_read() {
    let header = header_of(&UPSTREAM_VECTOR, &roomy_limits()).unwrap();
    assert_eq!(header.header_bytes(), 64);
    assert_eq!(header.data_start(), 72);
    assert_eq!(header.data_bytes(), 24);
    assert_eq!(header.file_bytes(), 96);
    assert_eq!(header.tensors().len(), 1);
    let tensor = header.tensor("attn.0").unwrap();
    assert_eq!(tensor.name(), "attn.0");
    assert_eq!(tensor.dtype(), Dtype::F32);
    assert_eq!(tensor.shape(), &[1, 2, 3]);
    assert_eq!(tensor.data_offsets(), (0, 24));
    assert_eq!(tensor.element_count(), 6);
    assert_eq!(tensor.byte_len(), 24);
    assert!(header.metadata().is_empty());
}

#[test]
fn tensors_are_listed_in_file_order_whatever_the_order_of_the_header() {
    let header = r#"{"b":{"dtype":"F32","shape":[2],"data_offsets":[4,12]},"a":{"dtype":"U8","shape":[4],"data_offsets":[0,4]}}"#;
    let bytes = file_with(header, &[0; 12]);
    let header = header_of(&bytes, &roomy_limits()).unwrap();
    let names: Vec<&str> = header.tensors().iter().map(|t| t.name()).collect();
    assert_eq!(names, ["a", "b"]);
    assert_eq!(header.tensor("b").unwrap().data_offsets(), (4, 12));
    assert!(header.tensor("c").is_none());
}

#[test]
fn metadata_is_read_as_text_pairs() {
    let header = r#"{"__metadata__":{"format":"pt","note":"ä \"quoted\""},"x":{"dtype":"BF16","shape":[],"data_offsets":[0,2]}}"#;
    let bytes = file_with(header, &[0x80, 0x3f]);
    let header = header_of(&bytes, &roomy_limits()).unwrap();
    let pairs: Vec<(&str, &str)> = header
        .metadata()
        .iter()
        .map(|(key, value)| (key.as_str(), value.as_str()))
        .collect();
    assert_eq!(pairs, [("format", "pt"), ("note", "ä \"quoted\"")]);
    let scalar = header.tensor("x").unwrap();
    assert_eq!(scalar.shape(), &[] as &[u64]);
    assert_eq!(scalar.element_count(), 1);
}

#[test]
fn empty_tensors_and_an_empty_file_are_allowed() {
    let bytes = file_with("{}      ", &[]);
    let header = header_of(&bytes, &roomy_limits()).unwrap();
    assert!(header.tensors().is_empty());

    // Two empty tensors share the offset of the next one; the format allows that.
    let header = r#"{"e1":{"dtype":"F32","shape":[0,3],"data_offsets":[4,4]},"a":{"dtype":"F32","shape":[1],"data_offsets":[0,4]},"e2":{"dtype":"I64","shape":[5,0],"data_offsets":[4,4]},"z":{"dtype":"U8","shape":[2],"data_offsets":[4,6]}}"#;
    let bytes = file_with(header, &[0; 6]);
    let header = header_of(&bytes, &roomy_limits()).unwrap();
    assert_eq!(header.tensor("e1").unwrap().element_count(), 0);
    assert_eq!(header.tensor("e2").unwrap().byte_len(), 0);
    assert_eq!(header.tensors().len(), 4);
}

#[test]
fn trailing_spaces_pad_the_header() {
    let header = r#"{"a":{"dtype":"F32","shape":[1],"data_offsets":[0,4]}}     "#;
    let bytes = file_with(header, &f32_bytes(&[1.5]));
    assert!(header_of(&bytes, &roomy_limits()).is_ok());
}

#[test]
fn every_dtype_of_the_format_is_known_with_its_size() {
    let sizes = [
        ("BOOL", 8),
        ("F4", 4),
        ("F6_E2M3", 6),
        ("F6_E3M2", 6),
        ("U8", 8),
        ("I8", 8),
        ("F8_E5M2", 8),
        ("F8_E4M3", 8),
        ("F8_E8M0", 8),
        ("F8_E4M3FNUZ", 8),
        ("F8_E5M2FNUZ", 8),
        ("I16", 16),
        ("U16", 16),
        ("F16", 16),
        ("BF16", 16),
        ("I32", 32),
        ("U32", 32),
        ("F32", 32),
        ("C64", 64),
        ("F64", 64),
        ("I64", 64),
        ("U64", 64),
    ];
    for (name, bits) in sizes {
        let dtype = Dtype::from_name(name).unwrap();
        assert_eq!(dtype.name(), name);
        assert_eq!(dtype.bits(), bits, "{name}");
    }
    assert_eq!(Dtype::from_name("f32"), None);
    assert_eq!(Dtype::from_name("F128"), None);
}

#[test]
fn sub_byte_types_need_whole_bytes() {
    let header = r#"{"q":{"dtype":"F4","shape":[1,2],"data_offsets":[0,1]}}"#;
    let bytes = file_with(header, &[0]);
    let header = header_of(&bytes, &roomy_limits()).unwrap();
    assert_eq!(header.tensor("q").unwrap().byte_len(), 1);
}

#[test]
fn the_limits_accept_a_file_exactly_at_each_bound() {
    let header =
        r#"{"__metadata__":{"k":"v"},"abc":{"dtype":"F32","shape":[1,1],"data_offsets":[0,4]}}"#;
    let bytes = file_with(header, &f32_bytes(&[2.0]));
    let exact = WeightLimits {
        max_header_bytes: header.len() as u64,
        max_tensors: 1,
        max_data_bytes: 4,
        max_name_bytes: 3,
        max_rank: 2,
        max_metadata_entries: 1,
    };
    assert!(header_of(&bytes, &exact).is_ok());
    assert!(header_of(&bytes, &WeightLimits::unbounded()).is_ok());
}
