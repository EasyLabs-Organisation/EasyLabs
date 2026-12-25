//! Helpers shared by the integration tests.

#![allow(dead_code)]

use easylabs_components::{
    Arch, CatalogLimits, Components, GpuVendor, HardwareProfile, LocalFolderSource, Os,
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU32, Ordering},
};

/// A fresh, empty folder for one test. The caller removes it.
pub fn scratch_folder(test: &str) -> PathBuf {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let folder = std::env::temp_dir().join(format!(
        "easylabs-components-{test}-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    if folder.exists() {
        fs::remove_dir_all(&folder).unwrap();
    }
    fs::create_dir_all(&folder).unwrap();
    // The folder for temporary files is a link on a Mac, and the library names what is behind it.
    if cfg!(target_os = "macos") {
        return fs::canonicalize(&folder).unwrap();
    }
    folder
}

/// Limits large enough for every test file and small enough to matter.
pub fn limits() -> CatalogLimits {
    CatalogLimits {
        max_catalog_bytes: 256 * 1024,
        max_entries: 64,
        max_files_per_entry: 16,
        max_file_bytes: 4 * 1024 * 1024,
        max_dependencies: 8,
        max_name_bytes: 64,
        max_path_bytes: 200,
        max_text_bytes: 1_000,
    }
}

/// A computer with Windows on x86-64, an Intel graphics card with 4 GiB of its own, 16 GiB
/// of memory and a free disk space nobody measured.
pub fn computer() -> HardwareProfile {
    HardwareProfile {
        os: Os::Windows,
        arch: Arch::X86_64,
        gpu_vendors: vec![GpuVendor::Intel],
        memory_mib: 16_384,
        gpu_memory_mib: Some(4_096),
        free_disk_mib: None,
    }
}

/// SHA-256 of `bytes` as 64 lower-case hex digits.
pub fn sha256_hex(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

/// Requirements every computer meets.
pub fn no_requirements() -> Value {
    json!({"os": [], "arch": [], "gpu_vendor": [], "min_memory_mib": 0})
}

/// A published entry with the given files and dependencies.
pub fn entry(id: &str, version: &str, files: &[(&str, &[u8])], depends_on: &[&str]) -> Value {
    let files: Vec<Value> = files
        .iter()
        .map(|(path, bytes)| json!({"path": path, "bytes": bytes.len(), "sha256": sha256_hex(bytes)}))
        .collect();
    json!({
        "id": id,
        "category": "models",
        "title": {"en": format!("Title of {id}"), "de": format!("Titel von {id}")},
        "purpose": {"en": "What it is for.", "de": "Wofür es gut ist."},
        "version": version,
        "license": "MIT",
        "source": "https://placeholder.invalid/test",
        "availability": "published",
        "files": files,
        "requirements": no_requirements(),
        "depends_on": depends_on,
    })
}

/// A catalog document with the given revision and entries.
pub fn catalog(revision: u64, entries: Vec<Value>) -> Value {
    json!({"schema_version": 1, "revision": revision, "entries": entries})
}

/// The bytes of `value` as a JSON file.
pub fn bytes_of(value: &Value) -> Vec<u8> {
    serde_json::to_vec_pretty(value).unwrap()
}

/// A folder that a [`LocalFolderSource`] reads, filled by the test.
pub struct Published {
    pub folder: PathBuf,
}

impl Published {
    pub fn new(folder: PathBuf) -> Self {
        fs::create_dir_all(&folder).unwrap();
        Self { folder }
    }

    pub fn source(&self) -> LocalFolderSource {
        LocalFolderSource::new(&self.folder)
    }

    /// Writes the catalog of the source.
    pub fn set_catalog(&self, catalog: &Value) {
        let source = self.source();
        fs::write(source.catalog_path(), bytes_of(catalog)).unwrap();
    }

    /// Writes one file of one version of an entry.
    pub fn put(&self, id: &str, version: &str, path: &str, bytes: &[u8]) {
        let target = self.source().file_path(id, version, path).unwrap();
        fs::create_dir_all(target.parent().unwrap()).unwrap();
        fs::write(target, bytes).unwrap();
    }
}

/// Opens components in `root` with `built_in` as the catalog the program ships.
pub fn open(root: &Path, built_in: &Value) -> Components {
    let catalog = easylabs_components::Catalog::from_json(&bytes_of(built_in), &limits()).unwrap();
    Components::open(root, catalog, limits()).unwrap()
}

/// Every file below `folder`, as paths relative to it with `/`, sorted.
pub fn files_below(folder: &Path) -> Vec<String> {
    let mut found = Vec::new();
    collect(folder, folder, &mut found);
    found.sort();
    found
}

fn collect(base: &Path, folder: &Path, found: &mut Vec<String>) {
    let Ok(entries) = fs::read_dir(folder) else {
        return;
    };
    for entry in entries {
        let path = entry.unwrap().path();
        if path.is_dir() {
            collect(base, &path, found);
        } else {
            let relative = path.strip_prefix(base).unwrap();
            let parts: Vec<String> = relative
                .components()
                .map(|part| part.as_os_str().to_string_lossy().into_owned())
                .collect();
            found.push(parts.join("/"));
        }
    }
}

/// Makes `link` a junction (on Windows, which needs no administrator) or a symbolic link
/// (elsewhere) to the folder `target`, judged by its result (see
/// [`easylabs_ir::test_links`]), and says whether this session may go through it. A test
/// that checks how a link is refused can do so either way.
pub fn folder_link(link: &Path, target: &Path) -> easylabs_ir::test_links::Link {
    easylabs_ir::test_links::link_folder(link, target)
}

/// Makes `link` a link to the folder `target`, see [`folder_link`], for a test that has to
/// go through it. `false`, with "NOT CHECKED" on the error output, if this session may
/// not: the caller then ends without checking.
#[must_use = "a test that goes on after `false` checks without the link it needs"]
#[track_caller]
pub fn folder_link_to_go_through(link: &Path, target: &Path) -> bool {
    easylabs_ir::test_links::link_folder_to_go_through(link, target)
}
