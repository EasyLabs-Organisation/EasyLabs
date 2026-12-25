//! Two managers of the same root, in one process or in two, do not harm each other: an
//! entry is changed by one at a time, an older catalog never rolls back what a newer one
//! did, and an entry another one relies on cannot go.

mod common;

use common::{Published, catalog, computer, entry, limits, open, scratch_folder};
use easylabs_components::{
    CancelSignal, Catalog, CatalogUpdate, Checked, Components, EntryState, InstallError,
    InstallOptions, Installed, Progress, UpdateError,
};
use std::{
    fs,
    path::Path,
    process::{Command, Stdio},
    time::{Duration, Instant},
};

fn options() -> InstallOptions {
    InstallOptions {
        profile: computer(),
        allow_unsuitable: false,
    }
}

fn install_with(
    components: &Components,
    published: &Published,
    id: &str,
    progress: &mut dyn FnMut(&Progress),
) -> Result<Installed, InstallError> {
    components.install(
        &components.offer(id).unwrap(),
        &published.source(),
        &options(),
        progress,
        &CancelSignal::new(),
    )
}

fn install(
    components: &Components,
    published: &Published,
    id: &str,
) -> Result<Installed, InstallError> {
    install_with(components, published, id, &mut |_| {})
}

fn version(components: &Components, id: &str) -> EntryState {
    components.status(id, &computer()).unwrap().state
}

#[test]
fn a_second_manager_cannot_change_an_entry_while_the_first_installs_it() {
    let folder = scratch_folder("two-managers");
    let published = Published::new(folder.join("source"));
    let first = catalog(1, vec![entry("model", "1", &[("m", b"m1")], &[])]);
    let second = catalog(2, vec![entry("model", "2", &[("m", b"m2")], &[])]);
    published.set_catalog(&first);
    published.put("model", "1", "m", b"m1");
    published.put("model", "2", "m", b"m2");
    let root = folder.join("store");
    let older = open(&root, &first);
    let newer = open(&root, &first);
    let shown_before = older.offer("model").unwrap();

    // The older manager installs version 1; meanwhile the newer one takes catalog 2 and
    // tries to install and remove the entry.
    let mut inner = None;
    let outer = install_with(&older, &published, "model", &mut |_| {
        if inner.is_none() {
            published.set_catalog(&second);
            inner = Some((
                newer.check_for_updates(&published.source()),
                install(&newer, &published, "model"),
                newer.remove("model").map(|_| ()),
                newer.leftovers().unwrap(),
            ));
        }
    })
    .unwrap();
    let (inner_update, inner_install, inner_remove, leftovers) = inner.unwrap();
    assert_eq!(
        inner_update.unwrap(),
        CatalogUpdate::Updated { from: 1, to: 2 }
    );
    assert_eq!(inner_install.unwrap_err().code(), "EL-COMP-305");
    assert_eq!(inner_remove.unwrap_err().code(), "EL-COMP-404");
    assert!(leftovers.is_empty(), "{leftovers:?}");
    assert_eq!(outer.version, "1");

    // Version 2 from the newer catalog, then an offer of version 1 the older manager
    // showed before is not installed: it is not what the stored catalog lists.
    let report = install(&newer, &published, "model").unwrap();
    assert_eq!(report.replaced.as_deref(), Some("1"));
    let refused = older
        .install(
            &shown_before,
            &published.source(),
            &options(),
            &mut |_| {},
            &CancelSignal::new(),
        )
        .unwrap_err();
    assert_eq!(refused.code(), "EL-COMP-315");
    assert_eq!(older.offer("model").unwrap().entry.version, "2");

    // A manager that cannot read the stored catalog uses the one that ships, revision 1;
    // it must not go back to version 1 either.
    fs::write(newer.layout().catalog_file(), b"not a catalog").unwrap();
    let fallback = open(&root, &first);
    assert_eq!(fallback.catalog().revision(), 1);
    let error = install(&fallback, &published, "model").unwrap_err();
    assert_eq!(
        error,
        InstallError::OlderCatalog {
            id: "model".to_owned(),
            installed_from: 2,
            current: 1
        }
    );
    assert_eq!(
        version(&newer, "model"),
        EntryState::Installed {
            version: "2".to_owned(),
            checked: Checked::Unchanged
        }
    );
    fs::remove_dir_all(folder).unwrap();
}

#[test]
fn an_older_manager_never_stores_an_older_catalog_over_a_newer_one() {
    let folder = scratch_folder("two-catalogs");
    let published = Published::new(folder.join("source"));
    let doc = |revision| catalog(revision, vec![entry("model", "1", &[("m", b"m")], &[])]);
    let root = folder.join("store");
    let older = open(&root, &doc(1));
    let newer = open(&root, &doc(1));
    published.set_catalog(&doc(3));
    newer.check_for_updates(&published.source()).unwrap();
    published.set_catalog(&doc(2));
    let error = older.check_for_updates(&published.source()).unwrap_err();
    assert_eq!(
        error,
        UpdateError::Older {
            current: 3,
            offered: 2
        }
    );
    assert_eq!(older.catalog().revision(), 3);
    assert_eq!(open(&root, &doc(1)).catalog().revision(), 3);
    fs::remove_dir_all(folder).unwrap();
}

#[test]
fn a_dependency_cannot_be_removed_or_replaced_while_an_entry_that_needs_it_installs() {
    let folder = scratch_folder("dependency-held");
    let published = Published::new(folder.join("source"));
    let document = catalog(
        1,
        vec![
            entry("runtime", "1", &[("bin", b"r")], &[]),
            entry("model", "1", &[("m", b"m")], &["runtime"]),
        ],
    );
    published.put("runtime", "1", "bin", b"r");
    published.put("model", "1", "m", b"m");
    let components = open(&folder.join("store"), &document);
    install(&components, &published, "runtime").unwrap();
    let mut tried = None;
    install_with(&components, &published, "model", &mut |_| {
        if tried.is_none() {
            tried = Some((
                components.remove("runtime").map(|_| ()),
                install(&components, &published, "runtime").map(|_| ()),
            ));
        }
    })
    .unwrap();
    let (removed, replaced) = tried.unwrap();
    assert_eq!(removed.unwrap_err().code(), "EL-COMP-404");
    assert_eq!(replaced.unwrap_err().code(), "EL-COMP-305");
    components.verify("runtime").unwrap();
    components.verify("model").unwrap();
    assert!(
        components
            .status("model", &computer())
            .unwrap()
            .fit
            .is_suitable()
    );
    fs::remove_dir_all(folder).unwrap();
}

/// The names of the folders and signal files the two processes share.
const ROOT: &str = "EASYLABS_COMPONENTS_TEST_ROOT";
const SOURCE: &str = "EASYLABS_COMPONENTS_TEST_SOURCE";
const SIGNALS: &str = "EASYLABS_COMPONENTS_TEST_SIGNALS";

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

/// The second process: installs `model` and holds in the middle until it is released.
#[test]
#[ignore = "the second process of another_process_installing_an_entry_keeps_it_from_this_one"]
fn second_process() {
    let (Ok(root), Ok(source), Ok(signals)) = (
        std::env::var(ROOT),
        std::env::var(SOURCE),
        std::env::var(SIGNALS),
    ) else {
        return;
    };
    let signals = Path::new(&signals).to_path_buf();
    let published = Published::new(source.into());
    let built_in = fs::read(published.source().catalog_path()).unwrap();
    let catalog = Catalog::from_json(&built_in, &limits()).unwrap();
    let components = Components::open(root, catalog, limits()).unwrap();
    let mut held = false;
    let result = install_with(&components, &published, "model", &mut |_| {
        if !held {
            held = true;
            fs::write(signals.join("holding"), b"").unwrap();
            assert!(wait_for(&signals.join("release"), Duration::from_secs(120)));
        }
    });
    fs::write(signals.join("done"), format!("{result:?}")).unwrap();
}

#[test]
fn another_process_installing_an_entry_keeps_it_from_this_one() {
    let folder = scratch_folder("two-processes");
    let published = Published::new(folder.join("source"));
    let document = catalog(1, vec![entry("model", "1", &[("m", b"m")], &[])]);
    published.set_catalog(&document);
    published.put("model", "1", "m", b"m");
    let root = folder.join("store");
    let signals = folder.join("signals");
    fs::create_dir_all(&signals).unwrap();
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args(["second_process", "--exact", "--ignored", "--test-threads=1"])
        .env(ROOT, &root)
        .env(SOURCE, &published.folder)
        .env(SIGNALS, &signals)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    if !wait_for(&signals.join("holding"), Duration::from_secs(120)) {
        let _ = child.kill();
        panic!("the second process did not start its install");
    }
    let here = open(&root, &document);
    let busy_install = install(&here, &published, "model");
    let busy_remove = here.remove("model");
    let leftovers = here.leftovers().unwrap();
    let cleaned = here.clean_up().unwrap();
    fs::write(signals.join("release"), b"").unwrap();
    let status = child.wait().unwrap();
    assert!(status.success());
    assert_eq!(busy_install.unwrap_err().code(), "EL-COMP-305");
    assert_eq!(busy_remove.unwrap_err().code(), "EL-COMP-404");
    assert!(leftovers.is_empty(), "{leftovers:?}");
    assert!(cleaned.removed.is_empty(), "{cleaned:?}");
    let done = fs::read_to_string(signals.join("done")).unwrap();
    assert!(done.starts_with("Ok("), "{done}");
    assert_eq!(
        version(&here, "model"),
        EntryState::Installed {
            version: "1".to_owned(),
            checked: Checked::Unchanged
        }
    );
    here.verify("model").unwrap();
    fs::remove_dir_all(folder).unwrap();
}
