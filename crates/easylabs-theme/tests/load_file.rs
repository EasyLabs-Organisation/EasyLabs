//! Reading token files from disk, and the stable error codes.

use easylabs_theme::{DesignTokens, MAX_TOKEN_BYTES, ThemeError};
use std::fs;

mod common;
use common::{BUILTIN_TEXT, set};

#[test]
fn a_file_is_read_from_disk() {
    let file = common::scratch_file("read", BUILTIN_TEXT.as_bytes());
    let loaded = DesignTokens::load(&file).unwrap();
    assert_eq!(loaded, DesignTokens::builtin().unwrap());
    fs::remove_dir_all(file.parent().unwrap()).unwrap();
}

#[test]
fn a_file_that_is_refused_says_so_through_load_as_well() {
    let text = set(BUILTIN_TEXT, "palettes.light", "text", "\"#FFFFFF\"");
    let file = common::scratch_file("refused", text.as_bytes());
    assert_eq!(
        DesignTokens::load(&file).unwrap_err().code(),
        "EL-THEME-004"
    );
    fs::remove_dir_all(file.parent().unwrap()).unwrap();
}

#[test]
fn a_missing_file_is_a_file_error() {
    let file = common::scratch_file("missing", b"");
    fs::remove_file(&file).unwrap();
    let error = DesignTokens::load(&file).unwrap_err();
    assert!(matches!(error, ThemeError::File { .. }), "{error:?}");
    assert_eq!(error.code(), "EL-THEME-006");
    fs::remove_dir_all(file.parent().unwrap()).unwrap();
}

#[test]
fn a_file_over_the_limit_is_refused_without_being_read_whole() {
    let file = common::scratch_file("huge", &vec![b'#'; MAX_TOKEN_BYTES + 1]);
    let error = DesignTokens::load(&file).unwrap_err();
    assert_eq!(error.code(), "EL-THEME-006");
    assert!(error.to_string().contains(&MAX_TOKEN_BYTES.to_string()));
    fs::remove_dir_all(file.parent().unwrap()).unwrap();
}

#[test]
fn a_file_that_is_not_utf8_is_refused() {
    let file = common::scratch_file("binary", &[0xff, 0xfe, 0x00]);
    assert_eq!(
        DesignTokens::load(&file).unwrap_err().code(),
        "EL-THEME-001"
    );
    fs::remove_dir_all(file.parent().unwrap()).unwrap();
}

#[test]
fn a_folder_is_not_a_token_file() {
    let file = common::scratch_file("folder", b"");
    let error = DesignTokens::load(file.parent().unwrap()).unwrap_err();
    assert_eq!(error.code(), "EL-THEME-006");
    fs::remove_dir_all(file.parent().unwrap()).unwrap();
}

#[test]
fn error_codes_are_stable() {
    let codes = [
        ThemeError::Format {
            detail: String::new(),
        }
        .code(),
        easylabs_theme::Rgba8::parse("x").unwrap_err().code(),
        easylabs_theme::Scale::new(0).unwrap_err().code(),
        ThemeError::Invalid { faults: Vec::new() }.code(),
        ThemeError::UnsupportedSchemaVersion {
            found: 2,
            supported: 1,
        }
        .code(),
        ThemeError::File {
            detail: String::new(),
        }
        .code(),
    ];
    assert_eq!(
        codes,
        [
            "EL-THEME-001",
            "EL-THEME-002",
            "EL-THEME-003",
            "EL-THEME-004",
            "EL-THEME-005",
            "EL-THEME-006"
        ]
    );
}
