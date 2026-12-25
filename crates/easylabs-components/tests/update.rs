//! "Check for updates" takes a newer valid catalog and nothing else.

mod common;

use common::{Published, bytes_of, catalog, entry, limits, open, scratch_folder};
use easylabs_components::{Catalog, CatalogOrigin, CatalogUpdate, Components, UpdateError};
use serde_json::json;
use std::fs;

fn document(revision: u64, version: &str) -> serde_json::Value {
    catalog(
        revision,
        vec![entry("models.tiny", version, &[("m.bin", b"m")], &[])],
    )
}

#[test]
fn a_newer_catalog_replaces_the_current_one_and_is_kept() {
    let folder = scratch_folder("update-newer");
    let published = Published::new(folder.join("source"));
    let root = folder.join("components");
    let components = open(&root, &document(1, "1"));
    assert_eq!(components.catalog_origin(), CatalogOrigin::BuiltIn);

    published.set_catalog(&document(2, "2"));
    assert_eq!(
        components.check_for_updates(&published.source()).unwrap(),
        CatalogUpdate::Updated { from: 1, to: 2 }
    );
    assert_eq!(
        components.check_for_updates(&published.source()).unwrap(),
        CatalogUpdate::UpToDate { revision: 2 }
    );

    // The next start uses the stored catalog, because it is newer than the shipped one.
    drop(components);
    let reopened = open(&root, &document(1, "1"));
    assert_eq!(reopened.catalog().revision(), 2);
    assert_eq!(reopened.catalog_origin(), CatalogOrigin::Stored);

    // A program update that ships a newer catalog wins over the stored one.
    let newer_program = open(&root, &document(5, "5"));
    assert_eq!(newer_program.catalog().revision(), 5);
    assert_eq!(
        newer_program.catalog_origin(),
        CatalogOrigin::BuiltInNewerThanStored { stored: 2 }
    );
    fs::remove_dir_all(folder).unwrap();
}

#[test]
fn an_older_catalog_is_refused() {
    let folder = scratch_folder("update-older");
    let published = Published::new(folder.join("source"));
    let components = open(&folder.join("components"), &document(4, "4"));
    published.set_catalog(&document(3, "3"));
    let error = components
        .check_for_updates(&published.source())
        .unwrap_err();
    assert_eq!(error.code(), "EL-COMP-201");
    assert_eq!(
        error,
        UpdateError::Older {
            current: 4,
            offered: 3
        }
    );
    assert_eq!(components.catalog().revision(), 4);
    assert!(!components.layout().catalog_file().exists());
    fs::remove_dir_all(folder).unwrap();
}

#[test]
fn the_same_revision_with_other_content_is_refused() {
    let folder = scratch_folder("update-conflict");
    let published = Published::new(folder.join("source"));
    let components = open(&folder.join("components"), &document(4, "4"));
    published.set_catalog(&document(4, "4b"));
    let error = components
        .check_for_updates(&published.source())
        .unwrap_err();
    assert_eq!(error.code(), "EL-COMP-202");
    assert_eq!(
        components.catalog().entry("models.tiny").unwrap().version,
        "4"
    );
    fs::remove_dir_all(folder).unwrap();
}

#[test]
fn an_invalid_catalog_is_refused_and_the_current_one_stays() {
    let folder = scratch_folder("update-invalid");
    let published = Published::new(folder.join("source"));
    let components = open(&folder.join("components"), &document(1, "1"));

    let mut unknown_field = document(2, "2");
    unknown_field["entries"][0]["run_on_install"] = json!("format c:");
    published.set_catalog(&unknown_field);
    let error = components
        .check_for_updates(&published.source())
        .unwrap_err();
    assert_eq!(error.code(), "EL-COMP-004");
    assert!(matches!(error, UpdateError::Catalog(_)));

    let mut escaping = document(2, "2");
    escaping["entries"][0]["files"][0]["path"] = json!("../../evil.dll");
    published.set_catalog(&escaping);
    assert_eq!(
        components
            .check_for_updates(&published.source())
            .unwrap_err()
            .code(),
        "EL-COMP-006"
    );

    let huge = vec![b' '; usize::try_from(limits().max_catalog_bytes).unwrap() + 1];
    fs::write(published.source().catalog_path(), huge).unwrap();
    assert_eq!(
        components
            .check_for_updates(&published.source())
            .unwrap_err()
            .code(),
        "EL-COMP-001"
    );

    fs::remove_file(published.source().catalog_path()).unwrap();
    assert_eq!(
        components
            .check_for_updates(&published.source())
            .unwrap_err()
            .code(),
        "EL-COMP-101"
    );
    assert_eq!(components.catalog().revision(), 1);
    assert!(!components.layout().catalog_file().exists());
    fs::remove_dir_all(folder).unwrap();
}

#[test]
fn a_damaged_stored_catalog_falls_back_to_the_shipped_one() {
    let folder = scratch_folder("update-damaged-store");
    let root = folder.join("components");
    let components = open(&root, &document(1, "1"));
    let stored = components.layout().catalog_file();
    drop(components);
    fs::write(&stored, b"{\"schema_version\": 1, \"revis").unwrap();
    let catalog = Catalog::from_json(&bytes_of(&document(1, "1")), &limits()).unwrap();
    let reopened = Components::open(&root, catalog, limits()).unwrap();
    assert_eq!(reopened.catalog().revision(), 1);
    match reopened.catalog_origin() {
        CatalogOrigin::BuiltInBecauseStoredInvalid { error } => {
            assert_eq!(error.code(), "EL-COMP-002");
        }
        other => panic!("unexpected origin {other:?}"),
    }
    fs::remove_dir_all(folder).unwrap();
}
