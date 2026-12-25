//! Only files EasyLabs provably wrote are ever deleted or replaced: an update, a repair, a
//! removal and a repeated removal keep every other file in the folder of an entry and report
//! it as data.

mod common;

use common::{Published, catalog, computer, entry, files_below, open, scratch_folder};
use easylabs_components::{
    CancelSignal, Checked, Components, Damage, EntryState, InstallError, InstallOptions, Progress,
};
use std::{fs, path::PathBuf};

fn options() -> InstallOptions {
    InstallOptions {
        profile: computer(),
        allow_unsuitable: false,
    }
}

fn install(components: &Components, published: &Published, id: &str) -> Result<(), InstallError> {
    components
        .install(
            &components.offer(id).unwrap(),
            &published.source(),
            &options(),
            &mut |_: &Progress| {},
            &CancelSignal::new(),
        )
        .map(|_| ())
}

fn state(components: &Components, id: &str) -> EntryState {
    components.status(id, &computer()).unwrap().state
}

/// A source with version 1 of `model` (files `m` and `sub/c`), and components with it.
fn setup(test: &str) -> (PathBuf, Published, Components) {
    let folder = scratch_folder(test);
    let published = Published::new(folder.join("source"));
    let first = catalog(
        1,
        vec![entry("model", "1", &[("m", b"m1"), ("sub/c", b"c1")], &[])],
    );
    published.set_catalog(&first);
    published.put("model", "1", "m", b"m1");
    published.put("model", "1", "sub/c", b"c1");
    let components = open(&folder.join("store"), &first);
    (folder, published, components)
}

/// Offers version 2 of `model` (files `m` and `n`) at the source and takes the catalog.
fn offer_version_two(published: &Published, components: &Components) {
    published.set_catalog(&catalog(
        2,
        vec![entry("model", "2", &[("m", b"m2"), ("n", b"n2")], &[])],
    ));
    published.put("model", "2", "m", b"m2");
    published.put("model", "2", "n", b"n2");
    components.check_for_updates(&published.source()).unwrap();
}

#[test]
fn an_update_keeps_the_files_of_the_user_in_the_folder_of_the_entry() {
    let (folder, published, components) = setup("own-update");
    install(&components, &published, "model").unwrap();
    let files = components.files_folder("model").unwrap();
    fs::write(files.join("notes.txt"), b"mine").unwrap();
    fs::write(files.join("sub").join("more.txt"), b"mine too").unwrap();
    let entry_folder = components.layout().entry_folder("model").unwrap();
    fs::write(entry_folder.join("readme-of-the-user.md"), b"mine three").unwrap();

    offer_version_two(&published, &components);
    let report = components
        .install(
            &components.offer("model").unwrap(),
            &published.source(),
            &options(),
            &mut |_: &Progress| {},
            &CancelSignal::new(),
        )
        .unwrap();
    assert_eq!(report.replaced.as_deref(), Some("1"));
    assert_eq!(
        report.kept,
        [
            "files/notes.txt",
            "files/sub/more.txt",
            "readme-of-the-user.md"
        ]
    );
    assert_eq!(fs::read(files.join("notes.txt")).unwrap(), b"mine");
    assert_eq!(
        fs::read(files.join("sub").join("more.txt")).unwrap(),
        b"mine too"
    );
    assert_eq!(
        fs::read(entry_folder.join("readme-of-the-user.md")).unwrap(),
        b"mine three"
    );
    // The files of version 1 that version 2 does not list are gone; the new ones are there.
    assert_eq!(files_below(&files), ["m", "n", "notes.txt", "sub/more.txt"]);
    assert_eq!(fs::read(files.join("m")).unwrap(), b"m2");
    assert_eq!(
        state(&components, "model"),
        EntryState::Installed {
            version: "2".to_owned(),
            checked: Checked::Unchanged
        }
    );
    components.verify("model").unwrap();
    fs::remove_dir_all(folder).unwrap();
}

#[test]
fn a_removal_and_every_removal_after_it_keep_the_files_of_the_user() {
    let (folder, published, components) = setup("own-remove-twice");
    install(&components, &published, "model").unwrap();
    let files = components.files_folder("model").unwrap();
    let note = files.join("notes.txt");
    fs::write(&note, b"mine").unwrap();

    let first = components.remove("model").unwrap();
    assert_eq!(first.removed_files, 2);
    assert_eq!(first.kept, ["files/notes.txt"]);
    assert!(note.exists());
    assert_eq!(
        state(&components, "model"),
        EntryState::Damaged {
            damage: Damage::MissingReceipt
        }
    );
    for _ in 0..2 {
        let again = components.remove("model").unwrap();
        assert_eq!(again.removed_files, 0);
        assert_eq!(again.kept, ["files/notes.txt"]);
        assert_eq!(fs::read(&note).unwrap(), b"mine");
    }
    fs::remove_dir_all(folder).unwrap();
}

#[test]
fn a_changed_file_of_the_entry_is_kept_and_reported_not_deleted() {
    let (folder, published, components) = setup("own-changed");
    install(&components, &published, "model").unwrap();
    let files = components.files_folder("model").unwrap();
    // Same size, other content: the person edited the file.
    fs::write(files.join("sub").join("c"), b"C1").unwrap();
    let removal = components.remove("model").unwrap();
    assert_eq!(removal.removed_files, 1);
    assert_eq!(removal.changed, ["files/sub/c"]);
    assert_eq!(removal.kept, ["files/sub/c"]);
    assert_eq!(fs::read(files.join("sub").join("c")).unwrap(), b"C1");
    assert!(!files.join("m").exists());
    fs::remove_dir_all(folder).unwrap();
}

#[test]
fn a_repair_keeps_unknown_files_and_takes_over_only_identical_ones() {
    let (folder, published, components) = setup("own-repair");
    let entry_folder = components.layout().entry_folder("model").unwrap();
    let files = entry_folder.join("files");
    fs::create_dir_all(files.join("sub")).unwrap();
    // No receipt: nothing proves whose these files are. `m` has exactly the listed content.
    fs::write(files.join("m"), b"m1").unwrap();
    fs::write(files.join("notes.txt"), b"mine").unwrap();
    assert_eq!(
        state(&components, "model"),
        EntryState::Damaged {
            damage: Damage::MissingReceipt
        }
    );
    install(&components, &published, "model").unwrap();
    assert!(matches!(
        state(&components, "model"),
        EntryState::Installed { .. }
    ));
    assert_eq!(fs::read(files.join("notes.txt")).unwrap(), b"mine");
    components.verify("model").unwrap();
    fs::remove_dir_all(folder).unwrap();
}

#[test]
fn a_repair_never_replaces_a_file_whose_content_is_not_the_listed_one() {
    let (folder, published, components) = setup("own-repair-conflict");
    let files = components.files_folder("model").unwrap();
    fs::create_dir_all(&files).unwrap();
    fs::write(files.join("m"), b"xx").unwrap();
    let error = install(&components, &published, "model").unwrap_err();
    assert_eq!(
        error,
        InstallError::WouldReplace {
            id: "model".to_owned(),
            paths: vec!["files/m".to_owned()]
        }
    );
    assert_eq!(fs::read(files.join("m")).unwrap(), b"xx");
    assert!(components.leftovers().unwrap().is_empty());
    fs::remove_dir_all(folder).unwrap();
}

#[test]
fn an_update_stops_before_it_would_replace_a_changed_file() {
    let (folder, published, components) = setup("own-update-conflict");
    install(&components, &published, "model").unwrap();
    let files = components.files_folder("model").unwrap();
    fs::write(files.join("m"), b"M1").unwrap();
    offer_version_two(&published, &components);
    let error = install(&components, &published, "model").unwrap_err();
    assert_eq!(error.code(), "EL-COMP-312");
    assert_eq!(fs::read(files.join("m")).unwrap(), b"M1");
    // Version 1 is still in place. The change the update came upon (sizes match, so only
    // the checksum shows it) stays visible: the entry shows it as found changed, and a
    // repair, now offered with the file named, keeps it aside.
    assert_eq!(
        state(&components, "model"),
        EntryState::Damaged {
            damage: Damage::Changed {
                paths: vec!["m".to_owned()]
            }
        }
    );
    assert!(components.leftovers().unwrap().is_empty());
    let status = components.status("model", &computer()).unwrap();
    assert_eq!(
        status.remedy.install,
        easylabs_components::Reinstall::Ready {
            set_aside: vec!["files/m".to_owned()]
        }
    );
    install(&components, &published, "model").unwrap();
    assert_eq!(fs::read(files.join("m")).unwrap(), b"m2");
    let entry_folder = components.layout().entry_folder("model").unwrap();
    assert_eq!(
        fs::read(entry_folder.join("changed-1").join("m")).unwrap(),
        b"M1"
    );
    fs::remove_dir_all(folder).unwrap();
}

#[test]
fn a_folder_without_a_valid_receipt_is_never_removed_as_a_whole() {
    let (folder, published, components) = setup("own-invalid-receipt");
    install(&components, &published, "model").unwrap();
    let entry_folder = components.layout().entry_folder("model").unwrap();
    fs::write(entry_folder.join("receipt.json"), b"{").unwrap();
    let removal = components.remove("model").unwrap();
    assert_eq!(removal.removed_files, 0);
    assert_eq!(removal.kept, ["files/m", "files/sub/c", "receipt.json"]);
    assert_eq!(
        files_below(&entry_folder),
        ["files/m", "files/sub/c", "receipt.json"]
    );
    fs::remove_dir_all(folder).unwrap();
}

#[test]
fn a_clean_up_after_a_stop_between_the_renames_of_earlier_builds_keeps_the_files_of_the_user() {
    // Earlier builds moved the old folder into `trash` before moving the new one into
    // place. A stop between the two left the old version, with the files of the person,
    // only in `trash`, and the new one in `staging`.
    let (folder, published, components) = setup("own-legacy-trash");
    install(&components, &published, "model").unwrap();
    let files = components.files_folder("model").unwrap();
    fs::write(files.join("notes.txt"), b"mine").unwrap();
    let parked = components.layout().trash().join("model.99999.1");
    fs::create_dir_all(components.layout().trash()).unwrap();
    fs::rename(components.layout().entry_folder("model").unwrap(), &parked).unwrap();
    let staged = components.layout().staging().join("model.99999.0");
    fs::create_dir_all(staged.join("files")).unwrap();
    fs::write(staged.join("files").join("m"), b"m2").unwrap();

    let cleaned = components.clean_up().unwrap();
    assert_eq!(
        fs::read(parked.join("files").join("notes.txt")).unwrap(),
        b"mine"
    );
    assert!(
        cleaned
            .kept
            .contains(&"trash/model.99999.1/files/notes.txt".to_owned()),
        "{cleaned:?}"
    );
    fs::remove_dir_all(folder).unwrap();
}
