//! Only what held at its last check counts as installed: once a check finds a file that is
//! not the installed one, the entry is damaged, is not offered for use any more, and can be
//! repaired (loaded again after the person agreed) or removed.

mod common;

use common::{Published, catalog, computer, entry, files_below, open, scratch_folder};
use easylabs_components::{
    CancelSignal, Checked, Components, EntryState, InstallError, InstallOptions, Installed,
    Progress,
};
use std::{fs, path::PathBuf};

fn options() -> InstallOptions {
    InstallOptions {
        profile: computer(),
        allow_unsuitable: false,
    }
}

fn install(components: &Components, published: &Published) -> Result<Installed, InstallError> {
    components.install(
        &components.offer("model")?,
        &published.source(),
        &options(),
        &mut |_: &Progress| {},
        &CancelSignal::new(),
    )
}

fn state(components: &Components) -> EntryState {
    components.status("model", &computer()).unwrap().state
}

fn setup(test: &str) -> (PathBuf, Published, Components) {
    let folder = scratch_folder(test);
    let published = Published::new(folder.join("source"));
    let document = catalog(
        1,
        vec![entry(
            "model",
            "1",
            &[("m", b"weights"), ("sub/c", b"{}")],
            &[],
        )],
    );
    published.set_catalog(&document);
    published.put("model", "1", "m", b"weights");
    published.put("model", "1", "sub/c", b"{}");
    let components = open(&folder.join("store"), &document);
    install(&components, &published).unwrap();
    (folder, published, components)
}

/// Changes `m` to other bytes of the same size, as a disk error or another program would.
fn change(components: &Components) {
    let file = components.files_folder("model").unwrap().join("m");
    fs::write(file, b"WEIGHTS").unwrap();
}

#[test]
fn a_check_that_finds_a_changed_file_marks_the_entry_damaged_for_every_reader() {
    let (folder, _published, components) = setup("checked-damaged");
    change(&components);
    assert_eq!(
        components.verify("model").unwrap_err().code(),
        "EL-COMP-603"
    );
    assert!(
        matches!(state(&components), EntryState::Damaged { .. }),
        "{:?}",
        state(&components)
    );
    // Also for a second manager of the same folder, as another window or a worker.
    let second = open(components.layout().root(), &catalog(1, Vec::new()));
    assert!(matches!(
        second.status("model", &computer()),
        None | Some(easylabs_components::EntryStatus {
            state: EntryState::Damaged { .. },
            ..
        })
    ));
    // It is not offered for use, and the order to install it starts with itself again.
    let error = components.open_for_use("model").unwrap_err();
    assert!(
        ["EL-COMP-602", "EL-COMP-603"].contains(&error.code()),
        "{error:?}"
    );
    assert_eq!(components.install_order("model").unwrap(), ["model"]);
    fs::remove_dir_all(folder).unwrap();
}

#[test]
fn a_damaged_entry_can_be_repaired_after_agreement_and_the_changed_file_is_kept() {
    let (folder, published, components) = setup("checked-repair");
    change(&components);
    components.verify("model").unwrap_err();
    let installed = install(&components, &published).unwrap();
    assert!(
        matches!(state(&components), EntryState::Installed { .. }),
        "{:?}",
        state(&components)
    );
    components.verify("model").unwrap();
    let files = components.files_folder("model").unwrap();
    assert_eq!(fs::read(files.join("m")).unwrap(), b"weights");
    // The changed file is not lost: it stands aside in the folder of the entry.
    assert_eq!(installed.kept, ["changed-1/m"]);
    let entry_folder = components.layout().entry_folder("model").unwrap();
    assert_eq!(
        fs::read(entry_folder.join("changed-1").join("m")).unwrap(),
        b"WEIGHTS"
    );
    assert_eq!(
        files_below(&entry_folder),
        ["changed-1/m", "files/m", "files/sub/c", "receipt.json"]
    );
    fs::remove_dir_all(folder).unwrap();
}

#[test]
fn a_damaged_entry_can_be_removed_and_its_changed_file_is_kept() {
    let (folder, _published, components) = setup("checked-remove");
    change(&components);
    components.verify("model").unwrap_err();
    let removal = components.remove("model").unwrap();
    assert_eq!(removal.removed_files, 1);
    assert_eq!(removal.changed, ["files/m"]);
    let files = components.files_folder("model").unwrap();
    assert_eq!(fs::read(files.join("m")).unwrap(), b"WEIGHTS");
    assert!(!files.join("sub").exists());
    fs::remove_dir_all(folder).unwrap();
}

#[test]
fn a_file_put_back_passes_the_next_check_and_the_entry_is_installed_again() {
    let (folder, _published, components) = setup("checked-restored");
    change(&components);
    components.verify("model").unwrap_err();
    let file = components.files_folder("model").unwrap().join("m");
    fs::write(&file, b"weights").unwrap();
    // Still damaged until a check says otherwise.
    assert!(matches!(state(&components), EntryState::Damaged { .. }));
    components.verify("model").unwrap();
    assert!(matches!(state(&components), EntryState::Installed { .. }));
    components.open_for_use("model").unwrap();
    fs::remove_dir_all(folder).unwrap();
}

/// Sets the time of the last change of `file` to a fixed moment, so that a test does not
/// depend on how fine the clock of the file system is.
fn touch(file: &std::path::Path, seconds: u64) {
    fs::File::options()
        .write(true)
        .open(file)
        .unwrap()
        .set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(seconds))
        .unwrap();
}

#[test]
fn an_install_counts_as_checked_and_a_touched_file_only_after_the_next_check() {
    let (folder, _published, components) = setup("checked-fresh");
    let installed = |checked| EntryState::Installed {
        version: "1".to_owned(),
        checked,
    };
    assert_eq!(state(&components), installed(Checked::Unchanged));
    // Same content, another time of change: nothing is known to be wrong, but nothing is
    // claimed either.
    let file = components.files_folder("model").unwrap().join("m");
    touch(&file, 86_400);
    assert_eq!(state(&components), installed(Checked::NotSince));
    components.verify("model").unwrap();
    assert_eq!(state(&components), installed(Checked::Unchanged));
    // Without a noted check, as after an install by an earlier build.
    fs::remove_file(components.layout().root().join("checks").join("model.json")).unwrap();
    assert_eq!(state(&components), installed(Checked::NotSince));
    components.open_for_use("model").unwrap();
    assert_eq!(state(&components), installed(Checked::Unchanged));
    fs::remove_dir_all(folder).unwrap();
}

#[test]
fn a_finding_of_an_earlier_receipt_never_holds_for_a_new_one() {
    let (folder, published, components) = setup("checked-new-receipt");
    change(&components);
    components.verify("model").unwrap_err();
    // The repair writes a receipt with the same bytes as the damaged one; the finding of
    // the check before must not mark it damaged.
    install(&components, &published).unwrap();
    assert_eq!(
        state(&components),
        EntryState::Installed {
            version: "1".to_owned(),
            checked: Checked::Unchanged
        }
    );
    // A removal forgets the finding with the receipt.
    change(&components);
    components.verify("model").unwrap_err();
    components.remove("model").unwrap();
    assert!(
        !components
            .layout()
            .root()
            .join("checks")
            .join("model.json")
            .exists()
    );
    fs::remove_dir_all(folder).unwrap();
}
