//! The strict reader refuses what a careless reader would silently accept.

use easylabs_ir::{
    MAX_JSON_BYTES, ReadError, canonical_bytes, fingerprint, fingerprint_json, load, parse,
};
mod common;

use common::Scratch;
use std::{fs, path::PathBuf};

/// Writes `content` to `name` in the folder `scratch`, which the test removes.
fn scratch_file(scratch: &Scratch, name: &str, content: &[u8]) -> PathBuf {
    let path = scratch.join(name);
    fs::write(&path, content).unwrap();
    path
}

#[test]
fn a_key_that_appears_twice_is_refused_and_named() {
    let error = parse(br#"{"outer":{"a":1,"a":2}}"#).unwrap_err();
    assert_eq!(error, ReadError::DuplicateKey { key: "a".into() });
}

#[test]
fn a_second_document_after_the_first_is_refused() {
    assert!(matches!(
        parse(br#"{"x":1} {}"#),
        Err(ReadError::Syntax { .. })
    ));
}

#[test]
fn a_number_that_is_not_finite_is_refused() {
    assert!(matches!(
        parse(br#"{"x":NaN}"#),
        Err(ReadError::Syntax { .. })
    ));
    assert!(matches!(
        parse(br#"{"x":1e999}"#),
        Err(ReadError::Syntax { .. })
    ));
}

#[test]
fn ordinary_values_come_through_unchanged() {
    let value = parse(br#"{"x":[null,true,"text",-1,0.25]}"#).unwrap();
    assert_eq!(value["x"][0], serde_json::Value::Null);
    assert_eq!(value["x"][1], true);
    assert_eq!(value["x"][2], "text");
    assert_eq!(value["x"][3], -1);
    assert_eq!(value["x"][4], 0.25);
}

#[test]
fn input_over_the_limit_is_refused_before_it_is_read() {
    let error = parse(&vec![b' '; MAX_JSON_BYTES + 1]).unwrap_err();
    assert_eq!(
        error,
        ReadError::TooLarge {
            limit: MAX_JSON_BYTES
        }
    );
}

#[test]
fn input_exactly_at_the_limit_is_read() {
    let mut bytes = vec![b' '; MAX_JSON_BYTES - 2];
    bytes.extend_from_slice(b"{}");
    assert!(parse(&bytes).is_ok());
}

#[test]
fn an_empty_input_is_a_syntax_error_not_a_panic() {
    assert!(matches!(parse(b""), Err(ReadError::Syntax { .. })));
}

#[test]
fn text_that_is_not_utf8_is_a_syntax_error() {
    assert!(matches!(
        parse(&[b'"', 0xff, b'"']),
        Err(ReadError::Syntax { .. })
    ));
}

#[test]
fn a_missing_file_reports_the_file_system_error() {
    let missing = std::env::temp_dir()
        .join("easylabs-ir-test-missing")
        .join("nothing.json");
    assert!(matches!(load(&missing), Err(ReadError::File { .. })));
}

#[test]
fn a_file_over_the_limit_is_refused() {
    let scratch = Scratch::new("strict-large");
    let path = scratch_file(&scratch, "large.json", &vec![b' '; MAX_JSON_BYTES + 1]);
    assert_eq!(
        load(&path).unwrap_err(),
        ReadError::TooLarge {
            limit: MAX_JSON_BYTES
        }
    );
}

#[test]
fn a_file_is_read_like_its_bytes() {
    let scratch = Scratch::new("strict-small");
    let path = scratch_file(&scratch, "small.json", br#"{"name":"demo"}"#);
    assert_eq!(load(&path).unwrap()["name"], "demo");
}

#[test]
fn every_error_has_its_own_stable_code() {
    let codes = [
        ReadError::TooLarge { limit: 1 }.code(),
        ReadError::DuplicateKey { key: String::new() }.code(),
        ReadError::Syntax {
            detail: String::new(),
        }
        .code(),
        ReadError::File {
            detail: String::new(),
        }
        .code(),
    ];
    assert_eq!(codes, ["EL-IR-001", "EL-IR-002", "EL-IR-003", "EL-IR-004"]);
}

#[test]
fn the_fingerprint_is_sha256_in_lower_case_hex() {
    assert_eq!(
        fingerprint(b"abc"),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
}

#[test]
fn the_order_of_keys_and_the_spacing_do_not_change_the_fingerprint() {
    let first = parse(br#"{"b":[1,{"y":2,"x":1}],"a":"text"}"#).unwrap();
    let second = parse(b"{ \"a\" : \"text\",\n \"b\" : [ 1, { \"x\" : 1, \"y\" : 2 } ] }").unwrap();
    assert_eq!(fingerprint_json(&first), fingerprint_json(&second));
    assert_eq!(
        canonical_bytes(&first),
        br#"{"a":"text","b":[1,{"x":1,"y":2}]}"#.to_vec()
    );
}

#[test]
fn a_changed_value_changes_the_fingerprint() {
    let first = parse(br#"{"steps":96}"#).unwrap();
    let second = parse(br#"{"steps":97}"#).unwrap();
    assert_ne!(fingerprint_json(&first), fingerprint_json(&second));
}

#[test]
fn the_order_of_list_items_does_change_the_fingerprint() {
    let first = parse(br#"[1,2]"#).unwrap();
    let second = parse(br#"[2,1]"#).unwrap();
    assert_ne!(fingerprint_json(&first), fingerprint_json(&second));
}

#[test]
fn a_repeated_key_with_hidden_characters_is_named_visibly_and_shortened() {
    let key = format!("\u{1b}]0;title\u{7}{}", "k".repeat(200));
    let input = format!(
        r#"{{"{0}": 1, "{0}": 2}}"#,
        key.replace('\u{1b}', "\\u001b").replace('\u{7}', "\\u0007")
    );
    let error = parse(input.as_bytes()).unwrap_err();
    let ReadError::DuplicateKey { key: shown } = &error else {
        panic!("{error:?}");
    };
    assert!(!shown.chars().any(char::is_control), "{shown:?}");
    assert!(shown.starts_with("\\u{1b}]0;title\\u{7}"), "{shown:?}");
    assert!(shown.ends_with("..."), "{shown:?}");
    assert!(!error.to_string().chars().any(char::is_control), "{error}");
}
