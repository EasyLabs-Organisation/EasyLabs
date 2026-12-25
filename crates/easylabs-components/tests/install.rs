//! Installing, updating and removing entries from a local folder, end to end.

mod common;

use common::{Published, catalog, computer, entry, files_below, open, scratch_folder};
use easylabs_components::{
    CancelSignal, CatalogUpdate, Checked, EntryState, InstallError, InstallOptions, Progress,
    RemoveError,
};
use std::fs;

fn options() -> InstallOptions {
    InstallOptions {
        profile: computer(),
        allow_unsuitable: false,
    }
}

fn no_progress() -> impl FnMut(&Progress) {
    |_: &Progress| {}
}

#[test]
fn install_state_update_and_remove_end_to_end() {
    let folder = scratch_folder("end-to-end");
    let published = Published::new(folder.join("source"));
    let root = folder.join("components");
    let big = vec![7_u8; 200_000];
    let v1 = catalog(
        1,
        vec![entry(
            "models.tiny",
            "1.0.0",
            &[
                ("model.bin", &big),
                ("config/model.json", b"{}"),
                ("old.txt", b"old"),
            ],
            &[],
        )],
    );
    published.set_catalog(&v1);
    published.put("models.tiny", "1.0.0", "model.bin", &big);
    published.put("models.tiny", "1.0.0", "config/model.json", b"{}");
    published.put("models.tiny", "1.0.0", "old.txt", b"old");
    let components = open(&root, &v1);
    fs::write(root.join("notes-of-the-user.txt"), b"keep me").unwrap();

    let status = components.status("models.tiny", &computer()).unwrap();
    assert_eq!(status.state, EntryState::NotInstalled);
    assert!(status.fit.is_suitable());

    // Install, watching the progress and the state while it loads.
    let mut seen: Vec<Progress> = Vec::new();
    let mut loading_seen = false;
    let report = components
        .install(
            &components.offer("models.tiny").unwrap(),
            &published.source(),
            &options(),
            &mut |progress: &Progress| {
                if let Some(status) = components.status("models.tiny", &computer()) {
                    loading_seen |= matches!(status.state, EntryState::Loading { .. });
                }
                seen.push(progress.clone());
            },
            &CancelSignal::new(),
        )
        .unwrap();
    assert!(loading_seen);
    assert_eq!(report.version, "1.0.0");
    assert_eq!(report.bytes, 200_000 + 2 + 3);
    assert_eq!(report.replaced, None);
    let last = seen.last().unwrap();
    assert_eq!((last.bytes_done, last.bytes_total), (200_005, 200_005));
    assert_eq!(last.file_count, 3);
    assert!(
        seen.windows(2)
            .all(|pair| pair[0].bytes_done <= pair[1].bytes_done)
    );

    assert_eq!(
        components.status("models.tiny", &computer()).unwrap().state,
        EntryState::Installed {
            version: "1.0.0".to_owned(),
            checked: Checked::Unchanged
        }
    );
    let files = components.files_folder("models.tiny").unwrap();
    assert_eq!(fs::read(files.join("model.bin")).unwrap(), big);
    assert_eq!(
        files_below(&files),
        ["config/model.json", "model.bin", "old.txt"]
    );
    let verified = components.verify("models.tiny").unwrap();
    assert_eq!((verified.files, verified.bytes), (3, 200_005));
    assert!(files_below(&components.layout().staging()).is_empty());

    // A newer catalog offers version 1.1.0, without `old.txt`.
    let v2 = catalog(
        2,
        vec![entry(
            "models.tiny",
            "1.1.0",
            &[
                ("model.bin", b"new weights"),
                ("config/model.json", b"{\"v\":2}"),
            ],
            &[],
        )],
    );
    published.set_catalog(&v2);
    published.put("models.tiny", "1.1.0", "model.bin", b"new weights");
    published.put("models.tiny", "1.1.0", "config/model.json", b"{\"v\":2}");
    assert_eq!(
        components.check_for_updates(&published.source()).unwrap(),
        CatalogUpdate::Updated { from: 1, to: 2 }
    );
    assert_eq!(components.catalog().revision(), 2);
    assert_eq!(
        components.status("models.tiny", &computer()).unwrap().state,
        EntryState::UpdateAvailable {
            installed: "1.0.0".to_owned(),
            offered: "1.1.0".to_owned()
        }
    );
    let report = components
        .install(
            &components.offer("models.tiny").unwrap(),
            &published.source(),
            &options(),
            &mut no_progress(),
            &CancelSignal::new(),
        )
        .unwrap();
    assert_eq!(report.replaced.as_deref(), Some("1.0.0"));
    assert_eq!(
        components.status("models.tiny", &computer()).unwrap().state,
        EntryState::Installed {
            version: "1.1.0".to_owned(),
            checked: Checked::Unchanged
        }
    );
    assert_eq!(fs::read(files.join("model.bin")).unwrap(), b"new weights");
    assert_eq!(files_below(&files), ["config/model.json", "model.bin"]);
    assert!(files_below(&components.layout().trash()).is_empty());

    // Remove: the entry's files go, nothing else does.
    let removal = components.remove("models.tiny").unwrap();
    assert_eq!(removal.removed_files, 2);
    assert!(removal.kept.is_empty());
    assert_eq!(
        components.status("models.tiny", &computer()).unwrap().state,
        EntryState::NotInstalled
    );
    assert!(
        !components
            .layout()
            .entry_folder("models.tiny")
            .unwrap()
            .exists()
    );
    assert_eq!(
        fs::read(root.join("notes-of-the-user.txt")).unwrap(),
        b"keep me"
    );
    assert_eq!(
        components.remove("models.tiny").unwrap_err(),
        RemoveError::NotInstalled {
            id: "models.tiny".to_owned()
        }
    );
    fs::remove_dir_all(folder).unwrap();
}

#[test]
fn nothing_else_happens_to_an_entry_while_it_loads() {
    let folder = scratch_folder("busy");
    let published = Published::new(folder.join("source"));
    let big = vec![1_u8; 200_000];
    let document = catalog(1, vec![entry("models.tiny", "1", &[("m.bin", &big)], &[])]);
    published.set_catalog(&document);
    published.put("models.tiny", "1", "m.bin", &big);
    let components = open(&folder.join("components"), &document);

    let mut checked = false;
    components
        .install(
            &components.offer("models.tiny").unwrap(),
            &published.source(),
            &options(),
            &mut |progress: &Progress| {
                if checked || progress.bytes_done == 0 {
                    return;
                }
                checked = true;
                let again = components.install(
                    &components.offer("models.tiny").unwrap(),
                    &published.source(),
                    &options(),
                    &mut no_progress(),
                    &CancelSignal::new(),
                );
                assert_eq!(again.unwrap_err().code(), "EL-COMP-305");
                assert_eq!(
                    components.remove("models.tiny").unwrap_err().code(),
                    "EL-COMP-404"
                );
                // The staging folder in use is not a leftover.
                assert!(components.leftovers().unwrap().is_empty());
                assert!(components.clean_up().unwrap().removed.is_empty());
            },
            &CancelSignal::new(),
        )
        .unwrap();
    assert!(checked);
    components.verify("models.tiny").unwrap();
    fs::remove_dir_all(folder).unwrap();
}

#[test]
fn dependencies_are_installed_first_and_removed_last() {
    let folder = scratch_folder("dependencies");
    let published = Published::new(folder.join("source"));
    let document = catalog(
        1,
        vec![
            entry("compute.runtime", "1", &[("runtime.bin", b"rt")], &[]),
            entry(
                "models.base",
                "1",
                &[("base.bin", b"base")],
                &["compute.runtime"],
            ),
            entry(
                "models.tuned",
                "1",
                &[("tuned.bin", b"tuned")],
                &["models.base"],
            ),
        ],
    );
    published.set_catalog(&document);
    published.put("compute.runtime", "1", "runtime.bin", b"rt");
    published.put("models.base", "1", "base.bin", b"base");
    published.put("models.tuned", "1", "tuned.bin", b"tuned");
    let components = open(&folder.join("components"), &document);

    assert_eq!(
        components.install_order("models.tuned").unwrap(),
        ["compute.runtime", "models.base", "models.tuned"]
    );
    let install = |id: &str| {
        components.install(
            &components.offer(id).unwrap(),
            &published.source(),
            &options(),
            &mut no_progress(),
            &CancelSignal::new(),
        )
    };
    let error = install("models.tuned").unwrap_err();
    assert_eq!(error.code(), "EL-COMP-304");
    assert_eq!(
        error,
        InstallError::MissingDependencies {
            id: "models.tuned".to_owned(),
            missing: vec!["compute.runtime".to_owned(), "models.base".to_owned()]
        }
    );
    for id in components.install_order("models.tuned").unwrap() {
        install(&id).unwrap();
    }
    assert!(components.install_order("models.tuned").unwrap().is_empty());

    let error = components.remove("models.base").unwrap_err();
    assert_eq!(error.code(), "EL-COMP-403");
    assert_eq!(
        error.to_string(),
        "\"models.base\" cannot be removed: \"models.tuned\" needs it; remove that first"
    );
    let error = components.remove("compute.runtime").unwrap_err();
    assert_eq!(
        error,
        RemoveError::RequiredBy {
            id: "compute.runtime".to_owned(),
            dependents: vec!["models.base".to_owned()]
        }
    );
    components.remove("models.tuned").unwrap();
    components.remove("models.base").unwrap();
    components.remove("compute.runtime").unwrap();
    fs::remove_dir_all(folder).unwrap();
}

#[test]
fn entries_that_are_not_available_or_do_not_fit_are_not_installed() {
    let folder = scratch_folder("not-offered");
    let published = Published::new(folder.join("source"));
    let mut announced = entry("compute.later", "1", &[], &[]);
    announced["availability"] = serde_json::json!("not_yet_available");
    let mut cuda = entry("compute.cuda", "1", &[("w.bin", b"w")], &[]);
    cuda["requirements"]["gpu_vendor"] = serde_json::json!(["nvidia"]);
    let document = catalog(1, vec![announced, cuda]);
    published.set_catalog(&document);
    published.put("compute.cuda", "1", "w.bin", b"w");
    let components = open(&folder.join("components"), &document);

    assert_eq!(
        components
            .status("compute.later", &computer())
            .unwrap()
            .state,
        EntryState::NotYetAvailable
    );
    let status = components.status("compute.cuda", &computer()).unwrap();
    match &status.state {
        EntryState::NotSuitable { mismatches } => {
            assert_eq!(mismatches[0].to_string(), "needs an NVIDIA graphics card");
        }
        other => panic!("unexpected state {other:?}"),
    }
    let statuses = components.statuses(&computer());
    assert_eq!(statuses.len(), 2);

    let install = |id: &str, options: &InstallOptions| {
        // An id the catalog does not list has no offer.
        let offer = components.offer(id)?;
        components.install(
            &offer,
            &published.source(),
            options,
            &mut no_progress(),
            &CancelSignal::new(),
        )
    };
    assert_eq!(
        install("compute.later", &options()).unwrap_err().code(),
        "EL-COMP-302"
    );
    assert_eq!(
        install("compute.cuda", &options()).unwrap_err().code(),
        "EL-COMP-303"
    );
    assert_eq!(
        install("compute.missing", &options()).unwrap_err().code(),
        "EL-COMP-301"
    );
    // A tester with the hardware elsewhere may install it on purpose.
    let on_purpose = InstallOptions {
        allow_unsuitable: true,
        ..options()
    };
    install("compute.cuda", &on_purpose).unwrap();
    let status = components.status("compute.cuda", &computer()).unwrap();
    assert!(matches!(status.state, EntryState::Installed { .. }));
    assert!(!status.fit.is_suitable());
    fs::remove_dir_all(folder).unwrap();
}

/// A temporary file that cannot be removed is never passed over: the receipt's is removed
/// before the new version takes its place, the journal's is named in the report and
/// removed by the clean-up.
#[test]
fn a_temporary_file_that_cannot_be_removed_is_named_and_cleaned_up() {
    use easylabs_ir::faults::{FileSystem, on_this_thread};
    let folder = scratch_folder("left-over");
    let published = Published::new(folder.join("source"));
    let root = folder.join("components");
    let version = |revision: u64, version: &str, bytes: &[u8]| {
        let document = catalog(
            revision,
            vec![entry("models.tiny", version, &[("model.bin", bytes)], &[])],
        );
        published.set_catalog(&document);
        published.put("models.tiny", version, "model.bin", bytes);
        document
    };
    let v1 = version(1, "1.0.0", b"first");
    let components = open(&root, &v1);
    let held = || FileSystem::keeping_temporary_files("held open");
    let install = |components: &easylabs_components::Components| {
        on_this_thread(held(), || {
            components.install(
                &components.offer("models.tiny").unwrap(),
                &published.source(),
                &options(),
                &mut no_progress(),
                &CancelSignal::new(),
            )
        })
        .unwrap()
    };
    let first = install(&components);
    assert_eq!(first.left_over, None);
    let entry = root.join("installed").join("models.tiny");
    assert_eq!(files_below(&entry), ["files/model.bin", "receipt.json"]);

    version(2, "1.1.0", b"second");
    components.check_for_updates(&published.source()).unwrap();
    let second = install(&components);
    assert_eq!(second.replaced.as_deref(), Some("1.0.0"));
    let left = second
        .left_over
        .expect("the journal's temporary file is named");
    assert!(
        left.shown.starts_with("journal/.models.tiny.json."),
        "{}",
        left.shown
    );
    assert!(left.reason.contains("held open"), "{}", left.reason);
    assert!(root.join(&left.shown).is_file());

    let cleaned = components.clean_up().unwrap();
    assert!(cleaned.removed.contains(&left.shown), "{cleaned:?}");
    assert!(!root.join(&left.shown).exists());
    fs::remove_dir_all(&folder).unwrap();
}
