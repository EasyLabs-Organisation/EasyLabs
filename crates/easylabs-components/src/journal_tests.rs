//! A change stopped at every boundary between its steps, as a crash would stop it, is
//! finished by the next open: the new version is complete, the files of the person are all
//! there, nothing is left behind.

use super::STOP_AFTER;
use crate::{
    Arch, CancelSignal, Catalog, CatalogLimits, Components, Damage, EntryState, HardwareProfile,
    InstallError, InstallOptions, LocalFolderSource, Os,
};
use sha2::{Digest, Sha256};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU32, Ordering},
};

fn limits() -> CatalogLimits {
    CatalogLimits {
        max_catalog_bytes: 64 * 1024,
        max_entries: 8,
        max_files_per_entry: 8,
        max_file_bytes: 1024,
        max_dependencies: 4,
        max_name_bytes: 64,
        max_path_bytes: 200,
        max_text_bytes: 200,
    }
}

fn computer() -> HardwareProfile {
    HardwareProfile {
        os: Os::Windows,
        arch: Arch::X86_64,
        gpu_vendors: Vec::new(),
        memory_mib: 1024,
        gpu_memory_mib: None,
        free_disk_mib: None,
    }
}

fn options() -> InstallOptions {
    InstallOptions {
        profile: computer(),
        allow_unsuitable: false,
    }
}

fn scratch(test: &str) -> PathBuf {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let folder = std::env::temp_dir().join(format!(
        "easylabs-components-unit-{test}-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = fs::remove_dir_all(&folder);
    fs::create_dir_all(&folder).expect("scratch folder");
    folder
}

/// Publishes revision `revision` with `version` of the entry `model` and its `files` in
/// the source folder, and returns the catalog bytes.
fn publish(source: &Path, revision: u64, version: &str, files: &[(&str, &[u8])]) -> Vec<u8> {
    let specs: Vec<serde_json::Value> = files
        .iter()
        .map(|(path, bytes)| {
            serde_json::json!({
                "path": path, "bytes": bytes.len(),
                "sha256": format!("{:x}", Sha256::digest(bytes)),
            })
        })
        .collect();
    let catalog = serde_json::json!({"schema_version": 1, "revision": revision, "entries": [{
        "id": "model", "category": "models",
        "title": {"en": "Model", "de": "Modell"}, "purpose": {"en": "Tests.", "de": "Tests."},
        "version": version, "license": "MIT", "source": "https://placeholder.invalid/m",
        "availability": "published", "files": specs,
        "requirements": {"os": [], "arch": [], "gpu_vendor": [], "min_memory_mib": 0},
        "depends_on": []
    }]});
    let bytes = serde_json::to_vec(&catalog).expect("catalog");
    fs::create_dir_all(source).expect("source");
    fs::write(source.join("catalog.json"), &bytes).expect("catalog file");
    for (path, data) in files {
        let mut target = source.join("files").join("model").join(version);
        target.extend(path.split('/'));
        fs::create_dir_all(target.parent().expect("parent")).expect("folders");
        fs::write(target, data).expect("file");
    }
    bytes
}

const V1: [(&str, &[u8]); 3] = [("m", b"m1"), ("sub/c", b"c1"), ("old/x", b"x1")];
const V2: [(&str, &[u8]); 3] = [("m", b"m2"), ("n", b"n2"), ("old", b"o2")];

/// Version 1 installed, two files of the person in it, version 2 offered.
fn prepared(test: &str) -> (PathBuf, LocalFolderSource, Components) {
    let dir = scratch(test);
    let source_folder = dir.join("source");
    let first = publish(&source_folder, 1, "1", &V1);
    let source = LocalFolderSource::new(&source_folder);
    let catalog = Catalog::from_json(&first, &limits()).expect("catalog");
    let components = Components::open(dir.join("store"), catalog, limits()).expect("open");
    let cancel = CancelSignal::new();
    components
        .install(
            &components.offer("model").expect("offer"),
            &source,
            &options(),
            &mut |_| {},
            &cancel,
        )
        .expect("version 1");
    let files = components.files_folder("model").expect("folder");
    fs::write(files.join("notes.txt"), b"mine").expect("note");
    fs::write(files.join("sub").join("mine.txt"), b"mine too").expect("note");
    publish(&source_folder, 2, "2", &V2);
    components.check_for_updates(&source).expect("update");
    (dir, source, components)
}

fn reopen(dir: &Path) -> Components {
    let built_in = publish(&dir.join("unused"), 1, "1", &V1);
    let catalog = Catalog::from_json(&built_in, &limits()).expect("catalog");
    Components::open(dir.join("store"), catalog, limits()).expect("open again")
}

fn assert_finished(components: &Components, expected: &[&str], version: &str) {
    let files = components.files_folder("model").expect("folder");
    assert_eq!(crate::layout::list_below(&files).expect("list"), expected);
    assert_eq!(fs::read(files.join("notes.txt")).expect("note"), b"mine");
    assert_eq!(
        fs::read(files.join("sub").join("mine.txt")).expect("note"),
        b"mine too"
    );
    // A change finished by a later open was not checked as a whole when it was put into
    // place, so it may be shown as not checked since; a check settles it.
    match components
        .status("model", &computer())
        .map(|status| status.state)
    {
        Some(EntryState::Installed { version: found, .. }) => assert_eq!(found, version),
        other => panic!("not installed: {other:?}"),
    }
    components.verify("model").expect("verify");
    assert_eq!(
        components
            .status("model", &computer())
            .map(|status| status.state),
        Some(EntryState::Installed {
            version: version.to_owned(),
            checked: crate::Checked::Unchanged,
        })
    );
    assert!(components.leftovers().expect("leftovers").is_empty());
    let journals = crate::layout::names_in(&components.layout().journal()).expect("journal");
    assert!(journals.is_empty(), "{journals:?}");
}

#[test]
fn an_update_stopped_at_any_step_is_finished_by_the_next_open() {
    let mut stops = 0;
    for after in 0.. {
        let (dir, source, components) = prepared("stop-update");
        STOP_AFTER.with(|cell| cell.set(Some(after)));
        let result = components.install(
            &components.offer("model").expect("offer"),
            &source,
            &options(),
            &mut |_| {},
            &CancelSignal::new(),
        );
        STOP_AFTER.with(|cell| cell.set(None));
        if result.is_ok() {
            assert_finished(
                &components,
                &["m", "n", "notes.txt", "old", "sub/mine.txt"],
                "2",
            );
            fs::remove_dir_all(dir).expect("clean");
            break;
        }
        stops += 1;
        assert!(
            matches!(result, Err(InstallError::Unfinished { .. })),
            "{result:?}"
        );
        assert_eq!(
            components
                .status("model", &computer())
                .map(|status| status.state),
            Some(EntryState::Damaged {
                damage: Damage::Unfinished
            })
        );
        // At no step is a file of the half-placed version handed out for use.
        assert!(components.open_for_use("model").is_err());
        drop(components);
        let again = reopen(&dir);
        assert_finished(&again, &["m", "n", "notes.txt", "old", "sub/mine.txt"], "2");
        drop(again);
        fs::remove_dir_all(dir).expect("clean");
    }
    // Receipt, three old files, folders, three new files, the new receipt, staging, journal.
    assert!(stops >= 10, "{stops}");
}

#[test]
fn a_removal_stopped_at_any_step_is_finished_by_the_next_open() {
    let mut stops = 0;
    for after in 0.. {
        let (dir, _source, components) = prepared("stop-remove");
        STOP_AFTER.with(|cell| cell.set(Some(after)));
        let result = components.remove("model");
        STOP_AFTER.with(|cell| cell.set(None));
        let finished = if result.is_ok() {
            components
        } else {
            stops += 1;
            drop(components);
            reopen(&dir)
        };
        let folder = finished.layout().entry_folder("model").expect("folder");
        assert_eq!(
            crate::layout::list_below(&folder).expect("list"),
            ["files/notes.txt", "files/sub/mine.txt"]
        );
        let again = finished.remove("model").expect("remove again");
        assert_eq!(again.removed_files, 0);
        assert_eq!(again.kept, ["files/notes.txt", "files/sub/mine.txt"]);
        drop(finished);
        fs::remove_dir_all(dir).expect("clean");
        if result.is_ok() {
            break;
        }
    }
    assert!(stops >= 5, "{stops}");
}

#[test]
fn a_change_that_stops_after_its_journal_left_a_temporary_file_names_it() {
    use easylabs_ir::faults::{FileSystem, on_this_thread};
    let held = || FileSystem::keeping_temporary_files("held open");
    // An update.
    let (dir, source, components) = prepared("stop-left-over-update");
    STOP_AFTER.with(|cell| cell.set(Some(0)));
    let result = on_this_thread(held(), || {
        components.install(
            &components.offer("model").expect("offer"),
            &source,
            &options(),
            &mut |_| {},
            &CancelSignal::new(),
        )
    });
    STOP_AFTER.with(|cell| cell.set(None));
    drop(components);
    fs::remove_dir_all(dir).expect("clean");
    let error = result.expect_err("stopped");
    assert!(
        matches!(error, InstallError::Unfinished { .. }),
        "{error:?}"
    );
    assert!(error.to_string().contains("held open"), "{error}");
    // A removal.
    let (dir, _source, components) = prepared("stop-left-over-remove");
    STOP_AFTER.with(|cell| cell.set(Some(0)));
    let result = on_this_thread(held(), || components.remove("model"));
    STOP_AFTER.with(|cell| cell.set(None));
    drop(components);
    fs::remove_dir_all(dir).expect("clean");
    let error = result.expect_err("stopped");
    assert!(error.to_string().contains("held open"), "{error}");
}

#[test]
fn a_stop_between_linking_a_new_file_and_unlinking_its_staging_name_is_finished() {
    for after in 0.. {
        let (dir, source, components) = prepared("stop-link");
        STOP_AFTER.with(|cell| cell.set(Some(after)));
        let result = components.install(
            &components.offer("model").expect("offer"),
            &source,
            &options(),
            &mut |_| {},
            &CancelSignal::new(),
        );
        STOP_AFTER.with(|cell| cell.set(None));
        assert!(
            result.is_err(),
            "no stop left the staging copy of \"m\" in place"
        );
        let staged = crate::layout::names_in(&components.layout().staging()).expect("staging");
        let target = components.files_folder("model").expect("folder").join("m");
        let waiting = staged
            .first()
            .map(|(_, folder)| folder.join("files").join("m"))
            .filter(|copy| copy.exists() && !target.exists());
        if let Some(copy) = waiting {
            // What a stop after the hard link and before the removal of the staging name
            // leaves: the same new file under both names.
            fs::hard_link(&copy, &target).expect("link");
            drop(components);
            let again = reopen(&dir);
            assert_finished(&again, &["m", "n", "notes.txt", "old", "sub/mine.txt"], "2");
            drop(again);
            fs::remove_dir_all(dir).expect("clean");
            return;
        }
        drop(components);
        fs::remove_dir_all(dir).expect("clean");
    }
}

#[test]
fn a_damaged_journal_deletes_nothing_and_blocks_the_entry_with_a_reason() {
    let (dir, source, components) = prepared("bad-journal");
    let journal = components.layout().journal().join("model.json");
    fs::write(&journal, b"{").expect("journal");
    drop(components);
    let again = reopen(&dir);
    assert_eq!(fs::read(&journal).expect("still there"), b"{");
    assert_eq!(
        again
            .status("model", &computer())
            .map(|status| status.state),
        Some(EntryState::Damaged {
            damage: Damage::Unfinished
        })
    );
    let error = again
        .install(
            &again.offer("model").expect("offer"),
            &source,
            &options(),
            &mut |_| {},
            &CancelSignal::new(),
        )
        .expect_err("blocked");
    assert_eq!(error.code(), "EL-COMP-313");
    let files = again.files_folder("model").expect("folder");
    assert_eq!(fs::read(files.join("m")).expect("version 1 stays"), b"m1");
    assert_eq!(
        again.remove("model").expect_err("blocked").code(),
        "EL-COMP-407"
    );
    drop(again);
    fs::remove_dir_all(dir).expect("clean");
}

/// A path in a message is shown below the root; the root itself and a path outside it are
/// shown as ".", never with a name, which is often the name of the person.
#[test]
fn a_path_for_messages_never_names_the_root_or_a_place_outside_it() {
    let root = PathBuf::from("people")
        .join("Beispielnutzer")
        .join("EasyLabs");
    let layout = crate::Layout::new(root.clone());
    assert_eq!(super::shown(&layout, &root), ".");
    assert_eq!(
        super::shown(&layout, &PathBuf::from("elsewhere").join("Beispielnutzer")),
        "."
    );
    assert_eq!(
        super::shown(&layout, &root.join("installed").join("model")),
        "installed/model"
    );
}
