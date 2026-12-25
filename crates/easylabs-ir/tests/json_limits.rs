//! The size limit of the strict reader comes from the caller.

mod common;

use common::scratch_folder;
use easylabs_ir::{
    JsonLimits, MAX_JSON_BYTES, ReadError, load, load_limited, parse, parse_limited,
};
use std::fs;

/// A JSON document of exactly `size` bytes: a list of ones, padded with spaces.
fn document(size: usize) -> Vec<u8> {
    let mut bytes = b"[1".to_vec();
    while bytes.len() + 3 <= size {
        bytes.extend_from_slice(b",1");
    }
    bytes.push(b']');
    bytes.resize(size, b' ');
    bytes
}

#[test]
fn the_default_is_the_limit_of_before() {
    assert_eq!(JsonLimits::default().max_bytes, MAX_JSON_BYTES);
    let at_limit = document(MAX_JSON_BYTES);
    assert!(parse(&at_limit).is_ok());
    assert!(parse_limited(&at_limit, &JsonLimits::default()).is_ok());
    let over = document(MAX_JSON_BYTES + 1);
    assert_eq!(
        parse(&over).unwrap_err(),
        ReadError::TooLarge {
            limit: MAX_JSON_BYTES
        }
    );
}

#[test]
fn a_document_over_one_megabyte_is_read_when_the_caller_allows_it() {
    let large = document(1_200_000);
    let limits = JsonLimits {
        max_bytes: 8 * 1024 * 1024,
    };
    let value = parse_limited(&large, &limits).unwrap();
    assert!(value.as_array().is_some_and(|items| items.len() > 500_000));

    let folder = scratch_folder("json-limits");
    let file = folder.join("vocabulary.json");
    fs::write(&file, &large).unwrap();
    assert_eq!(load_limited(&file, &limits).unwrap(), value);
    assert!(matches!(
        load(&file).unwrap_err(),
        ReadError::TooLarge { .. }
    ));
    fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn a_smaller_limit_is_kept_too() {
    let limits = JsonLimits { max_bytes: 10 };
    assert!(parse_limited(&document(10), &limits).is_ok());
    assert_eq!(
        parse_limited(&document(11), &limits).unwrap_err(),
        ReadError::TooLarge { limit: 10 }
    );
    let folder = scratch_folder("json-limits-small");
    let file = folder.join("small.json");
    fs::write(&file, document(11)).unwrap();
    assert_eq!(
        load_limited(&file, &limits).unwrap_err(),
        ReadError::TooLarge { limit: 10 }
    );
    fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn the_other_rules_hold_under_any_limit() {
    let limits = JsonLimits {
        max_bytes: 8 * 1024 * 1024,
    };
    assert!(matches!(
        parse_limited(br#"{"a": 1, "a": 2}"#, &limits).unwrap_err(),
        ReadError::DuplicateKey { .. }
    ));
    assert!(matches!(
        parse_limited(b"{} {}", &limits).unwrap_err(),
        ReadError::Syntax { .. }
    ));
}
