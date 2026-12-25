//! SHA-256 checksums of the whole file and of every tensor, for the manifest of a run.

mod common;

use common::{file_with, reader_of};

/// The upstream example file (see `tests/header.rs`).
const UPSTREAM_VECTOR: [u8; 96] = [
    64, 0, 0, 0, 0, 0, 0, 0, 123, 34, 97, 116, 116, 110, 46, 48, 34, 58, 123, 34, 100, 116, 121,
    112, 101, 34, 58, 34, 70, 51, 50, 34, 44, 34, 115, 104, 97, 112, 101, 34, 58, 91, 49, 44, 50,
    44, 51, 93, 44, 34, 100, 97, 116, 97, 95, 111, 102, 102, 115, 101, 116, 115, 34, 58, 91, 48,
    44, 50, 52, 93, 125, 125, 0, 0, 0, 0, 0, 0, 128, 63, 0, 0, 0, 64, 0, 0, 64, 64, 0, 0, 128, 64,
    0, 0, 160, 64,
];

/// Computed outside this crate, with `sha256sum` over the 96 bytes above.
const FILE_SHA256: &str = "2a86d7550f9791d6a7447c66874e5c86d824e292e17226b389a53341d4987f0d";
/// Computed outside this crate, with `sha256sum` over the last 24 bytes above.
const TENSOR_SHA256: &str = "e2c0a71510b5394df7773b63fb5f54372b84c3564e67811bde7d665be227976d";
/// SHA-256 of no bytes.
const EMPTY_SHA256: &str = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";

#[test]
fn the_checksums_match_an_independent_tool() {
    let mut reader = reader_of(UPSTREAM_VECTOR.to_vec());
    let sums = reader.checksums().unwrap();
    assert_eq!(sums.file_bytes, 96);
    assert_eq!(sums.file_sha256, FILE_SHA256);
    assert_eq!(sums.tensors.len(), 1);
    assert_eq!(sums.tensors[0].name, "attn.0");
    assert_eq!(sums.tensors[0].bytes, 24);
    assert_eq!(sums.tensors[0].sha256, TENSOR_SHA256);
    assert_eq!(reader.tensor_sha256("attn.0").unwrap(), TENSOR_SHA256);
    assert_eq!(
        reader.tensor_sha256("nope").unwrap_err().code(),
        "EL-WEIGHTS-025"
    );
}

#[test]
fn empty_tensors_have_the_checksum_of_no_bytes() {
    let header = r#"{"e":{"dtype":"F32","shape":[0],"data_offsets":[0,0]},"a":{"dtype":"U8","shape":[1],"data_offsets":[0,1]}}"#;
    let mut reader = reader_of(file_with(header, &[5]));
    let sums = reader.checksums().unwrap();
    let names: Vec<&str> = sums.tensors.iter().map(|t| t.name.as_str()).collect();
    assert_eq!(names, ["e", "a"]);
    assert_eq!(sums.tensors[0].sha256, EMPTY_SHA256);
    assert_eq!(reader.tensor_sha256("e").unwrap(), EMPTY_SHA256);
}

#[test]
fn the_checksums_serialize_for_a_manifest() {
    let mut reader = reader_of(UPSTREAM_VECTOR.to_vec());
    let json = serde_json::to_string(&reader.checksums().unwrap()).unwrap();
    assert_eq!(
        json,
        format!(
            r#"{{"file_bytes":96,"file_sha256":"{FILE_SHA256}","tensors":[{{"name":"attn.0","bytes":24,"sha256":"{TENSOR_SHA256}"}}]}}"#
        )
    );
}
