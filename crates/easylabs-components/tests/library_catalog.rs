//! The library catalog: what it accepts, what it refuses, and the catalog that ships.

mod library_support;

use easylabs_components::{
    CancelSignal, CatalogError, Claimed, Hold, Library, LibraryCatalog, LibraryError, LibraryKind,
    LibraryLimits, LibraryState, Note, Obligation,
    library::{LIBRARY_TEXTS, library_text_keys},
};
use library_support::{
    NoNetwork, bytes_of, catalog, catalog_limits, entry, scratch_folder, shipped_limits,
};
use serde_json::{Value, json};
use std::{collections::BTreeSet, fs, path::Path};

fn refused(value: &Value) -> CatalogError {
    LibraryCatalog::from_json(&bytes_of(value), &catalog_limits()).unwrap_err()
}

fn with(change: impl FnOnce(&mut Value)) -> Value {
    let mut value = catalog(1, vec![entry("data.a", &[("a.txt", b"abc")])]);
    change(&mut value["entries"][0]);
    value
}

#[test]
fn a_valid_catalog_is_read_with_every_field() {
    let value = catalog(
        3,
        vec![
            entry("data.a", &[("a.txt", b"abc")]),
            entry("data.b", &[("dir/b.jsonl", b"{}"), ("c.txt", b"c")]),
        ],
    );
    let read = LibraryCatalog::from_json(&bytes_of(&value), &catalog_limits()).unwrap();
    assert_eq!(read.revision(), 3);
    let b = read.entry("data.b").unwrap();
    assert_eq!(b.kind, LibraryKind::Dataset);
    assert_eq!(b.publisher, "Example Lab");
    assert_eq!(b.known_total_bytes(), Some(3));
    assert_eq!(b.license.obligations, [Obligation::Attribution]);
    assert!(b.is_released());
    assert_eq!(
        b.source.file_address("dir/b.jsonl").unwrap(),
        "https://huggingface.co/datasets/example/data/resolve/0123456789abcdef0123456789abcdef01234567/dir/b.jsonl"
    );
    assert_eq!(
        b.source.page(),
        "https://huggingface.co/datasets/example/data/tree/0123456789abcdef0123456789abcdef01234567"
    );
}

#[test]
fn unverified_values_are_read_and_hold_the_entry_back() {
    let value = with(|entry| {
        entry["source"]["revision"] = json!("unverified");
        entry["files"][0]["sha256"] = json!("unverified");
        entry["files"][0]["bytes"] = json!("unverified");
        entry["total_bytes"] = json!("unverified");
        entry["notes"] = json!(["requires_consent", "learning_only"]);
    });
    let read = LibraryCatalog::from_json(&bytes_of(&value), &catalog_limits()).unwrap();
    let entry = read.entry("data.a").unwrap();
    assert_eq!(entry.source.revision, Claimed::Unverified);
    assert_eq!(entry.source.file_address("a.txt"), None);
    assert_eq!(
        entry.holds(),
        [
            Hold::RevisionUnverified,
            Hold::SizeUnverified {
                path: "a.txt".to_owned()
            },
            Hold::ChecksumUnverified {
                path: "a.txt".to_owned()
            },
            Hold::ConsentAtPublisher,
        ]
    );
    assert!(!entry.is_released());
    assert!(Note::RequiresConsent.blocks_loading());
    assert!(!Note::LearningOnly.blocks_loading());
}

#[test]
fn an_entry_that_needs_an_account_is_shown_and_never_loaded() {
    let root = scratch_folder("account");
    let value = with(|entry| entry["notes"] = json!(["requires_account"]));
    let library = Library::open(
        &*root,
        library_support::read_catalog(&value),
        library_support::library_limits(),
    )
    .unwrap();
    assert_eq!(
        library.row("data.a").unwrap().state,
        LibraryState::NotReleased {
            holds: vec![Hold::AccountAtPublisher]
        }
    );
    let error = library.offer("data.a").unwrap_err();
    assert_eq!(error.code(), "EL-COMP-702");
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn malicious_file_names_are_refused() {
    for path in [
        "../escape.txt",
        "a/../../escape.txt",
        "/etc/passwd",
        "C:/Windows/system.ini",
        "c:escape.txt",
        "\\\\server\\share\\x",
        "a\\b.txt",
        "CON",
        "nul.txt",
        "a/./b.txt",
        "a//b.txt",
        "trailing.",
        "trailing ",
        "file.txt:stream",
        "",
        "dir/",
        "with space.txt",
        "ümlaut.txt",
        "a\u{0}b",
    ] {
        let value = with(|entry| entry["files"][0]["path"] = json!(path));
        let error = refused(&value);
        assert!(
            matches!(error, CatalogError::Path { .. }),
            "{path:?} gave {error:?}"
        );
    }
    // Two paths that are one file on a system that ignores case, or a file inside a file.
    for (first, second) in [("A.txt", "a.txt"), ("a", "a/b.txt")] {
        let value = catalog(1, vec![entry("data.a", &[(first, b"1"), (second, b"2")])]);
        assert!(matches!(
            refused(&value),
            CatalogError::DuplicatePath { .. }
        ));
    }
}

#[test]
fn malicious_ids_repositories_and_hosts_are_refused() {
    for id in ["../x", "Data.A", "con", "a..b", "", "a/b"] {
        let value = with(|entry| entry["id"] = json!(id));
        assert!(
            matches!(refused(&value), CatalogError::Name { .. }),
            "{id:?}"
        );
    }
    for repository in [
        "only-one-part",
        "a/b/c",
        "../b",
        "a/..",
        "a/.hidden",
        "a/b c",
        "a/b?x=1",
        "a/b#x",
        "a/%2e%2e",
    ] {
        let value = with(|entry| entry["source"]["repository"] = json!(repository));
        let error = refused(&value);
        assert!(
            matches!(error, CatalogError::Invalid { ref field, .. } if field.ends_with("repository")),
            "{repository:?} gave {error:?}"
        );
    }
    for hosts in [
        json!([]),
        json!(["evil.example"]),
        json!(["huggingface.co", "*"]),
        json!(["huggingface.co", "*.co"]),
        json!(["huggingface.co", "user@host.example"]),
        json!(["huggingface.co", "host.example:8443"]),
        json!(["huggingface.co", "127.0.0.1"]),
        json!(["huggingface.co", "huggingface.co"]),
        json!(["huggingface.co", "Host.Example"]),
    ] {
        let value = with(|entry| entry["source"]["allowed_hosts"] = hosts.clone());
        let error = refused(&value);
        assert!(
            matches!(error, CatalogError::Invalid { ref field, .. } if field.contains("allowed_hosts")),
            "{hosts} gave {error:?}"
        );
    }
    for url in [
        "http://www.apache.org/licenses/LICENSE-2.0",
        "ftp://example.org/license",
        "https://user:secret@example.org/license",
        "license.txt",
    ] {
        let value = with(|entry| entry["license"]["url"] = json!(url));
        assert!(
            matches!(refused(&value), CatalogError::Invalid { .. }),
            "{url}"
        );
    }
}

#[test]
fn a_damaged_catalog_is_refused() {
    let good = bytes_of(&catalog(1, vec![entry("data.a", &[("a.txt", b"abc")])]));
    // Cut off.
    let error = LibraryCatalog::from_json(&good[..good.len() / 2], &catalog_limits()).unwrap_err();
    assert!(matches!(error, CatalogError::Syntax { .. }));
    // Not JSON at all.
    assert!(matches!(
        LibraryCatalog::from_json(b"\xff\xfe garbage", &catalog_limits()).unwrap_err(),
        CatalogError::Syntax { .. }
    ));
    // Too large for the limit.
    let mut small = catalog_limits();
    small.max_catalog_bytes = 10;
    assert!(matches!(
        LibraryCatalog::from_json(&good, &small).unwrap_err(),
        CatalogError::TooLarge { limit: 10 }
    ));
    // Another schema version.
    let mut value = catalog(1, vec![]);
    value["schema_version"] = json!(2);
    assert!(matches!(
        refused(&value),
        CatalogError::UnsupportedSchemaVersion { found: 2, .. }
    ));
    // Unknown field, missing field, wrong kind, a field written twice.
    assert!(matches!(
        refused(&with(|entry| entry["mirror"] = json!("https://x.example/"))),
        CatalogError::Format { .. }
    ));
    assert!(matches!(
        refused(&with(|entry| {
            entry.as_object_mut().unwrap().remove("license");
        })),
        CatalogError::Format { .. }
    ));
    assert!(matches!(
        refused(&with(|entry| entry["kind"] = json!("weights"))),
        CatalogError::Format { .. }
    ));
    assert!(matches!(
        refused(&with(|entry| entry["files"][0]["bytes"] = json!("three"))),
        CatalogError::Format { .. }
    ));
    let text = String::from_utf8(good.clone()).unwrap();
    let twice = text.replacen(
        "\"kind\": \"dataset\"",
        "\"kind\": \"dataset\", \"kind\": \"model\"",
        1,
    );
    assert!(matches!(
        LibraryCatalog::from_json(twice.as_bytes(), &catalog_limits()).unwrap_err(),
        CatalogError::Format { .. }
    ));
    // A list where named fields belong.
    assert!(matches!(
        refused(&with(
            |entry| entry["files"][0] = json!(["a.txt", 3, "unverified"])
        )),
        CatalogError::Format { .. }
    ));
}

#[test]
fn wrong_values_are_refused() {
    let cases: Vec<(&str, Value)> = vec![
        (
            "sha256",
            with(|entry| entry["files"][0]["sha256"] = json!("ABC")),
        ),
        (
            "sha256",
            with(|entry| entry["files"][0]["sha256"] = json!("0".repeat(63))),
        ),
        (
            "revision",
            with(|entry| entry["source"]["revision"] = json!("main")),
        ),
        (
            "revision",
            with(|entry| entry["source"]["revision"] = json!("0".repeat(39))),
        ),
        ("total_bytes", with(|entry| entry["total_bytes"] = json!(4))),
        (
            "total_bytes",
            with(|entry| entry["total_bytes"] = json!("unverified")),
        ),
        (
            "total_bytes",
            with(|entry| entry["files"][0]["bytes"] = json!("unverified")),
        ),
        (
            "bytes",
            with(|entry| {
                entry["files"][0]["bytes"] = json!(5 * 1024 * 1024);
                entry["total_bytes"] = json!(5 * 1024 * 1024);
            }),
        ),
        ("files", with(|entry| entry["files"] = json!([]))),
        (
            "notes",
            with(|entry| entry["notes"] = json!(["learning_only", "learning_only"])),
        ),
        (
            "spdx",
            with(|entry| entry["license"]["spdx"] = json!("Apache-2.0; rm")),
        ),
        ("name", with(|entry| entry["name"] = json!("a\nb"))),
        (
            "summary.de",
            with(|entry| entry["summary"]["de"] = json!("")),
        ),
    ];
    for (field, value) in cases {
        let error = refused(&value);
        assert!(
            matches!(&error, CatalogError::Invalid { field: found, .. } if found.contains(field)),
            "{field}: {error:?}"
        );
    }
    let twice = catalog(
        1,
        vec![
            entry("data.a", &[("a.txt", b"abc")]),
            entry("data.a", &[("b.txt", b"b")]),
        ],
    );
    assert!(matches!(
        refused(&twice),
        CatalogError::DuplicateEntry { .. }
    ));
}

/// A list like the one that ships that has models as well. The checksums of their small files
/// have not been taken from the source, so none of them can be loaded.
const WITH_MODELS: &str = include_str!("data/library-with-models.json");

fn shipped() -> LibraryCatalog {
    LibraryCatalog::built_in(&shipped_limits()).expect("the shipped library catalog is valid")
}

fn with_models() -> LibraryCatalog {
    LibraryCatalog::from_json(WITH_MODELS.as_bytes(), &shipped_limits()).unwrap()
}

#[test]
fn the_shipped_catalog_is_valid_and_lists_the_first_entries() {
    let catalog = shipped();
    let ids: Vec<&str> = catalog
        .entries()
        .iter()
        .map(|entry| entry.id.as_str())
        .collect();
    assert_eq!(
        ids,
        [
            "data.tinystories-valid",
            "data.dolly-15k",
            "data.oasst1-ready",
        ]
    );
    for entry in catalog.entries() {
        assert!(entry.is_released(), "{} can be loaded", entry.id);
        // Every source is the publisher's own place.
        assert!(entry.source.page().starts_with("https://huggingface.co/"));
        assert!(!entry.summary.en.is_empty() && !entry.summary.de.is_empty());
    }
    // ShareAlike datasets say so.
    for id in ["data.tinystories-valid", "data.dolly-15k"] {
        assert!(
            catalog
                .entry(id)
                .unwrap()
                .license
                .obligations
                .contains(&Obligation::ShareAlike)
        );
    }
}

/// TinyStories comes as the small file its publisher keeps for checking models. Whoever is to
/// train with it does not wonder about that: the name calls it by its size, and a note says what
/// the file is and that a project divides it anew.
#[test]
fn a_file_for_checking_that_is_offered_for_training_says_what_it_is() {
    let catalog = shipped();
    let stories = catalog.entry("data.tinystories-valid").unwrap();
    assert_eq!(stories.name, "TinyStories (small)");
    assert!(stories.notes.contains(&Note::ValidationPart));
    assert!(!Note::ValidationPart.blocks_loading());
}

#[test]
fn no_entry_with_an_unverified_value_can_be_loaded() {
    for (name, catalog, held) in [("shipped", shipped(), 0), ("models", with_models(), 4)] {
        assert_eq!(only_released_entries_load(name, &catalog), held, "{name}");
    }
}

/// Fails if an entry of `catalog` with an unverified value can be loaded, or one without
/// cannot. Gives back how many entries are held back.
fn only_released_entries_load(name: &str, catalog: &LibraryCatalog) -> usize {
    let root = scratch_folder(name);
    let limits = LibraryLimits {
        catalog: shipped_limits(),
        max_entry_bytes: u64::MAX,
        max_redirects: 5,
        max_answer_bytes: 1 << 20,
        space_reserve_bytes: 0,
    };
    let library = Library::open(&*root, catalog.clone(), limits).unwrap();
    let mut released = Vec::new();
    for entry in catalog.entries() {
        let unverified = !entry.source.revision.is_verified()
            || !entry.total_bytes.is_verified()
            || entry
                .files
                .iter()
                .any(|file| !file.bytes.is_verified() || !file.sha256.is_verified());
        let row = library.row(&entry.id).unwrap();
        if unverified {
            assert!(
                matches!(row.state, LibraryState::NotReleased { .. }),
                "{} is unverified but shown as {:?}",
                entry.id,
                row.state
            );
            assert!(!row.can_load());
            assert!(matches!(
                library.offer(&entry.id).unwrap_err(),
                LibraryError::NotReleased { .. }
            ));
        } else {
            released.push(entry.id.clone());
            // Even a released entry sends nothing without a transport that works; here the
            // transport panics on use, and the disk has no room, so nothing is asked for.
            let agreement = library.offer(&entry.id).unwrap().agree();
            assert!(matches!(
                library
                    .load(
                        &agreement,
                        &NoNetwork,
                        &library_support::Space(0),
                        &mut |_| {},
                        &CancelSignal::new()
                    )
                    .unwrap_err(),
                LibraryError::NotEnoughSpace { .. }
            ));
        }
    }
    // The three datasets have every value verified.
    for id in [
        "data.tinystories-valid",
        "data.dolly-15k",
        "data.oasst1-ready",
    ] {
        assert!(released.iter().any(|done| done == id), "{id} is released");
    }
    // An entry that is not released is held back only by checksums nobody has taken from
    // the source yet: revision, sizes and total are checked, and no publisher wants an
    // account or consent. Filling in its checksums is all that releases it.
    let mut held = 0;
    for entry in catalog.entries() {
        if released.contains(&entry.id) {
            continue;
        }
        held += 1;
        let holds = entry.holds();
        assert!(!holds.is_empty());
        assert!(
            holds
                .iter()
                .all(|hold| matches!(hold, Hold::ChecksumUnverified { .. })),
            "{} is held back by more than checksums: {holds:?}",
            entry.id
        );
        let sum: u64 = entry
            .files
            .iter()
            .map(|file| *file.bytes.verified().unwrap())
            .sum();
        assert_eq!(Some(sum), entry.known_total_bytes(), "{}", entry.id);
    }
    fs::remove_dir_all(root).unwrap();
    held
}

/// The keys of a section of a locale file, read without a TOML reader: `[section]` lines
/// and `key = ` lines.
fn locale_keys(path: &Path) -> BTreeSet<String> {
    let text = fs::read_to_string(path).unwrap();
    let mut section = String::new();
    let mut keys = BTreeSet::new();
    for line in text.lines() {
        let line = line.trim();
        if let Some(name) = line
            .strip_prefix('[')
            .and_then(|rest| rest.strip_suffix(']'))
        {
            section = name.to_owned();
        } else if let Some((key, _)) = line.split_once(" = ")
            && !key.starts_with('#')
        {
            keys.insert(format!("{section}.{key}"));
        }
    }
    keys
}

#[test]
fn every_text_the_library_names_exists_in_both_languages() {
    let locales = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .join("easylabs-i18n")
        .join("locales");
    let keys = library_text_keys();
    assert!(keys.len() > LIBRARY_TEXTS.len());
    for language in ["en.toml", "de.toml"] {
        let known = locale_keys(&locales.join(language));
        for key in &keys {
            assert!(known.contains(*key), "{language} has no text {key}");
        }
    }
}

#[test]
fn filling_in_the_missing_checksums_is_all_that_releases_an_entry() {
    let missing = WITH_MODELS.matches("\"sha256\": \"unverified\"").count();
    assert!(missing > 0);
    // A value that stands where a checksum is missing; the real ones come from the source.
    let filled = WITH_MODELS.replace(
        "\"sha256\": \"unverified\"",
        &format!("\"sha256\": \"{}\"", "0".repeat(64)),
    );
    assert!(
        !filled.contains("unverified"),
        "only checksums are missing in the list ({missing} of them)"
    );
    let catalog = LibraryCatalog::from_json(filled.as_bytes(), &shipped_limits()).unwrap();
    let root = scratch_folder("shipped-filled");
    let limits = LibraryLimits {
        catalog: shipped_limits(),
        max_entry_bytes: u64::MAX,
        max_redirects: 5,
        max_answer_bytes: 1 << 20,
        space_reserve_bytes: 0,
    };
    let library = Library::open(&*root, catalog.clone(), limits).unwrap();
    for entry in catalog.entries() {
        assert!(entry.is_released(), "{}", entry.id);
        let offer = library.offer(&entry.id).unwrap();
        assert_eq!(offer.entry.id, entry.id);
        assert!(library.row(&entry.id).unwrap().can_load(), "{}", entry.id);
    }
    fs::remove_dir_all(root).unwrap();
}
