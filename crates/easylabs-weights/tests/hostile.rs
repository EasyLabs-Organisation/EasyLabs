//! Files made to hurt the reader. Each is refused with its own code, without a crash and
//! before anything is reserved for what the file claims.
//!
//! Several files claim far more memory than the build cap of 12 GiB allows (40 GB, 400 MB
//! times a billion, 2^64 bytes). Had the reader reserved what they claim, the process would
//! have aborted instead of returning the expected code.

mod common;

use common::{f32_bytes, file_with, header_of, refusal, roomy_limits};
use easylabs_weights::{WeightLimits, WeightsError};
use std::collections::BTreeSet;

const ONE_F32: &str = r#"{"a":{"dtype":"F32","shape":[1],"data_offsets":[0,4]}}"#;

fn entry(name: &str, dtype: &str, shape: &str, offsets: &str) -> String {
    format!(r#""{name}":{{"dtype":"{dtype}","shape":{shape},"data_offsets":{offsets}}}"#)
}

fn one(dtype: &str, shape: &str, offsets: &str, data: usize) -> Vec<u8> {
    file_with(
        &format!("{{{}}}", entry("t", dtype, shape, offsets)),
        &vec![0; data],
    )
}

fn with_prefix(stated: u64, rest: &[u8]) -> Vec<u8> {
    let mut bytes = stated.to_le_bytes().to_vec();
    bytes.extend_from_slice(rest);
    bytes
}

#[test]
fn a_file_shorter_than_the_length_prefix_is_refused() {
    assert_eq!(refusal(&[]), "EL-WEIGHTS-002");
    assert_eq!(refusal(&[1, 0, 0]), "EL-WEIGHTS-002");
}

#[test]
fn a_header_longer_than_the_file_is_refused_without_reserving_it() {
    assert_eq!(refusal(&with_prefix(1_000, b"{}")), "EL-WEIGHTS-004");
    // 100 GB of header claimed in a file of ten bytes, with no bound from the caller.
    let unbounded = WeightLimits::unbounded();
    let error = header_of(&with_prefix(100 << 30, b"{}"), &unbounded).unwrap_err();
    assert_eq!(error.code(), "EL-WEIGHTS-004");
    let error = header_of(&with_prefix(u64::MAX, b"{}"), &unbounded).unwrap_err();
    assert_eq!(error.code(), "EL-WEIGHTS-004");
}

#[test]
fn a_header_over_the_limit_is_refused_before_it_is_read() {
    assert_eq!(refusal(&with_prefix(u64::MAX, b"{}")), "EL-WEIGHTS-003");
    let bytes = file_with(ONE_F32, &[0; 4]);
    let limits = WeightLimits {
        max_header_bytes: ONE_F32.len() as u64 - 1,
        ..roomy_limits()
    };
    assert_eq!(
        header_of(&bytes, &limits).unwrap_err().code(),
        "EL-WEIGHTS-003"
    );
}

#[test]
fn data_over_the_limit_is_refused() {
    let bytes = file_with(ONE_F32, &[0; 4]);
    let limits = WeightLimits {
        max_data_bytes: 3,
        ..roomy_limits()
    };
    assert_eq!(
        header_of(&bytes, &limits).unwrap_err().code(),
        "EL-WEIGHTS-005"
    );
}

#[test]
fn a_header_that_is_not_utf8_is_refused() {
    let mut header = br#"{"a":{"dtype":"F32","shape":[1],"data_offsets":[0,4]}}"#.to_vec();
    header[2] = 0xff;
    let bytes = with_prefix(header.len() as u64, &[header, vec![0; 4]].concat());
    assert_eq!(refusal(&bytes), "EL-WEIGHTS-006");
    let lone_surrogate_half = with_prefix(4, &[b'{', 0xed, 0xa0, 0x80]);
    assert_eq!(refusal(&lone_surrogate_half), "EL-WEIGHTS-006");
}

#[test]
fn a_header_that_is_not_one_json_object_is_refused() {
    assert_eq!(refusal(&file_with("", &[])), "EL-WEIGHTS-007");
    assert_eq!(refusal(&file_with("[]", &[])), "EL-WEIGHTS-007");
    assert_eq!(refusal(&file_with(" {}", &[])), "EL-WEIGHTS-007");
    assert_eq!(refusal(&file_with(r#"{"a":"#, &[])), "EL-WEIGHTS-008");
    assert_eq!(refusal(&file_with("{} {}", &[])), "EL-WEIGHTS-008");
    assert_eq!(refusal(&file_with("{}\0\0", &[])), "EL-WEIGHTS-008");
    assert_eq!(
        refusal(&file_with(r#"{"__metadata__":{"k":1}}"#, &[])),
        "EL-WEIGHTS-008"
    );
    assert_eq!(
        refusal(&file_with(r#"{"__metadata__":{"k":{"deep":"x"}}}"#, &[])),
        "EL-WEIGHTS-008"
    );
    assert_eq!(refusal(&file_with(r#"{"a":[1,2]}"#, &[])), "EL-WEIGHTS-008");
}

#[test]
fn a_key_twice_is_refused_wherever_it_is() {
    let a = entry("a", "F32", "[1]", "[0,4]");
    let twice = file_with(&format!("{{{a},{a}}}"), &[0; 4]);
    assert_eq!(refusal(&twice), "EL-WEIGHTS-009");
    let meta_twice = file_with(r#"{"__metadata__":{},"__metadata__":{}}"#, &[]);
    assert_eq!(refusal(&meta_twice), "EL-WEIGHTS-009");
    let meta_key_twice = file_with(r#"{"__metadata__":{"k":"1","k":"2"}}"#, &[]);
    assert_eq!(refusal(&meta_key_twice), "EL-WEIGHTS-009");
    let field_twice = file_with(
        r#"{"a":{"dtype":"F32","dtype":"U8","shape":[1],"data_offsets":[0,4]}}"#,
        &[0; 4],
    );
    assert_eq!(refusal(&field_twice), "EL-WEIGHTS-009");
}

#[test]
fn more_tensors_or_metadata_than_allowed_are_refused() {
    let entries: Vec<String> = (0..11)
        .map(|index| {
            entry(
                &format!("t{index}"),
                "U8",
                "[1]",
                &format!("[{index},{}]", index + 1),
            )
        })
        .collect();
    let bytes = file_with(&format!("{{{}}}", entries.join(",")), &[0; 11]);
    let limits = WeightLimits {
        max_tensors: 10,
        ..roomy_limits()
    };
    assert_eq!(
        header_of(&bytes, &limits).unwrap_err().code(),
        "EL-WEIGHTS-010"
    );

    let pairs: Vec<String> = (0..65).map(|index| format!(r#""k{index}":"v""#)).collect();
    let bytes = file_with(
        &format!(r#"{{"__metadata__":{{{}}}}}"#, pairs.join(",")),
        &[],
    );
    assert_eq!(refusal(&bytes), "EL-WEIGHTS-011");
}

#[test]
fn names_that_are_too_long_empty_or_hold_control_characters_are_refused() {
    let long = "n".repeat(257);
    assert_eq!(
        refusal(&file_with(
            &format!("{{{}}}", entry(&long, "U8", "[1]", "[0,1]")),
            &[0]
        )),
        "EL-WEIGHTS-012"
    );
    let long_key = file_with(&format!(r#"{{"__metadata__":{{"{long}":"v"}}}}"#), &[]);
    assert_eq!(refusal(&long_key), "EL-WEIGHTS-012");
    assert_eq!(
        refusal(&file_with(
            &format!("{{{}}}", entry("", "U8", "[1]", "[0,1]")),
            &[0]
        )),
        "EL-WEIGHTS-013"
    );
    assert_eq!(
        refusal(&file_with(
            &format!("{{{}}}", entry("a\\nb", "U8", "[1]", "[0,1]")),
            &[0]
        )),
        "EL-WEIGHTS-013"
    );
}

#[test]
fn a_rank_over_the_limit_is_refused() {
    assert_eq!(
        refusal(&one("U8", "[1,1,1,1,1,1,1,1,1]", "[0,1]", 1)),
        "EL-WEIGHTS-014"
    );
}

#[test]
fn negative_fractional_and_huge_numbers_are_refused() {
    for (shape, offsets) in [
        ("[-1]", "[0,4]"),
        ("[1]", "[-4,0]"),
        ("[1.0]", "[0,4]"),
        ("[1]", "[0,4.0]"),
        ("[1e3]", "[0,4]"),
        ("[18446744073709551616]", "[0,4]"),
        ("[1]", "[0,1e30]"),
        ("[1]", "[0]"),
        ("[1]", "[0,4,8]"),
    ] {
        assert_eq!(
            refusal(&one("F32", shape, offsets, 4)),
            "EL-WEIGHTS-015",
            "{shape} {offsets}"
        );
    }
    let missing = file_with(r#"{"a":{"dtype":"F32","shape":[1]}}"#, &[0; 4]);
    assert_eq!(refusal(&missing), "EL-WEIGHTS-015");
    let unknown = file_with(
        r#"{"a":{"dtype":"F32","shape":[1],"data_offsets":[0,4],"stride":[1]}}"#,
        &[0; 4],
    );
    assert_eq!(refusal(&unknown), "EL-WEIGHTS-015");
}

#[test]
fn an_unknown_dtype_is_refused() {
    assert_eq!(refusal(&one("F128", "[1]", "[0,16]", 16)), "EL-WEIGHTS-016");
    assert_eq!(refusal(&one("f32", "[1]", "[0,4]", 4)), "EL-WEIGHTS-016");
}

#[test]
fn a_shape_whose_size_overflows_is_refused() {
    // 2^32 * 2^32 elements: the product overflows 64 bits.
    assert_eq!(
        refusal(&one("U8", "[4294967296,4294967296]", "[0,0]", 0)),
        "EL-WEIGHTS-017"
    );
    // 2^62 elements fit, their 2^67 bits do not.
    assert_eq!(
        refusal(&one("F32", "[4611686018427387904]", "[0,0]", 0)),
        "EL-WEIGHTS-017"
    );
    // A zero axis makes the tensor empty; the other axes still have to fit together.
    assert_eq!(
        refusal(&one("U8", "[0,4294967296,4294967296]", "[0,0]", 0)),
        "EL-WEIGHTS-017"
    );
}

#[test]
fn a_sub_byte_tensor_that_ends_inside_a_byte_is_refused() {
    assert_eq!(refusal(&one("F4", "[3]", "[0,2]", 2)), "EL-WEIGHTS-018");
}

#[test]
fn ranges_that_are_reversed_or_do_not_match_the_shape_are_refused() {
    assert_eq!(refusal(&one("U8", "[1]", "[8,4]", 8)), "EL-WEIGHTS-019");
    assert_eq!(refusal(&one("F32", "[3]", "[0,8]", 8)), "EL-WEIGHTS-020");
}

#[test]
fn claims_of_huge_tensors_end_at_the_end_of_the_file() {
    // 100 million f32 values claimed, 400 MB, in a file of a few bytes.
    assert_eq!(
        refusal(&one("F32", "[100000000]", "[0,400000000]", 16)),
        "EL-WEIGHTS-021"
    );
    // 10^10 f32 values claimed, 40 GB, with no bound from the caller.
    let bytes = one("F32", "[100000,100000]", "[0,40000000000]", 16);
    let error = header_of(&bytes, &WeightLimits::unbounded()).unwrap_err();
    assert_eq!(error.code(), "EL-WEIGHTS-021");
}

#[test]
fn overlapping_ranges_are_refused() {
    let header = format!(
        "{{{},{}}}",
        entry("a", "F32", "[2]", "[0,8]"),
        entry("b", "F32", "[2]", "[4,12]")
    );
    assert_eq!(refusal(&file_with(&header, &[0; 12])), "EL-WEIGHTS-022");
    // The same range twice.
    let header = format!(
        "{{{},{}}}",
        entry("a", "F32", "[2]", "[0,8]"),
        entry("b", "F32", "[2]", "[0,8]")
    );
    assert_eq!(refusal(&file_with(&header, &[0; 8])), "EL-WEIGHTS-022");
}

#[test]
fn holes_and_unindexed_bytes_are_refused() {
    let gap = format!(
        "{{{},{}}}",
        entry("a", "F32", "[1]", "[0,4]"),
        entry("b", "F32", "[1]", "[8,12]")
    );
    assert_eq!(refusal(&file_with(&gap, &[0; 12])), "EL-WEIGHTS-023");
    assert_eq!(refusal(&one("F32", "[1]", "[4,8]", 8)), "EL-WEIGHTS-023");
    assert_eq!(refusal(&one("F32", "[1]", "[0,4]", 12)), "EL-WEIGHTS-024");
    assert_eq!(refusal(&file_with("{}", &[1, 2, 3])), "EL-WEIGHTS-024");
}

#[test]
fn a_truncated_file_is_refused() {
    let whole = file_with(ONE_F32, &f32_bytes(&[1.0]));
    assert!(header_of(&whole, &roomy_limits()).is_ok());
    for cut in [1, 3, 4] {
        let bytes = &whole[..whole.len() - cut];
        assert_eq!(refusal(bytes), "EL-WEIGHTS-021", "cut {cut}");
    }
    let in_header = &whole[..20];
    assert_eq!(refusal(in_header), "EL-WEIGHTS-004");
    let in_prefix = &whole[..5];
    assert_eq!(refusal(in_prefix), "EL-WEIGHTS-002");
}

#[test]
fn messages_stay_short_whatever_the_file_holds() {
    let huge = "x".repeat(200_000);
    let limits = WeightLimits {
        max_name_bytes: usize::MAX,
        ..roomy_limits()
    };
    let cases = [
        file_with(&format!("{{{}}}", entry("a", &huge, "[1]", "[0,1]")), &[0]),
        file_with(&format!(r#"{{"a":"{huge}"}}"#), &[]),
        file_with(
            &format!(r#"{{"{huge}":{{"dtype":"U8","shape":[1],"data_offsets":[0,2]}}}}"#),
            &[0, 0],
        ),
    ];
    for bytes in cases {
        let error = header_of(&bytes, &limits).unwrap_err();
        let message = error.to_string();
        assert!(
            message.len() < 1_000,
            "{} bytes: {}",
            message.len(),
            error.code()
        );
    }
}

#[test]
fn every_refusal_has_its_own_stable_code() {
    let samples: Vec<WeightsError> = [
        vec![1, 0, 0],
        with_prefix(0, b""),
        file_with("{", &[]),
        one("F128", "[1]", "[0,16]", 16),
        one("U8", "[1]", "[8,4]", 8),
        one("F32", "[3]", "[0,8]", 8),
    ]
    .iter()
    .map(|bytes| header_of(bytes, &roomy_limits()).unwrap_err())
    .collect();
    let codes: BTreeSet<&str> = samples.iter().map(WeightsError::code).collect();
    assert_eq!(codes.len(), samples.len());
    for code in codes {
        assert!(
            code.starts_with("EL-WEIGHTS-") && code.len() == 14,
            "{code}"
        );
    }
}
