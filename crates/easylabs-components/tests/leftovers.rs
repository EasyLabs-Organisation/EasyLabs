//! What a crash leaves behind is recognised, never reported as installed, and cleaned up.

mod common;

use common::{Published, catalog, computer, entry, files_below, open, scratch_folder};
use easylabs_components::{
    CancelSignal, Checked, Components, Damage, EntryState, InstallOptions, Progress, VerifyError,
};
use std::{fs, path::PathBuf};

fn setup(test: &str) -> (PathBuf, Published, Components) {
    let folder = scratch_folder(test);
    let published = Published::new(folder.join("source"));
    let document = catalog(
        1,
        vec![
            entry(
                "models.tiny",
                "1.0.0",
                &[("model.bin", b"weights"), ("sub/config.json", b"{}")],
                &[],
            ),
            entry("data.other", "1", &[("other.txt", b"other")], &[]),
        ],
    );
    published.set_catalog(&document);
    published.put("models.tiny", "1.0.0", "model.bin", b"weights");
    published.put("models.tiny", "1.0.0", "sub/config.json", b"{}");
    published.put("data.other", "1", "other.txt", b"other");
    let components = open(&folder.join("components"), &document);
    (folder, published, components)
}

fn install(components: &Components, published: &Published, id: &str) {
    components
        .install(
            &components.offer(id).unwrap(),
            &published.source(),
            &InstallOptions {
                profile: computer(),
                allow_unsuitable: false,
            },
            &mut |_: &Progress| {},
            &CancelSignal::new(),
        )
        .unwrap();
}

fn state(components: &Components, id: &str) -> EntryState {
    components.status(id, &computer()).unwrap().state
}

#[test]
fn a_download_cut_off_by_a_crash_is_not_installed_and_is_cleaned_up() {
    let (folder, published, components) = setup("crash-staging");
    // What a crash in the middle of a download leaves: a staging folder with part of a file.
    let staging = components.layout().staging().join("models.tiny.99999.0");
    fs::create_dir_all(staging.join("files")).unwrap();
    fs::write(staging.join("files").join("model.bin"), b"weig").unwrap();
    let trash = components.layout().trash().join("models.tiny.99999.1");
    fs::create_dir_all(&trash).unwrap();
    fs::write(trash.join("receipt.json"), b"{").unwrap();

    assert_eq!(state(&components, "models.tiny"), EntryState::NotInstalled);
    let mut leftovers = components.leftovers().unwrap();
    leftovers.sort();
    assert_eq!(
        leftovers,
        ["staging/models.tiny.99999.0", "trash/models.tiny.99999.1"]
    );

    let cleaned = components.clean_up().unwrap();
    assert_eq!(cleaned.removed, ["staging/models.tiny.99999.0"]);
    // The folder in `trash` holds a receipt that is not valid: nothing proves that its file
    // is EasyLabs's, so it stays and is reported.
    assert_eq!(cleaned.kept, ["trash/models.tiny.99999.1/receipt.json"]);
    assert_eq!(
        components.leftovers().unwrap(),
        ["trash/models.tiny.99999.1"]
    );
    assert!(files_below(&components.layout().staging()).is_empty());
    assert_eq!(fs::read(trash.join("receipt.json")).unwrap(), b"{");

    install(&components, &published, "models.tiny");
    assert!(matches!(
        state(&components, "models.tiny"),
        EntryState::Installed { .. }
    ));
    fs::remove_dir_all(folder).unwrap();
}

#[test]
fn a_folder_without_a_receipt_is_damaged_not_installed() {
    let (folder, published, components) = setup("no-receipt");
    let files = components
        .layout()
        .entry_folder("models.tiny")
        .unwrap()
        .join("files");
    fs::create_dir_all(&files).unwrap();
    fs::write(files.join("model.bin"), b"weights").unwrap();
    assert_eq!(
        state(&components, "models.tiny"),
        EntryState::Damaged {
            damage: Damage::MissingReceipt
        }
    );
    // Installing again repairs it.
    install(&components, &published, "models.tiny");
    assert!(matches!(
        state(&components, "models.tiny"),
        EntryState::Installed { .. }
    ));
    fs::remove_dir_all(folder).unwrap();
}

#[test]
fn a_missing_or_shortened_file_is_damage() {
    let (folder, published, components) = setup("damaged-files");
    install(&components, &published, "models.tiny");
    let files = components.files_folder("models.tiny").unwrap();

    fs::write(files.join("model.bin"), b"weig").unwrap();
    assert_eq!(
        state(&components, "models.tiny"),
        EntryState::Damaged {
            damage: Damage::WrongSize {
                path: "model.bin".to_owned(),
                expected: 7,
                found: 4
            }
        }
    );
    fs::remove_file(files.join("model.bin")).unwrap();
    assert_eq!(
        state(&components, "models.tiny"),
        EntryState::Damaged {
            damage: Damage::MissingFile {
                path: "model.bin".to_owned()
            }
        }
    );
    install(&components, &published, "models.tiny");
    assert!(matches!(
        state(&components, "models.tiny"),
        EntryState::Installed { .. }
    ));
    fs::remove_dir_all(folder).unwrap();
}

#[test]
fn verify_finds_a_changed_file_of_the_same_size() {
    let (folder, published, components) = setup("verify");
    install(&components, &published, "models.tiny");
    let files = components.files_folder("models.tiny").unwrap();
    fs::write(files.join("model.bin"), b"WEIGHTS").unwrap();
    // A time of change other than the noted one, set here so that the test does not depend
    // on how fine the clock of the file system is.
    let moment = std::time::UNIX_EPOCH + std::time::Duration::from_secs(86_400);
    fs::File::options()
        .write(true)
        .open(files.join("model.bin"))
        .unwrap()
        .set_modified(moment)
        .unwrap();
    // Sizes still match, so the cheap look finds no damage, but it does not claim the
    // files are checked either.
    assert_eq!(
        state(&components, "models.tiny"),
        EntryState::Installed {
            version: "1.0.0".to_owned(),
            checked: Checked::NotSince
        }
    );
    let error = components.verify("models.tiny").unwrap_err();
    assert_eq!(error.code(), "EL-COMP-603");
    assert!(matches!(error, VerifyError::ChecksumMismatch { .. }));
    // From the check on, the entry is damaged for every reader, not installed.
    assert_eq!(
        state(&components, "models.tiny"),
        EntryState::Damaged {
            damage: Damage::Changed {
                paths: vec!["model.bin".to_owned()]
            }
        }
    );
    assert_eq!(
        components.verify("data.other").unwrap_err().code(),
        "EL-COMP-601"
    );
    fs::remove_dir_all(folder).unwrap();
}

#[test]
fn remove_keeps_files_that_are_not_the_entrys_and_touches_no_other_entry() {
    let (folder, published, components) = setup("remove-exact");
    install(&components, &published, "models.tiny");
    install(&components, &published, "data.other");
    let files = components.files_folder("models.tiny").unwrap();
    fs::write(files.join("sub").join("my-notes.txt"), b"mine").unwrap();

    let removal = components.remove("models.tiny").unwrap();
    assert_eq!(removal.removed_files, 2);
    assert_eq!(removal.kept, ["files/sub/my-notes.txt"]);
    assert!(removal.changed.is_empty());
    assert_eq!(
        files_below(&components.layout().entry_folder("models.tiny").unwrap()),
        ["files/sub/my-notes.txt"]
    );
    assert!(matches!(
        state(&components, "data.other"),
        EntryState::Installed { .. }
    ));
    assert_eq!(
        fs::read(
            components
                .files_folder("data.other")
                .unwrap()
                .join("other.txt")
        )
        .unwrap(),
        b"other"
    );
    fs::remove_dir_all(folder).unwrap();
}

#[test]
fn a_forged_receipt_cannot_reach_outside_the_entry() {
    let (folder, published, components) = setup("forged-receipt");
    install(&components, &published, "models.tiny");
    let outside = components.layout().root().join("precious.txt");
    fs::write(&outside, b"precious").unwrap();
    let receipt = components
        .layout()
        .entry_folder("models.tiny")
        .unwrap()
        .join("receipt.json");
    let text = fs::read_to_string(&receipt).unwrap();
    let forged = text.replacen("\"model.bin\"", "\"../../precious.txt\"", 1);
    assert_ne!(text, forged);
    fs::write(&receipt, forged).unwrap();

    match state(&components, "models.tiny") {
        EntryState::Damaged {
            damage: Damage::InvalidReceipt { detail },
        } => assert!(detail.contains("files[0].path"), "{detail}"),
        other => panic!("unexpected state {other:?}"),
    }
    // Without a valid receipt nothing proves which files are the entry's: removing keeps
    // them all and reports them; it never reaches outside the entry.
    let removal = components.remove("models.tiny").unwrap();
    assert_eq!(removal.removed_files, 0);
    assert_eq!(
        removal.kept,
        ["files/model.bin", "files/sub/config.json", "receipt.json"]
    );
    assert_eq!(
        files_below(&components.layout().entry_folder("models.tiny").unwrap()),
        ["files/model.bin", "files/sub/config.json", "receipt.json"]
    );
    assert_eq!(fs::read(&outside).unwrap(), b"precious");
    assert!(matches!(
        state(&components, "data.other"),
        EntryState::NotInstalled
    ));
    fs::remove_dir_all(folder).unwrap();
}

#[test]
fn remove_refuses_an_id_that_is_not_a_folder_name() {
    let (folder, _published, components) = setup("remove-bad-id");
    let error = components.remove("../components").unwrap_err();
    assert_eq!(error.code(), "EL-COMP-401");
    assert!(folder.join("components").exists());
    fs::remove_dir_all(folder).unwrap();
}
