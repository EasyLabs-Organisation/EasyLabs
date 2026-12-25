//! Every state the folder of a library entry can be found in, against every action the
//! window offers for it: an action that is offered has to do what it promises, and one
//! that is not offered must not have been able to.
//!
//! The table of what is offered is written down here, from what each state is, apart from
//! the code that decides it. Loading promises the listed revision in place, checked, with
//! every byte of the person kept; deleting promises that nothing EasyLabs wrote stays, also
//! with every byte of the person kept, and that what is offered afterwards is again true.
//! Then the sequences around it: a library with an older catalog on the same folder, a
//! finding that cannot be written, an update over a change no check saw yet.

mod library_support;

use easylabs_components::{CancelSignal, Library, LibraryError, LibraryState, Loaded};
use library_support::{
    FakeServer, REVISION, Reply, ScratchFolder, catalog, content, entry, file_url, library_limits,
    open, plenty, read_catalog, scratch_folder, sha256_hex,
};
use serde_json::json;
use std::{
    fs,
    path::{Path, PathBuf},
    sync::Arc,
};

const ID: &str = "data.stories";
const MAIN: &str = "stories.txt";
const NESTED: &str = "parts/notes.txt";

fn load_with(library: &Library, server: &FakeServer) -> Result<Loaded, LibraryError> {
    let agreement = library.offer(ID).unwrap().agree();
    library.load(
        &agreement,
        server,
        &plenty(),
        &mut |_| {},
        &CancelSignal::new(),
    )
}

struct Fixture {
    root: PathBuf,
    library: Arc<Library>,
    server: Arc<FakeServer>,
    main: Vec<u8>,
    nested: Vec<u8>,
    // Last: dropped after the library, so that nothing is open in the folder any more.
    scratch: ScratchFolder,
}

impl Fixture {
    fn new(test: &str) -> Self {
        let scratch = scratch_folder(test);
        let root = scratch.join("library");
        let main = content(5_000, 7);
        let nested = content(300, 9);
        let library = open(
            &root,
            &catalog(1, vec![entry(ID, &[(MAIN, &main), (NESTED, &nested)])]),
        );
        let server = FakeServer::new();
        server.on(&file_url(MAIN), vec![Reply::File(main.clone())]);
        server.on(&file_url(NESTED), vec![Reply::File(nested.clone())]);
        Self {
            scratch,
            root,
            library,
            server,
            main,
            nested,
        }
    }

    fn load(&self) -> Result<Loaded, LibraryError> {
        load_with(&self.library, &self.server)
    }

    fn installed(&self) -> PathBuf {
        self.root.join("installed")
    }

    fn entry_folder(&self) -> PathBuf {
        self.installed().join(ID)
    }

    fn file(&self, path: &str) -> PathBuf {
        let mut file = self.entry_folder().join("files");
        file.extend(path.split('/'));
        file
    }

    fn listed(&self) -> [(&'static str, &[u8]); 2] {
        [(MAIN, &self.main), (NESTED, &self.nested)]
    }

    /// The listed file, changed by the person without changing its size.
    fn same_size_other(&self) -> Vec<u8> {
        self.main.iter().map(|byte| byte ^ 0x5a).collect()
    }

    fn state(&self) -> LibraryState {
        self.library.row(ID).unwrap().state
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.scratch);
    }
}

/// Every regular file below `folder` with its bytes, as paths relative to it; a file in
/// the place of `folder` is listed with an empty path.
fn files_below(folder: &Path) -> Vec<(String, Vec<u8>)> {
    let mut found = Vec::new();
    if fs::symlink_metadata(folder).is_ok_and(|metadata| metadata.is_file()) {
        found.push((String::new(), fs::read(folder).unwrap()));
    }
    let mut open = vec![(folder.to_path_buf(), String::new())];
    while let Some((path, prefix)) = open.pop() {
        let Ok(items) = fs::read_dir(&path) else {
            continue;
        };
        for item in items.flatten() {
            let name = item.file_name().to_string_lossy().into_owned();
            let relative = if prefix.is_empty() {
                name
            } else {
                format!("{prefix}/{name}")
            };
            let kind = item.file_type().unwrap();
            if kind.is_dir() {
                open.push((item.path(), relative));
            } else if kind.is_file() {
                found.push((relative, fs::read(item.path()).unwrap()));
            }
        }
    }
    found.sort();
    found
}

/// The bytes in the folder of the entry that are not EasyLabs's: every file but the
/// receipt that is not a listed file with its listed content at its listed place.
fn foreign_bytes(fixture: &Fixture) -> Vec<Vec<u8>> {
    let listed = fixture.listed();
    let mut bytes: Vec<Vec<u8>> = files_below(&fixture.entry_folder())
        .into_iter()
        .filter(|(path, _)| path != "receipt.json")
        .filter(|(path, content)| {
            !listed
                .iter()
                .any(|(name, listed)| *path == format!("files/{name}") && content == listed)
        })
        .map(|(_, content)| content)
        .collect();
    bytes.sort();
    bytes
}

/// Whether every byte sequence of `before` is still somewhere in the folder of the entry.
fn kept(fixture: &Fixture, before: &[Vec<u8>]) -> bool {
    let mut now: Vec<Vec<u8>> = files_below(&fixture.entry_folder())
        .into_iter()
        .map(|(_, content)| content)
        .collect();
    before.iter().all(
        |wanted| match now.iter().position(|content| content == wanted) {
            Some(at) => {
                now.remove(at);
                true
            }
            None => false,
        },
    )
}

/// The states, each made from a fresh library.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Made {
    Missing,
    Shortened,
    Longer,
    ChangedFound,
    ChangedUnseen,
    FolderInPlace,
    ExtraFile,
    NoReceiptIdentical,
    NoReceiptForeign,
    NoReceiptEmpty,
    InvalidReceipt,
    JournalGarbage,
    JournalRemoval,
    NotAFolder,
    ParentBlocked,
}

const ALL: [Made; 15] = [
    Made::Missing,
    Made::Shortened,
    Made::Longer,
    Made::ChangedFound,
    Made::ChangedUnseen,
    Made::FolderInPlace,
    Made::ExtraFile,
    Made::NoReceiptIdentical,
    Made::NoReceiptForeign,
    Made::NoReceiptEmpty,
    Made::InvalidReceipt,
    Made::JournalGarbage,
    Made::JournalRemoval,
    Made::NotAFolder,
    Made::ParentBlocked,
];

/// What the window has to offer in each state: (load, delete). Written down from what
/// the state is, not computed by the library.
fn offered(made: Made) -> (bool, bool) {
    match made {
        // A receipt says what is EasyLabs's: loading again puts the listed files in
        // place and keeps what differs aside; deleting deletes what is unchanged.
        Made::Missing
        | Made::Shortened
        | Made::Longer
        | Made::ChangedFound
        | Made::FolderInPlace => (true, true),
        // Loaded as listed, as far as anything shows: nothing to repair, it can go.
        Made::ChangedUnseen | Made::ExtraFile => (false, true),
        // No receipt: files with exactly the listed content are taken over by a load;
        // deleting deletes no file it cannot prove is EasyLabs's.
        Made::NoReceiptIdentical => (true, false),
        // No receipt, and something else where a listed file goes: the person decides.
        Made::NoReceiptForeign | Made::ParentBlocked => (false, false),
        // An empty folder: loading fills it, deleting removes it.
        Made::NoReceiptEmpty => (true, true),
        // A receipt that cannot be read, a journal that cannot be read, a file in the
        // place of the folder: EasyLabs touches none of them.
        Made::InvalidReceipt | Made::JournalGarbage | Made::NotAFolder => (false, false),
        // A removal that was interrupted: either action finishes it first.
        Made::JournalRemoval => (true, true),
    }
}

/// Makes the state `made` in a fresh library.
fn make(made: Made) -> Fixture {
    let fixture = Fixture::new(&format!("remedy-{made:?}").to_lowercase());
    let loaded_first = !matches!(
        made,
        Made::NoReceiptEmpty | Made::NotAFolder | Made::ParentBlocked
    );
    if loaded_first {
        fixture.load().unwrap();
    }
    let main = fixture.file(MAIN);
    let journal = fixture.root.join("journal").join(format!("{ID}.json"));
    match made {
        Made::Missing => fs::remove_file(&main).unwrap(),
        Made::Shortened => fs::write(&main, &fixture.main[..3]).unwrap(),
        Made::Longer => {
            let mut longer = fixture.main.clone();
            longer.extend_from_slice(b"appended by the person");
            fs::write(&main, longer).unwrap();
        }
        Made::ChangedFound => {
            fs::write(&main, fixture.same_size_other()).unwrap();
            fixture.library.verify(ID).unwrap_err();
        }
        Made::ChangedUnseen => fs::write(&main, fixture.same_size_other()).unwrap(),
        Made::FolderInPlace => {
            fs::remove_file(&main).unwrap();
            fs::create_dir_all(&main).unwrap();
            fs::write(main.join("inside.txt"), b"a file of the person").unwrap();
        }
        Made::ExtraFile => {
            fs::write(fixture.file("mine.txt"), b"notes of the person").unwrap();
        }
        Made::NoReceiptIdentical => {
            fs::remove_file(fixture.entry_folder().join("receipt.json")).unwrap();
        }
        Made::NoReceiptForeign => {
            fs::remove_file(fixture.entry_folder().join("receipt.json")).unwrap();
            fs::write(&main, b"the person's own text").unwrap();
        }
        Made::NoReceiptEmpty => fs::create_dir_all(fixture.entry_folder().join("files")).unwrap(),
        Made::InvalidReceipt => {
            fs::write(fixture.entry_folder().join("receipt.json"), b"{").unwrap();
        }
        Made::JournalGarbage => fs::write(&journal, b"not a journal").unwrap(),
        Made::JournalRemoval => {
            let receipt = fs::read(fixture.entry_folder().join("receipt.json")).unwrap();
            let spec = |path: &str, bytes: &[u8]| json!({"path": path, "bytes": bytes.len(), "sha256": sha256_hex(bytes)});
            let removal = json!({
                "schema_version": 1,
                "id": ID,
                "kind": "remove",
                "staging": null,
                "old_receipt": sha256_hex(&receipt),
                "new_receipt": null,
                "old": [spec(MAIN, &fixture.main), spec(NESTED, &fixture.nested)],
                "new": []
            });
            fs::write(&journal, serde_json::to_vec(&removal).unwrap()).unwrap();
        }
        Made::NotAFolder => {
            fs::create_dir_all(fixture.installed()).unwrap();
            fs::write(fixture.entry_folder(), b"a file where the folder goes").unwrap();
        }
        Made::ParentBlocked => {
            fs::create_dir_all(fixture.entry_folder().join("files")).unwrap();
            fs::write(fixture.file("parts"), b"a file of the person").unwrap();
        }
    }
    fixture
}

/// The promise of a load: the listed revision in place and checked, every byte of the
/// person kept.
fn assert_loaded(
    fixture: &Fixture,
    made: Made,
    before: &[Vec<u8>],
    result: Result<Loaded, LibraryError>,
) {
    let loaded = result.unwrap_or_else(|error| panic!("{made:?}: offered load failed: {error}"));
    assert!(!loaded.already_present, "{made:?}: nothing was repaired");
    match fixture.state() {
        LibraryState::Present { revision, .. } => assert_eq!(revision, REVISION, "{made:?}"),
        other => panic!("{made:?}: after the load the state is {other:?}"),
    }
    for (path, listed) in fixture.listed() {
        assert_eq!(
            fs::read(fixture.file(path)).unwrap(),
            listed,
            "{made:?}: {path}"
        );
    }
    fixture.library.verify(ID).unwrap();
    assert!(
        kept(fixture, before),
        "{made:?}: bytes of the person were lost"
    );
}

/// The promise of a deletion: nothing EasyLabs wrote stays, every byte of the person does,
/// and what is offered afterwards does what it promises.
fn assert_deleted(fixture: &Fixture, made: Made, before: &[Vec<u8>]) {
    fixture
        .library
        .delete(ID)
        .unwrap_or_else(|error| panic!("{made:?}: offered delete failed: {error}"));
    for (path, listed) in fixture.listed() {
        let place = fixture.file(path);
        assert!(
            fs::read(&place).map_or(true, |bytes| bytes != listed),
            "{made:?}: {path} of EasyLabs is still there"
        );
    }
    assert!(
        !fixture.entry_folder().join("receipt.json").exists(),
        "{made:?}"
    );
    assert!(
        kept(fixture, before),
        "{made:?}: bytes of the person were lost"
    );
    let row = fixture.library.row(ID).unwrap();
    assert!(!row.can_delete(), "{made:?}: deleting again is offered");
    if row.can_load() {
        let again = fixture.load();
        assert_loaded(fixture, made, before, again);
    }
}

#[test]
fn every_state_offers_exactly_the_actions_that_cure_it() {
    let mut wrong = Vec::new();
    for made in ALL {
        let fixture = make(made);
        let row = fixture.library.row(ID).unwrap();
        let shown = (row.can_load(), row.can_delete());
        if shown != offered(made) {
            wrong.push(format!(
                "{made:?}: offers (load, delete) = {shown:?}, the table says {:?}; state {:?}",
                offered(made),
                row.state
            ));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn every_offered_load_puts_the_listed_revision_in_place_and_keeps_the_bytes_of_the_person() {
    for made in ALL.into_iter().filter(|made| offered(*made).0) {
        let fixture = make(made);
        let before = foreign_bytes(&fixture);
        let result = fixture.load();
        assert_loaded(&fixture, made, &before, result);
    }
}

#[test]
fn every_offered_delete_leaves_nothing_of_easylabs_and_every_byte_of_the_person() {
    for made in ALL.into_iter().filter(|made| offered(*made).1) {
        let fixture = make(made);
        let before = foreign_bytes(&fixture);
        assert_deleted(&fixture, made, &before);
    }
}

#[test]
fn a_load_that_is_not_offered_would_not_have_cured_and_changes_nothing() {
    for made in ALL.into_iter().filter(|made| !offered(*made).0) {
        let fixture = make(made);
        if matches!(fixture.state(), LibraryState::Present { .. }) {
            // Nothing to cure: a load finds it in place.
            continue;
        }
        let before = files_below(&fixture.installed());
        let requests = fixture.server.requests().len();
        if let Ok(loaded) = fixture.load() {
            panic!("{made:?}: a load that is not offered succeeded: {loaded:?}");
        }
        assert_eq!(
            fixture.server.requests().len(),
            requests,
            "{made:?}: it asked the source"
        );
        assert_eq!(files_below(&fixture.installed()), before, "{made:?}");
    }
}

#[test]
fn a_delete_that_is_not_offered_would_have_deleted_nothing() {
    for made in ALL.into_iter().filter(|made| !offered(*made).1) {
        let fixture = make(made);
        let before = files_below(&fixture.installed());
        let _ = fixture.library.delete(ID);
        assert_eq!(files_below(&fixture.installed()), before, "{made:?}");
    }
}

/// A second library on the same folder, with an older catalog than the one the entry was
/// loaded from: whatever state the entry is in, it offers neither an update nor a repair,
/// and loading anyway stops before it asks its source, with every file as it was.
#[test]
fn a_library_with_an_older_catalog_never_puts_its_older_files_in_place() {
    let damages: [Option<Made>; 4] = [
        None,
        Some(Made::Missing),
        Some(Made::Shortened),
        Some(Made::ChangedFound),
    ];
    for damage in damages {
        let scratch = scratch_folder("older-catalog");
        let root = scratch.join("library");
        let old = content(4_000, 3);
        let new = content(4_500, 5);
        let newer = open(&root, &catalog(2, vec![entry(ID, &[(MAIN, &new)])]));
        let new_server = FakeServer::new();
        new_server.on(&file_url(MAIN), vec![Reply::File(new.clone())]);
        load_with(&newer, &new_server).unwrap();

        let older = open(&root, &catalog(1, vec![entry(ID, &[(MAIN, &old)])]));
        let old_server = FakeServer::new();
        old_server.on(&file_url(MAIN), vec![Reply::File(old.clone())]);
        let main = root.join("installed").join(ID).join("files").join(MAIN);
        match damage {
            None => {}
            Some(Made::Missing) => fs::remove_file(&main).unwrap(),
            Some(Made::Shortened) => fs::write(&main, &new[..10]).unwrap(),
            Some(_) => {
                fs::write(&main, new.iter().map(|byte| !byte).collect::<Vec<u8>>()).unwrap();
                newer.verify(ID).unwrap_err();
            }
        }
        let installed = root.join("installed");
        let before = files_below(&installed);

        let row = older.row(ID).unwrap();
        assert!(
            !matches!(row.state, LibraryState::UpdateAvailable { .. }),
            "{damage:?}: an older catalog offers an update: {:?}",
            row.state
        );
        assert!(
            !row.can_load(),
            "{damage:?}: an older catalog offers to load"
        );
        let error = load_with(&older, &old_server).unwrap_err();
        assert_eq!(error.code(), "EL-COMP-314", "{damage:?}: {error}");
        assert!(
            old_server.requests().is_empty(),
            "{damage:?}: the older source was asked"
        );
        assert_eq!(files_below(&installed), before, "{damage:?}");

        // The newer catalog still repairs it.
        if damage.is_some() {
            assert!(newer.row(ID).unwrap().can_load(), "{damage:?}");
            load_with(&newer, &new_server).unwrap();
        }
        newer.verify(ID).unwrap();
        assert_eq!(fs::read(&main).unwrap(), new, "{damage:?}");
        drop((newer, older));
        let _ = fs::remove_dir_all(&scratch);
    }
}

/// Makes the file of the findings of `fixture` impossible to write: a folder in its place,
/// or the file write-protected. Gives back what undoes it.
///
/// Elsewhere than on Windows the folder of the file is protected instead: there a protected
/// file can still be replaced by another one.
fn block_the_record(fixture: &Fixture, folder: bool) -> impl FnOnce() + '_ {
    let checks = fixture.root.join("checks");
    let record = checks.join(format!("{ID}.json"));
    let protected = if cfg!(windows) {
        record.clone()
    } else {
        checks
    };
    if folder {
        let _ = fs::remove_file(&record);
        fs::create_dir_all(record.join("inside")).unwrap();
    } else {
        assert!(record.is_file(), "the install noted no check");
        let mut permissions = fs::metadata(&protected).unwrap().permissions();
        permissions.set_readonly(true);
        fs::set_permissions(&protected, permissions).unwrap();
    }
    move || {
        if folder {
            fs::remove_dir_all(&record).unwrap();
        } else {
            let mut permissions = fs::metadata(&protected).unwrap().permissions();
            #[allow(clippy::permissions_set_readonly_false)]
            permissions.set_readonly(false);
            fs::set_permissions(&protected, permissions).unwrap();
        }
    }
}

/// A check that finds a change and cannot write it down says so, and the damage stays in
/// the state, also after the file can be written again, until a repair cures it.
#[test]
fn a_finding_that_cannot_be_written_is_reported_and_stays_until_it_is_cured() {
    for folder in [true, false] {
        let fixture = Fixture::new("record-blocked");
        fixture.load().unwrap();
        if !folder && !easylabs_ir::test_links::rights_bind(&fixture.root) {
            continue;
        }
        let unblock = block_the_record(&fixture, folder);
        let person = fixture.same_size_other();
        fs::write(fixture.file(MAIN), &person).unwrap();

        let error = fixture.library.verify(ID).unwrap_err();
        assert_eq!(error.code(), "EL-COMP-607", "folder {folder}: {error}");
        assert!(
            format!("{error:?}").contains("ChecksumMismatch"),
            "folder {folder}: {error:?}"
        );
        assert!(
            matches!(fixture.state(), LibraryState::Damaged { .. }),
            "folder {folder}: {:?}",
            fixture.state()
        );
        unblock();
        assert!(
            matches!(fixture.state(), LibraryState::Damaged { .. }),
            "folder {folder}: the damage vanished when the record could be written again"
        );
        assert!(
            fixture.library.row(ID).unwrap().can_load(),
            "folder {folder}"
        );

        let loaded = fixture.load().unwrap();
        assert!(
            !loaded.already_present,
            "folder {folder}: nothing was repaired"
        );
        assert_eq!(fs::read(fixture.file(MAIN)).unwrap(), fixture.main);
        assert!(kept(&fixture, &[person]), "folder {folder}");
        fixture.library.verify(ID).unwrap();
        assert!(
            matches!(fixture.state(), LibraryState::Present { .. }),
            "folder {folder}"
        );
    }
}

/// A damage of the size that a check found stays when the size is right again but the
/// content is not; only a check that passes, or a repair, cures it.
#[test]
fn a_size_damage_a_check_found_stays_when_only_the_size_is_restored() {
    let fixture = Fixture::new("size-restored");
    fixture.load().unwrap();
    fs::write(fixture.file(MAIN), &fixture.main[..10]).unwrap();
    fixture.library.verify(ID).unwrap_err();
    fs::write(fixture.file(MAIN), fixture.same_size_other()).unwrap();
    assert!(
        matches!(fixture.state(), LibraryState::Damaged { .. }),
        "{:?}",
        fixture.state()
    );
    fixture.library.verify(ID).unwrap_err();
    assert!(matches!(fixture.state(), LibraryState::Damaged { .. }));

    fs::write(fixture.file(MAIN), &fixture.main).unwrap();
    fixture.library.verify(ID).unwrap();
    assert!(matches!(fixture.state(), LibraryState::Present { .. }));
}

/// A listed file without a byte is loaded and checked like any other.
#[test]
fn an_empty_listed_file_loads_and_checks() {
    let scratch = scratch_folder("empty-file");
    let root = scratch.join("library");
    let main = content(1_000, 1);
    let library = open(
        &root,
        &catalog(1, vec![entry(ID, &[(MAIN, &main), ("empty.txt", &[])])]),
    );
    let server = FakeServer::new();
    server.on(&file_url(MAIN), vec![Reply::File(main.clone())]);
    server.on(&file_url("empty.txt"), vec![Reply::File(Vec::new())]);
    load_with(&library, &server).unwrap();
    let files = root.join("installed").join(ID).join("files");
    assert_eq!(fs::read(files.join("empty.txt")).unwrap(), b"");
    assert_eq!(fs::read(files.join(MAIN)).unwrap(), main);
    library.verify(ID).unwrap();
    assert!(matches!(
        library.row(ID).unwrap().state,
        LibraryState::Present { .. }
    ));
    drop(library);
    let _ = fs::remove_dir_all(&scratch);
}

/// A root that cannot be made is named neutrally: the last part of its path is often the
/// name of the person.
#[test]
fn a_root_that_cannot_be_made_is_not_named_in_the_message() {
    let scratch = scratch_folder("root-name");
    let root = scratch.join("Beispielnutzer");
    fs::write(&root, b"a file where the root goes").unwrap();
    let catalog = read_catalog(&catalog(1, vec![entry(ID, &[(MAIN, b"x")])]));
    let Err(error) = Library::open(&root, catalog, library_limits()) else {
        panic!("a file is no root");
    };
    let message = error.to_string();
    assert!(!message.contains("Beispielnutzer"), "{message}");
    assert!(!message.contains(&*scratch.to_string_lossy()), "{message}");
    assert!(message.contains("\".\""), "{message}");
    let _ = fs::remove_dir_all(&scratch);
}

/// An update whose new file would go where the person keeps a file of their own is not
/// offered; loading anyway stops before it asks the source. Once the file is moved away,
/// the update is offered and works.
#[test]
fn an_update_is_not_offered_over_a_file_of_the_person_at_a_new_path() {
    let fixture = Fixture::new("update-foreign");
    fixture.load().unwrap();
    let mine = b"the list of the person".to_vec();
    fs::write(fixture.file("extra.txt"), &mine).unwrap();
    let extra = content(700, 13);
    let updated = open(
        &fixture.root,
        &catalog(
            2,
            vec![entry(
                ID,
                &[
                    (MAIN, &fixture.main),
                    (NESTED, &fixture.nested),
                    ("extra.txt", &extra),
                ],
            )],
        ),
    );
    fixture
        .server
        .on(&file_url("extra.txt"), vec![Reply::File(extra.clone())]);

    let row = updated.row(ID).unwrap();
    assert!(
        matches!(row.state, LibraryState::UpdateAvailable { .. }),
        "{:?}",
        row.state
    );
    assert!(
        !row.can_load(),
        "an update over a file of the person is offered"
    );
    let before = files_below(&fixture.installed());
    let requests = fixture.server.requests().len();
    let error = load_with(&updated, &fixture.server).unwrap_err();
    assert_eq!(error.code(), "EL-COMP-312", "{error}");
    assert_eq!(
        fixture.server.requests().len(),
        requests,
        "the source was asked"
    );
    assert_eq!(files_below(&fixture.installed()), before);

    fs::rename(
        fixture.file("extra.txt"),
        fixture.root.join("moved-away.txt"),
    )
    .unwrap();
    assert!(updated.row(ID).unwrap().can_load());
    load_with(&updated, &fixture.server).unwrap();
    assert_eq!(fs::read(fixture.file("extra.txt")).unwrap(), extra);
    assert_eq!(fs::read(fixture.root.join("moved-away.txt")).unwrap(), mine);
    updated.verify(ID).unwrap();
}

/// A change of the same size that no check found yet is found while the update puts the
/// new files in place: that update stops with every file as it was and notes the change;
/// the next one keeps the changed file aside and succeeds.
#[test]
fn an_update_over_an_unseen_change_stops_once_then_keeps_the_change_aside() {
    let fixture = Fixture::new("update-unseen");
    fixture.load().unwrap();
    let person = fixture.same_size_other();
    fs::write(fixture.file(MAIN), &person).unwrap();
    let main_2 = content(5_200, 17);
    let updated = open(
        &fixture.root,
        &catalog(
            2,
            vec![entry(ID, &[(MAIN, &main_2), (NESTED, &fixture.nested)])],
        ),
    );
    let server = FakeServer::new();
    server.on(&file_url(MAIN), vec![Reply::File(main_2.clone())]);
    server.on(&file_url(NESTED), vec![Reply::File(fixture.nested.clone())]);

    assert!(updated.row(ID).unwrap().can_load());
    let error = load_with(&updated, &server).unwrap_err();
    assert_eq!(error.code(), "EL-COMP-312", "{error}");
    assert_eq!(fs::read(fixture.file(MAIN)).unwrap(), person);
    let row = updated.row(ID).unwrap();
    assert!(
        matches!(row.state, LibraryState::Damaged { .. }),
        "the change the update found is not shown: {:?}",
        row.state
    );
    assert!(row.can_load());

    load_with(&updated, &server).unwrap();
    assert_eq!(fs::read(fixture.file(MAIN)).unwrap(), main_2);
    assert!(kept(&fixture, &[person]));
    updated.verify(ID).unwrap();
}
