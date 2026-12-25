//! A new version takes the folder of its entry only if nothing has that name, also when
//! another program takes it at the last moment.

use super::BEFORE_MOVE;
use crate::{
    Arch, CancelSignal, Catalog, CatalogLimits, Components, HardwareProfile, InstallOptions,
    LocalFolderSource, Os,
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

fn options() -> InstallOptions {
    InstallOptions {
        profile: HardwareProfile {
            os: Os::Windows,
            arch: Arch::X86_64,
            gpu_vendors: Vec::new(),
            memory_mib: 1024,
            gpu_memory_mib: None,
            free_disk_mib: Some(1024),
        },
        allow_unsuitable: false,
    }
}

/// A fresh folder, removed when the value is dropped.
struct Scratch(PathBuf);

impl Scratch {
    fn new(test: &str) -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let folder = std::env::temp_dir().join(format!(
            "easylabs-components-install-{test}-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).expect("scratch folder");
        Self(folder)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// A source with the entry `model` in version 1, and its catalog.
fn source(folder: &Path) -> (LocalFolderSource, Catalog) {
    let bytes = b"m1";
    let catalog = serde_json::json!({"schema_version": 1, "revision": 1, "entries": [{
        "id": "model", "category": "models",
        "title": {"en": "Model", "de": "Modell"}, "purpose": {"en": "Tests.", "de": "Tests."},
        "version": "1", "license": "MIT", "source": "https://placeholder.invalid/m",
        "availability": "published",
        "files": [{"path": "m", "bytes": 2, "sha256": format!("{:x}", Sha256::digest(bytes))}],
        "requirements": {"os": [], "arch": [], "gpu_vendor": [], "min_memory_mib": 0},
        "depends_on": []
    }]});
    let catalog = serde_json::to_vec(&catalog).expect("catalog");
    fs::write(folder.join("catalog.json"), &catalog).expect("catalog file");
    let files = folder.join("files").join("model").join("1");
    fs::create_dir_all(&files).expect("folders");
    fs::write(files.join("m"), bytes).expect("file");
    let catalog = Catalog::from_json(&catalog, &limits()).expect("catalog");
    (LocalFolderSource::new(folder), catalog)
}

#[test]
fn a_file_another_program_makes_where_the_new_entry_goes_is_kept() {
    let scratch = Scratch::new("taken");
    let (source, catalog) = source(&scratch.0);
    let components = Components::open(scratch.0.join("store"), catalog, limits()).expect("open");
    BEFORE_MOVE.with(|hook| {
        *hook.borrow_mut() = Some(Box::new(|target: &Path| {
            fs::write(target, b"a file of another program").expect("their file");
        }));
    });
    let result = components.install(
        &components.offer("model").expect("offer"),
        &source,
        &options(),
        &mut |_| {},
        &CancelSignal::new(),
    );
    BEFORE_MOVE.with(|hook| hook.borrow_mut().take());
    let target = scratch.0.join("store").join("installed").join("model");
    assert_eq!(
        fs::read(&target).ok().as_deref(),
        Some(&b"a file of another program"[..]),
        "the file of another program is gone; the install answered {result:?}"
    );
    let error = result.expect_err("the install has to fail");
    assert_eq!(error.code(), "EL-COMP-312", "{error}");
}
