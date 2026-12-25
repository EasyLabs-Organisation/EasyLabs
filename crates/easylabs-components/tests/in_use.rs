//! What is in use is neither removed nor replaced: the person learns why, and nothing is
//! left half removed. "In use" is an entry opened with `open_for_use`, in this or in
//! another process; a user that ends, also by a crash, holds nothing any more.

mod common;

use common::{Published, catalog, computer, entry, files_below, open, scratch_folder};
use easylabs_components::{
    CancelSignal, Catalog, Components, EntryState, InUse, InstallError, InstallOptions, Progress,
    RemoveError, VerifyError,
};
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, Instant},
};

fn options() -> InstallOptions {
    InstallOptions {
        profile: computer(),
        allow_unsuitable: false,
    }
}

fn install(components: &Components, published: &Published, id: &str) -> Result<(), InstallError> {
    components
        .install(
            &components.offer(id)?,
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

/// A source with `runtime` and `model` (which needs `runtime`), both installed.
fn setup(test: &str) -> (PathBuf, Published, Components) {
    let folder = scratch_folder(test);
    let published = Published::new(folder.join("source"));
    let document = catalog(
        1,
        vec![
            entry("runtime", "1", &[("r", b"r1")], &[]),
            entry(
                "model",
                "1",
                &[("m", b"m1"), ("sub/c", b"c1")],
                &["runtime"],
            ),
        ],
    );
    published.set_catalog(&document);
    published.put("runtime", "1", "r", b"r1");
    published.put("model", "1", "m", b"m1");
    published.put("model", "1", "sub/c", b"c1");
    let components = open(&folder.join("store"), &document);
    install(&components, &published, "runtime").unwrap();
    install(&components, &published, "model").unwrap();
    (folder, published, components)
}

/// Offers version 2 of both entries at the source and takes the catalog.
fn offer_version_two(published: &Published, components: &Components) {
    published.set_catalog(&catalog(
        2,
        vec![
            entry("runtime", "2", &[("r", b"r2")], &[]),
            entry("model", "2", &[("m", b"m2")], &["runtime"]),
        ],
    ));
    published.put("runtime", "2", "r", b"r2");
    published.put("model", "2", "m", b"m2");
    components.check_for_updates(&published.source()).unwrap();
}

#[test]
fn an_entry_in_use_is_not_removed_and_the_person_is_told_why() {
    let (folder, _published, components) = setup("use-remove");
    let entry_folder = components.layout().entry_folder("model").unwrap();
    let before = files_below(&entry_folder);
    let in_use = components.open_for_use("model").unwrap();
    assert_eq!(in_use.entries(), ["model", "runtime"]);
    assert_eq!(in_use.verified().files, 2);
    assert_eq!(fs::read(in_use.files_folder().join("m")).unwrap(), b"m1");

    let error = components.remove("model").unwrap_err();
    assert_eq!(
        error,
        RemoveError::InUse {
            id: "model".to_owned()
        }
    );
    assert_eq!(error.code(), "EL-COMP-408");
    assert!(error.to_string().contains("in use"), "{error}");
    // Nothing half removed: every file and the receipt are still there.
    assert_eq!(files_below(&entry_folder), before);
    assert!(matches!(
        state(&components, "model"),
        EntryState::Installed { .. }
    ));

    drop(in_use);
    let removal = components.remove("model").unwrap();
    assert_eq!(removal.removed_files, 2);
    assert!(!entry_folder.exists());
    fs::remove_dir_all(folder).unwrap();
}

#[test]
fn an_entry_is_opened_by_the_folder_of_its_files() {
    let (folder, _published, components) = setup("use-folder");
    let files = components.files_folder("model").unwrap();
    let in_use = InUse::of_folder(&files, common::limits()).unwrap();
    assert_eq!((in_use.id(), in_use.version()), ("model", "1"));
    assert_eq!(in_use.source(), Some("https://placeholder.invalid/test"));
    assert_eq!(in_use.entries(), ["model", "runtime"]);
    let listed: Vec<_> = in_use
        .files()
        .iter()
        .map(|file| (file.path.as_str(), file.bytes, file.sha256.clone()))
        .collect();
    assert_eq!(
        listed,
        [
            ("m", 2, common::sha256_hex(b"m1")),
            ("sub/c", 2, common::sha256_hex(b"c1")),
        ]
    );
    // It is held like one opened by its id.
    assert!(matches!(
        components.remove("model"),
        Err(RemoveError::InUse { .. })
    ));
    drop(in_use);

    // Any other folder holds no entry, and nothing is made in it.
    let other = folder.join("other/installed/model/files");
    fs::create_dir_all(&other).unwrap();
    for wrong in [
        files.parent().unwrap().to_owned(),
        files.join("sub"),
        folder.join("store/elsewhere/model/files"),
        PathBuf::from("files"),
    ] {
        let error = InUse::of_folder(&wrong, common::limits()).unwrap_err();
        assert!(
            matches!(error, VerifyError::NotInstalled { .. }),
            "{}: {error}",
            wrong.display()
        );
    }
    assert!(InUse::of_folder(&other, common::limits()).is_err());
    assert!(files_below(&folder.join("other")).is_empty());
    // A changed file is found before the entry is handed out.
    fs::write(files.join("m"), b"m2").unwrap();
    let error = InUse::of_folder(&files, common::limits()).unwrap_err();
    assert_eq!(error.code(), "EL-COMP-603", "{error}");
    fs::remove_dir_all(folder).unwrap();
}

#[test]
fn an_entry_in_use_is_not_updated_or_repaired_and_keeps_its_files() {
    let (folder, published, components) = setup("use-replace");
    let in_use = components.open_for_use("model").unwrap();
    // A repair of the same version.
    let error = install(&components, &published, "model").unwrap_err();
    assert_eq!(
        error,
        InstallError::InUse {
            id: "model".to_owned()
        }
    );
    assert_eq!(error.code(), "EL-COMP-317");
    // An update.
    offer_version_two(&published, &components);
    assert_eq!(
        install(&components, &published, "model")
            .unwrap_err()
            .code(),
        "EL-COMP-317"
    );
    assert_eq!(fs::read(in_use.files_folder().join("m")).unwrap(), b"m1");
    assert_eq!(
        state(&components, "model"),
        EntryState::UpdateAvailable {
            installed: "1".to_owned(),
            offered: "2".to_owned()
        }
    );
    assert!(components.leftovers().unwrap().is_empty());
    drop(in_use);
    install(&components, &published, "runtime").unwrap();
    install(&components, &published, "model").unwrap();
    fs::remove_dir_all(folder).unwrap();
}

#[test]
fn what_an_entry_in_use_depends_on_is_held_too() {
    let (folder, published, components) = setup("use-dependency");
    let in_use = components.open_for_use("model").unwrap();
    offer_version_two(&published, &components);
    let error = install(&components, &published, "runtime").unwrap_err();
    assert_eq!(
        error,
        InstallError::InUse {
            id: "runtime".to_owned()
        }
    );
    let runtime = components.files_folder("runtime").unwrap();
    assert_eq!(fs::read(runtime.join("r")).unwrap(), b"r1");
    drop(in_use);
    install(&components, &published, "runtime").unwrap();
    assert_eq!(fs::read(runtime.join("r")).unwrap(), b"r2");
    fs::remove_dir_all(folder).unwrap();
}

#[test]
fn a_clean_up_leaves_an_entry_in_use_alone_and_still_clears_its_leftovers() {
    let (folder, _published, components) = setup("use-clean-up");
    let in_use = components.open_for_use("model").unwrap();
    let leftover = components.layout().staging().join("model.99999.0");
    fs::create_dir_all(leftover.join("files")).unwrap();
    fs::write(leftover.join("files").join("m"), b"m").unwrap();
    let cleaned = components.clean_up().unwrap();
    assert_eq!(cleaned.removed, ["staging/model.99999.0"]);
    assert_eq!(fs::read(in_use.files_folder().join("m")).unwrap(), b"m1");
    assert!(matches!(
        state(&components, "model"),
        EntryState::Installed { .. }
    ));
    drop(in_use);
    fs::remove_dir_all(folder).unwrap();
}

#[test]
fn a_second_manager_and_a_second_user_see_the_same_holds() {
    let (folder, _published, components) = setup("use-second-manager");
    let second = open(
        components.layout().root(),
        &catalog(
            1,
            vec![
                entry("runtime", "1", &[("r", b"r1")], &[]),
                entry(
                    "model",
                    "1",
                    &[("m", b"m1"), ("sub/c", b"c1")],
                    &["runtime"],
                ),
            ],
        ),
    );
    let first_use = components.open_for_use("model").unwrap();
    // Two users at once are fine.
    let second_use = second.open_for_use("model").unwrap();
    assert_eq!(second.remove("model").unwrap_err().code(), "EL-COMP-408");
    drop(first_use);
    assert_eq!(second.remove("model").unwrap_err().code(), "EL-COMP-408");
    drop(second_use);
    second.remove("model").unwrap();
    fs::remove_dir_all(folder).unwrap();
}

#[test]
fn an_entry_that_is_being_changed_cannot_be_opened_for_use() {
    let (folder, published, components) = setup("use-while-changing");
    offer_version_two(&published, &components);
    let second = open(components.layout().root(), &catalog(1, Vec::new()));
    let mut tried = None;
    components
        .install(
            &components.offer("runtime").unwrap(),
            &published.source(),
            &options(),
            &mut |_: &Progress| {
                if tried.is_none() {
                    tried = Some(second.open_for_use("runtime").map(|_| ()));
                }
            },
            &CancelSignal::new(),
        )
        .unwrap();
    let error = tried.unwrap().unwrap_err();
    assert_eq!(error.code(), "EL-COMP-606");
    assert!(error.to_string().contains("being"), "{error}");
    fs::remove_dir_all(folder).unwrap();
}

/// The names of the folders and signal files the two processes share.
const ROOT: &str = "EASYLABS_COMPONENTS_USE_ROOT";
const CATALOG: &str = "EASYLABS_COMPONENTS_USE_CATALOG";
const SIGNALS: &str = "EASYLABS_COMPONENTS_USE_SIGNALS";

fn wait_for(path: &Path, limit: Duration) -> bool {
    let start = Instant::now();
    while !path.exists() {
        if start.elapsed() > limit {
            return false;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    true
}

/// The second process, a worker that uses `model` until it is stopped.
#[test]
#[ignore = "the second process of a_worker_in_another_process_holds_an_entry_until_it_ends"]
fn worker_process() {
    let (Ok(root), Ok(document), Ok(signals)) = (
        std::env::var(ROOT),
        std::env::var(CATALOG),
        std::env::var(SIGNALS),
    ) else {
        return;
    };
    let signals = PathBuf::from(signals);
    let built_in = Catalog::from_json(&fs::read(document).unwrap(), &common::limits()).unwrap();
    let components = Components::open(root, built_in, common::limits()).unwrap();
    let in_use = components.open_for_use("model").unwrap();
    fs::write(signals.join("using"), b"").unwrap();
    // Uses the files until the first process ends it; it never lets go by itself.
    assert!(!wait_for(&signals.join("never"), Duration::from_secs(120)));
    drop(in_use);
}

#[test]
fn a_worker_in_another_process_holds_an_entry_until_it_ends_also_by_a_crash() {
    let (folder, published, components) = setup("use-two-processes");
    let document = folder.join("catalog.json");
    fs::copy(published.source().catalog_path(), &document).unwrap();
    let signals = folder.join("signals");
    fs::create_dir_all(&signals).unwrap();
    let mut worker = Command::new(std::env::current_exe().unwrap())
        .args(["worker_process", "--exact", "--ignored", "--test-threads=1"])
        .env(ROOT, components.layout().root())
        .env(CATALOG, &document)
        .env(SIGNALS, &signals)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    if !wait_for(&signals.join("using"), Duration::from_secs(120)) {
        let _ = worker.kill();
        panic!("the worker did not start to use the entry");
    }
    let refused = components.remove("model");
    let refused_dependency = install(&components, &published, "runtime");
    // The worker dies without letting go, as a crash would end it.
    worker.kill().unwrap();
    worker.wait().unwrap();
    assert_eq!(refused.unwrap_err().code(), "EL-COMP-408");
    assert_eq!(refused_dependency.unwrap_err().code(), "EL-COMP-317");
    // Nothing stays held after the end of the worker.
    let removal = components.remove("model").unwrap();
    assert_eq!(removal.removed_files, 2);
    components.remove("runtime").unwrap();
    fs::remove_dir_all(folder).unwrap();
}
