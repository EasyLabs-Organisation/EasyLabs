//! The migration chain between schema versions.

use easylabs_ir::{MigrateError, SCHEMA_VERSION, migrate, stated_version};
use serde_json::json;

#[test]
fn a_file_of_the_current_version_is_returned_unchanged() {
    let file = json!({"schema_version": SCHEMA_VERSION, "name": "demo"});
    assert_eq!(migrate(file.clone(), SCHEMA_VERSION).unwrap(), file);
}

#[test]
fn a_file_newer_than_this_program_is_refused_with_both_versions() {
    let newer = SCHEMA_VERSION + 1;
    let error = migrate(json!({"schema_version": newer}), newer).unwrap_err();
    assert_eq!(
        error,
        MigrateError::NewerThanProgram {
            found: u64::from(newer),
            supported: SCHEMA_VERSION
        }
    );
    assert_eq!(error.code(), "EL-IR-211");
    let message = error.to_string();
    assert!(message.contains(&newer.to_string()), "{message}");
    assert!(message.contains("newer EasyLabs"), "{message}");
}

#[test]
fn a_version_that_never_existed_has_no_upgrade_path() {
    let error = migrate(json!({"schema_version": 0}), 0).unwrap_err();
    assert_eq!(error, MigrateError::NoPath { from: 0 });
    assert_eq!(error.code(), "EL-IR-212");
}

#[test]
fn the_stated_version_is_read_from_the_file() {
    assert_eq!(stated_version(&json!({"schema_version": 1})).unwrap(), 1);
}

#[test]
fn a_missing_or_malformed_version_is_refused() {
    for file in [
        json!({"name": "demo"}),
        json!({"schema_version": "1"}),
        json!({"schema_version": -1}),
        json!({"schema_version": 1.5}),
        json!([1]),
    ] {
        let error = stated_version(&file).unwrap_err();
        assert_eq!(error, MigrateError::VersionNotStated, "{file}");
        assert_eq!(error.code(), "EL-IR-213");
    }
}

#[test]
fn a_version_too_large_for_the_field_counts_as_newer() {
    let error = stated_version(&json!({"schema_version": 4_294_967_296_u64})).unwrap_err();
    assert_eq!(
        error,
        MigrateError::NewerThanProgram {
            found: 4_294_967_296,
            supported: SCHEMA_VERSION
        }
    );
}
