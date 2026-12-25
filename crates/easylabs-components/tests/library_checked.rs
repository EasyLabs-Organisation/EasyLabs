//! The library shows as loaded only what held at its last check, repairs or deletes what a
//! check found changed, and neither deletes nor loads again what is in use.

mod library_support;

use easylabs_components::{
    CancelSignal, Checked, Damage, Library, LibraryError, LibraryState, RemoveError,
};
use library_support::{
    FakeServer, REVISION, Reply, catalog, content, entry, file_url, files_below, open, plenty,
    scratch_folder,
};
use std::{fs, path::Path, sync::Arc};

const ID: &str = "data.stories";

fn loaded(root: &Path, bytes: &[u8]) -> (Arc<Library>, Arc<FakeServer>) {
    let library = open(
        root,
        &catalog(1, vec![entry(ID, &[("stories.txt", bytes)])]),
    );
    let server = FakeServer::new();
    server.on(&file_url("stories.txt"), vec![Reply::File(bytes.to_vec())]);
    load(&library, &server).unwrap();
    (library, server)
}

fn load(library: &Library, server: &FakeServer) -> Result<(), LibraryError> {
    let agreement = library.offer(ID).unwrap().agree();
    library
        .load(
            &agreement,
            server,
            &plenty(),
            &mut |_| {},
            &CancelSignal::new(),
        )
        .map(|_| ())
}

fn state(library: &Library) -> LibraryState {
    library.row(ID).unwrap().state
}

/// Writes other bytes of the same size into the file and gives it a time of change other
/// than the noted one, independent of the clock of the file system.
fn change(root: &Path) {
    let file = root
        .join("installed")
        .join(ID)
        .join("files")
        .join("stories.txt");
    let mut bytes = fs::read(&file).unwrap();
    bytes[0] ^= 0xff;
    fs::write(&file, bytes).unwrap();
    let moment = std::time::UNIX_EPOCH + std::time::Duration::from_secs(86_400);
    fs::File::options()
        .write(true)
        .open(&file)
        .unwrap()
        .set_modified(moment)
        .unwrap();
}

#[test]
fn a_changed_file_is_not_freshly_checked_then_damaged_then_repaired_after_agreement() {
    let root = scratch_folder("library-checked");
    let bytes = content(40_000, 3);
    let (library, server) = loaded(&root, &bytes);
    assert_eq!(
        state(&library),
        LibraryState::Present {
            revision: REVISION.to_owned(),
            checked: Checked::Unchanged
        }
    );

    change(&root);
    // The cheap look does not claim a check it did not make.
    assert_eq!(
        state(&library),
        LibraryState::Present {
            revision: REVISION.to_owned(),
            checked: Checked::NotSince
        }
    );
    assert_eq!(
        library.view().rows[0].state.text_key(),
        "library_state.present_unchecked"
    );
    // Opening for use checks, finds the change, and from then on the entry is damaged.
    assert_eq!(library.open_for_use(ID).unwrap_err().code(), "EL-COMP-603");
    assert_eq!(
        state(&library),
        LibraryState::Damaged {
            damage: Damage::Changed {
                paths: vec!["stories.txt".to_owned()]
            }
        }
    );
    assert!(state(&library).can_load(), "a repair is offered");
    assert!(library.files_folder(ID).is_none(), "not offered for use");

    // A repair after agreement loads it again and keeps the changed file aside.
    load(&library, &server).unwrap();
    assert_eq!(
        state(&library),
        LibraryState::Present {
            revision: REVISION.to_owned(),
            checked: Checked::Unchanged
        }
    );
    let entry = root.join("installed").join(ID);
    assert_eq!(
        files_below(&entry),
        ["changed-1/stories.txt", "files/stories.txt", "receipt.json"]
    );
    assert_eq!(
        fs::read(entry.join("files").join("stories.txt")).unwrap(),
        bytes
    );
    library.open_for_use(ID).unwrap();
    drop(library);
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_damaged_entry_can_be_deleted_and_the_changed_file_stays() {
    let root = scratch_folder("library-checked-delete");
    let bytes = content(30_000, 4);
    let (library, _server) = loaded(&root, &bytes);
    change(&root);
    library.verify(ID).unwrap_err();
    let deleted = library.delete(ID).unwrap();
    assert_eq!(deleted.removed_files, 0);
    assert_eq!(deleted.kept, ["files/stories.txt"]);
    assert!(matches!(state(&library), LibraryState::Damaged { .. }));
    drop(library);
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn an_entry_in_use_is_neither_deleted_nor_loaded_again() {
    let root = scratch_folder("library-in-use");
    let bytes = content(30_000, 5);
    let (library, server) = loaded(&root, &bytes);
    let in_use = library.open_for_use(ID).unwrap();
    let error = library.delete(ID).unwrap_err();
    assert_eq!(
        error,
        LibraryError::Remove(RemoveError::InUse { id: ID.to_owned() })
    );
    assert_eq!(error.code(), "EL-COMP-408");
    assert_eq!(
        fs::read(in_use.files_folder().join("stories.txt")).unwrap(),
        bytes
    );
    // Loading it again is refused as well while it is in use.
    let again = load(&library, &server);
    assert_eq!(again.unwrap_err().code(), "EL-COMP-317");
    drop(in_use);
    load(&library, &server).unwrap();
    library.delete(ID).unwrap();
    assert!(files_below(&root.join("installed")).is_empty());
    drop(library);
    fs::remove_dir_all(root).unwrap();
}
