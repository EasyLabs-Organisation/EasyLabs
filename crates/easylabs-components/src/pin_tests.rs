//! A folder swapped for a junction between the check of a file and its deletion leads
//! nothing outside the folder of the components: while a step works on a file, the folders
//! on its way can be neither renamed nor replaced.

use crate::{
    Arch, CancelSignal, Catalog, CatalogLimits, Components, HardwareProfile, InstallOptions,
    LocalFolderSource, Os, owned::BETWEEN_CHECK_AND_DELETE,
};
use sha2::{Digest, Sha256};
use std::{
    cell::RefCell,
    fs,
    path::{Path, PathBuf},
    rc::Rc,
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

fn scratch(test: &str) -> PathBuf {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let folder = std::env::temp_dir().join(format!(
        "easylabs-components-pin-{test}-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = fs::remove_dir_all(&folder);
    fs::create_dir_all(&folder).expect("scratch folder");
    folder
}

/// A junction (Windows) or a symbolic link (elsewhere) at `link` to the folder `target`,
/// judged by its result. A link that cannot be made stops the test instead of counting as a
/// swap that did not happen.
fn folder_link(link: &Path, target: &Path) -> bool {
    easylabs_ir::test_links::link_folder(link, target);
    true
}

const FILES: [(&str, &[u8]); 2] = [("m", b"m1"), ("sub/c", b"c1")];

/// The components in `dir/above/store` with `model` installed.
fn installed(dir: &Path) -> Components {
    let source = dir.join("source");
    let specs: Vec<serde_json::Value> = FILES
        .iter()
        .map(|(path, bytes)| {
            serde_json::json!({
                "path": path, "bytes": bytes.len(),
                "sha256": format!("{:x}", Sha256::digest(bytes)),
            })
        })
        .collect();
    let catalog = serde_json::json!({"schema_version": 1, "revision": 1, "entries": [{
        "id": "model", "category": "models",
        "title": {"en": "Model", "de": "Modell"}, "purpose": {"en": "Tests.", "de": "Tests."},
        "version": "1", "license": "MIT", "source": "https://placeholder.invalid/m",
        "availability": "published", "files": specs,
        "requirements": {"os": [], "arch": [], "gpu_vendor": [], "min_memory_mib": 0},
        "depends_on": []
    }]});
    let bytes = serde_json::to_vec(&catalog).expect("catalog");
    fs::create_dir_all(&source).expect("source");
    fs::write(source.join("catalog.json"), &bytes).expect("catalog file");
    for (path, data) in FILES {
        let mut target = source.join("files").join("model").join("1");
        target.extend(path.split('/'));
        fs::create_dir_all(target.parent().expect("parent")).expect("folders");
        fs::write(target, data).expect("file");
    }
    let root = dir.join("above").join("store");
    fs::create_dir_all(&root).expect("root");
    let components = Components::open(
        &root,
        Catalog::from_json(&bytes, &limits()).expect("catalog"),
        limits(),
    )
    .expect("open");
    let profile = HardwareProfile {
        os: Os::Windows,
        arch: Arch::X86_64,
        gpu_vendors: Vec::new(),
        memory_mib: 1024,
        gpu_memory_mib: None,
        free_disk_mib: None,
    };
    components
        .install(
            &components.offer("model").expect("offer"),
            &LocalFolderSource::new(&source),
            &InstallOptions {
                profile,
                allow_unsuitable: false,
            },
            &mut |_| {},
            &CancelSignal::new(),
        )
        .expect("install");
    components
}

/// Runs `step` with `swap` called once between the check of a file and its deletion, and
/// returns whether the swap succeeded. `swap` gives `None` for a file it lets pass.
fn with_swap(swap: impl FnMut(&Path) -> Option<bool> + 'static, step: impl FnOnce()) -> bool {
    let swapped = Rc::new(RefCell::new(None));
    let seen = Rc::clone(&swapped);
    let mut swap = swap;
    BETWEEN_CHECK_AND_DELETE.with(|hook| {
        *hook.borrow_mut() = Some(Box::new(move |path: &Path| {
            if seen.borrow().is_none() {
                *seen.borrow_mut() = swap(path);
            }
        }));
    });
    step();
    BETWEEN_CHECK_AND_DELETE.with(|hook| *hook.borrow_mut() = None);
    let result = *swapped.borrow();
    result.unwrap_or(false)
}

#[test]
fn a_folder_of_an_entry_swapped_for_a_junction_while_a_file_is_deleted_leads_nowhere() {
    let dir = scratch("entry-swap");
    let components = installed(&dir);
    let outside = dir.join("outside");
    fs::create_dir_all(&outside).expect("outside");
    // The same bytes as the file of the entry, so that a check through the junction passes.
    fs::write(outside.join("c"), b"c1").expect("outside file");
    let sub = components
        .files_folder("model")
        .expect("folder")
        .join("sub");
    let target = outside.clone();
    let swapped = with_swap(
        move |path| {
            if path.file_name().is_none_or(|name| name != "c") {
                return None;
            }
            let away = sub.with_file_name("sub-away");
            Some(fs::rename(&sub, &away).is_ok() && folder_link(&sub, &target))
        },
        || {
            let _ = components.remove("model");
        },
    );
    assert_eq!(
        fs::read(outside.join("c")).ok().as_deref(),
        Some(&b"c1"[..]),
        "a file outside was deleted (swap succeeded: {swapped})"
    );
    #[cfg(windows)]
    assert!(
        !swapped,
        "the folder on the way was renamed while it was used"
    );
    drop(components);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_folder_above_the_store_swapped_for_a_junction_while_a_file_is_deleted_leads_nowhere() {
    let dir = scratch("above-swap");
    let components = installed(&dir);
    let above = dir.join("above");
    let elsewhere = dir.join("elsewhere");
    // A copy of the store, with the same files.
    let files = elsewhere
        .join("store")
        .join("installed")
        .join("model")
        .join("files");
    fs::create_dir_all(files.join("sub")).expect("copy");
    fs::write(files.join("m"), b"m1").expect("copy");
    fs::write(files.join("sub").join("c"), b"c1").expect("copy");
    let moved = dir.join("above-moved");
    let target = elsewhere.clone();
    let swapped = with_swap(
        move |_| Some(fs::rename(&above, &moved).is_ok() && folder_link(&above, &target)),
        || {
            let _ = components.remove("model");
        },
    );
    assert_eq!(fs::read(files.join("m")).ok().as_deref(), Some(&b"m1"[..]));
    assert_eq!(
        fs::read(files.join("sub").join("c")).ok().as_deref(),
        Some(&b"c1"[..]),
        "a file outside was deleted (swap succeeded: {swapped})"
    );
    #[cfg(windows)]
    assert!(
        !swapped,
        "a folder above the store was renamed while it was used"
    );
    drop(components);
    let _ = fs::remove_dir_all(&dir);
}
