//! What the window shows of the library: states, the space taken, deleting, and the look at
//! the source for a newer revision.

mod library_support;

use easylabs_components::{
    CancelSignal, Checked, Damage, Library, LibraryError, LibraryState, SourceCheck,
};
use library_support::{
    FakeServer, METADATA_URL, NoNetwork, REVISION, Reply, catalog, content, entry, file_url,
    library_limits, open, plenty, read_catalog, scratch_folder,
};
use serde_json::json;
use std::fs;

const ID: &str = "data.stories";

fn load_with(library: &Library, server: &FakeServer) {
    let agreement = library.offer(ID).unwrap().agree();
    library
        .load(
            &agreement,
            server,
            &plenty(),
            &mut |_| {},
            &CancelSignal::new(),
        )
        .unwrap();
}

#[test]
fn the_view_lists_every_entry_with_its_state_and_the_space_taken() {
    let root = scratch_folder("view");
    let bytes = content(40_000, 1);
    let mut held = entry("data.held", &[("held.txt", b"held")]);
    held["files"][0]["sha256"] = json!("unverified");
    let value = catalog(7, vec![entry(ID, &[("stories.txt", &bytes)]), held]);
    let library = open(&root, &value);

    let view = library.view();
    assert_eq!(view.catalog_revision, 7);
    assert_eq!(view.used_bytes, 0);
    assert_eq!(
        view.rows[0].state,
        LibraryState::NotLoaded { partial_bytes: 0 }
    );
    assert!(view.rows[0].can_load());
    assert!(!view.rows[0].can_delete());
    assert!(matches!(
        view.rows[1].state,
        LibraryState::NotReleased { .. }
    ));
    assert!(!view.rows[1].can_load());
    assert_eq!(view.rows[1].state.text_key(), "library_state.not_released");
    assert_eq!(view.rows[0].source, SourceCheck::Unchecked);

    let server = FakeServer::new();
    server.on(&file_url("stories.txt"), vec![Reply::File(bytes.clone())]);
    load_with(&library, &server);
    let view = library.view();
    assert_eq!(
        view.rows[0].state,
        LibraryState::Present {
            revision: REVISION.to_owned(),
            checked: Checked::Unchanged
        }
    );
    assert!(!view.rows[0].can_load());
    assert!(view.rows[0].can_delete());
    // The files and the receipt.
    assert!(view.used_bytes > 40_000 && view.used_bytes < 60_000);
    assert_eq!(view.used_bytes, view.rows[0].used_bytes);

    // Deleting frees the space.
    let deleted = library.delete(ID).unwrap();
    assert_eq!(deleted.removed_files, 1);
    assert!(deleted.kept.is_empty());
    let view = library.view();
    assert_eq!(view.used_bytes, 0);
    assert_eq!(
        view.rows[0].state,
        LibraryState::NotLoaded { partial_bytes: 0 }
    );
    assert!(!root.join("installed").join(ID).join("files").exists());
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn deleting_an_unfinished_load_discards_what_came() {
    let root = scratch_folder("discard");
    let bytes = content(90_000, 2);
    let library = open(
        &root,
        &catalog(1, vec![entry(ID, &[("stories.txt", &bytes)])]),
    );
    let server = FakeServer::new();
    server.on(
        &file_url("stories.txt"),
        vec![Reply::BreaksAfter(bytes.clone(), 30_000)],
    );
    let agreement = library.offer(ID).unwrap().agree();
    library
        .load(
            &agreement,
            server.as_ref(),
            &plenty(),
            &mut |_| {},
            &CancelSignal::new(),
        )
        .unwrap_err();
    let row = library.row(ID).unwrap();
    assert_eq!(row.used_bytes, 30_000);
    assert!(row.can_delete());
    assert_eq!(
        row.state.hint_key(),
        "library_state_hint.not_loaded_partial"
    );
    let deleted = library.delete(ID).unwrap();
    assert_eq!(deleted.discarded_bytes, 30_000);
    assert_eq!(deleted.removed_files, 0);
    assert_eq!(library.row(ID).unwrap().used_bytes, 0);
    assert!(!root.join("downloads").join(ID).exists());
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_changed_file_shows_the_entry_as_damaged_and_loading_again_repairs_it() {
    let root = scratch_folder("damaged");
    let bytes = content(10_000, 3);
    let library = open(
        &root,
        &catalog(1, vec![entry(ID, &[("stories.txt", &bytes)])]),
    );
    let server = FakeServer::new();
    server.on(&file_url("stories.txt"), vec![Reply::File(bytes.clone())]);
    load_with(&library, &server);
    let file = root
        .join("installed")
        .join(ID)
        .join("files")
        .join("stories.txt");
    fs::write(&file, b"short").unwrap();
    assert_eq!(
        library.row(ID).unwrap().state,
        LibraryState::Damaged {
            damage: Damage::WrongSize {
                path: "stories.txt".to_owned(),
                expected: 10_000,
                found: 5,
            }
        }
    );
    assert!(library.row(ID).unwrap().can_load());
    assert_eq!(library.files_folder(ID), None);
    // Loading again replaces only what EasyLabs wrote. The changed file is not its own any
    // more: it is moved aside inside the folder of the entry and kept, never deleted, and
    // the listed file takes its place.
    load_with(&library, &server);
    assert_eq!(fs::read(&file).unwrap(), bytes);
    let kept = root
        .join("installed")
        .join(ID)
        .join("changed-1")
        .join("stories.txt");
    assert_eq!(fs::read(&kept).unwrap(), b"short");
    assert!(matches!(
        library.row(ID).unwrap().state,
        LibraryState::Present { .. }
    ));
    // Deleting keeps it too, and loading again after that puts the entry back next to it.
    let deleted = library.delete(ID).unwrap();
    assert_eq!(deleted.kept, ["changed-1/stories.txt"]);
    load_with(&library, &server);
    assert_eq!(fs::read(&file).unwrap(), bytes);
    assert_eq!(fs::read(&kept).unwrap(), b"short");
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_newer_catalog_with_another_revision_offers_an_update() {
    let root = scratch_folder("update");
    let old = content(5_000, 4);
    let library = open(
        &root,
        &catalog(1, vec![entry(ID, &[("stories.txt", &old)])]),
    );
    let server = FakeServer::new();
    server.on(&file_url("stories.txt"), vec![Reply::File(old.clone())]);
    load_with(&library, &server);
    drop(library);

    let newer_revision = "fedcba9876543210fedcba9876543210fedcba98";
    let new = content(6_000, 5);
    let mut changed = entry(ID, &[("stories.txt", &new)]);
    changed["source"]["revision"] = json!(newer_revision);
    let library = open(&root, &catalog(2, vec![changed]));
    assert_eq!(
        library.row(ID).unwrap().state,
        LibraryState::UpdateAvailable {
            installed: REVISION.to_owned(),
            offered: newer_revision.to_owned(),
        }
    );
    let url = format!(
        "https://huggingface.co/datasets/example/data/resolve/{newer_revision}/stories.txt"
    );
    server.on(&url, vec![Reply::File(new.clone())]);
    load_with(&library, &server);
    assert_eq!(
        library.row(ID).unwrap().state,
        LibraryState::Present {
            revision: newer_revision.to_owned(),
            checked: Checked::Unchanged
        }
    );
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn an_agreement_to_an_older_offer_loads_nothing() {
    let root = scratch_folder("offer");
    let bytes = content(1_000, 6);
    let library = open(
        &root,
        &catalog(1, vec![entry(ID, &[("stories.txt", &bytes)])]),
    );
    let agreement = library.offer(ID).unwrap().agree();
    drop(library);
    let mut changed = entry(ID, &[("stories.txt", &bytes)]);
    changed["license"]["spdx"] = json!("MIT");
    let library = Library::open(
        &*root,
        read_catalog(&catalog(2, vec![changed])),
        library_limits(),
    )
    .unwrap();
    let error = library
        .load(
            &agreement,
            &NoNetwork,
            &plenty(),
            &mut |_| {},
            &CancelSignal::new(),
        )
        .unwrap_err();
    assert_eq!(error, LibraryError::OfferChanged { id: ID.to_owned() });
    assert_eq!(error.code(), "EL-COMP-703");
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn the_source_is_asked_for_its_revision_without_loading_anything() {
    let root = scratch_folder("source");
    let library = open(
        &root,
        &catalog(1, vec![entry(ID, &[("stories.txt", b"abc")])]),
    );
    let server = FakeServer::new();
    let newer = "1111111111111111111111111111111111111111";
    server.on(
        METADATA_URL,
        vec![
            Reply::Json(format!(r#"{{"id": "example/data", "sha": "{REVISION}"}}"#)),
            Reply::Json(format!(r#"{{"id": "example/data", "sha": "{newer}"}}"#)),
            Reply::Json(r#"{"sha": "main"}"#.to_owned()),
            Reply::Json("not json".to_owned()),
            Reply::Json(format!(
                r#"{{"sha": "{newer}", "pad": "{}"}}"#,
                "x".repeat(5_000)
            )),
            Reply::Redirect("https://elsewhere.example/api".to_owned()),
            Reply::Status(500),
        ],
    );
    assert_eq!(
        library.check_source(ID, server.as_ref()).unwrap(),
        SourceCheck::Current
    );
    assert_eq!(library.row(ID).unwrap().source, SourceCheck::Current);
    let moved = library.check_source(ID, server.as_ref()).unwrap();
    assert_eq!(
        moved,
        SourceCheck::Moved {
            revision: newer.to_owned()
        }
    );
    assert_eq!(moved.text_key(), "library_source.moved");
    // Loading stays at the revision of the catalog.
    assert_eq!(
        library
            .offer(ID)
            .unwrap()
            .entry
            .source
            .revision
            .verified()
            .unwrap(),
        REVISION
    );
    for code in [
        "EL-COMP-721",
        "EL-COMP-721",
        "EL-COMP-721",
        "EL-COMP-708",
        "EL-COMP-710",
    ] {
        let error = library.check_source(ID, server.as_ref()).unwrap_err();
        assert_eq!(error.code(), code, "{error:?}");
        assert_eq!(
            library.row(ID).unwrap().source,
            SourceCheck::Failed {
                code: code.to_owned()
            }
        );
    }
    // Only the address of the source was asked, never a file.
    assert!(
        server
            .requested_urls()
            .iter()
            .all(|url| url == METADATA_URL)
    );
    // An entry without a verified revision still learns what the source offers.
    let mut held = entry("data.held", &[("a.txt", b"a")]);
    held["source"]["revision"] = json!("unverified");
    let other_root = scratch_folder("source-held");
    let other = open(&other_root, &catalog(1, vec![held]));
    server.on(
        METADATA_URL,
        vec![Reply::Json(format!(r#"{{"sha": "{newer}"}}"#))],
    );
    assert_eq!(
        other.check_source("data.held", server.as_ref()).unwrap(),
        SourceCheck::Moved {
            revision: newer.to_owned()
        }
    );
    fs::remove_dir_all(root).unwrap();
    fs::remove_dir_all(other_root).unwrap();
}

#[test]
fn unknown_entries_are_reported() {
    let root = scratch_folder("unknown");
    let library = open(&root, &catalog(1, vec![]));
    assert_eq!(
        library.offer("data.none").unwrap_err(),
        LibraryError::UnknownEntry {
            id: "data.none".to_owned()
        }
    );
    assert_eq!(
        library.delete("data.none").unwrap_err().code(),
        "EL-COMP-701"
    );
    assert!(library.row("data.none").is_none());
    assert!(library.view().rows.is_empty());
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn an_entry_on_disk_whose_listing_is_no_longer_released_cannot_be_loaded_again() {
    let root = scratch_folder("withdrawn");
    let bytes = content(2_000, 7);
    let library = open(
        &root,
        &catalog(1, vec![entry(ID, &[("stories.txt", &bytes)])]),
    );
    let server = FakeServer::new();
    server.on(&file_url("stories.txt"), vec![Reply::File(bytes.clone())]);
    load_with(&library, &server);
    drop(library);
    fs::write(
        root.join("installed")
            .join(ID)
            .join("files")
            .join("stories.txt"),
        b"x",
    )
    .unwrap();
    let mut withdrawn = entry(ID, &[("stories.txt", &bytes)]);
    withdrawn["files"][0]["sha256"] = json!("unverified");
    let library = open(&root, &catalog(2, vec![withdrawn]));
    let row = library.row(ID).unwrap();
    assert!(matches!(row.state, LibraryState::Damaged { .. }));
    assert!(!row.can_load());
    assert!(row.can_delete());
    fs::remove_dir_all(root).unwrap();
}
