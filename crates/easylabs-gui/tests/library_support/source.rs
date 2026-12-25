//! A source of components in a scratch folder that counts every call and can hold a
//! download or the catalog, and catalogs written by hand with their checksums.

use easylabs_components::{Download, Entry, FileSpec, LocalFolderSource, Source, SourceError};
use std::{
    fs,
    io::Read,
    path::PathBuf,
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
};

/// A door a download waits at until the test opens it.
#[derive(Debug, Default)]
pub struct Gate {
    open: Mutex<bool>,
    changed: Condvar,
}

impl Gate {
    pub fn open(&self) {
        *self.open.lock().unwrap() = true;
        self.changed.notify_all();
    }

    fn wait(&self) {
        let mut open = self.open.lock().unwrap();
        while !*open {
            open = self.changed.wait(open).unwrap();
        }
    }
}

/// A reader that waits at a gate before its first byte.
struct Gated {
    inner: Box<dyn Read + Send>,
    gate: Arc<Gate>,
    passed: bool,
}

impl Read for Gated {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        if !self.passed {
            self.gate.wait();
            self.passed = true;
        }
        self.inner.read(buffer)
    }
}

/// The source of components of the tests: a folder, every call counted.
pub struct TestSource {
    pub folder: PathBuf,
    pub catalog_calls: AtomicUsize,
    pub file_calls: AtomicUsize,
    pub hold_files: Mutex<Option<Arc<Gate>>>,
    pub hold_catalog: Mutex<Option<Arc<Gate>>>,
}

impl TestSource {
    pub fn new(folder: PathBuf) -> Arc<Self> {
        fs::create_dir_all(&folder).unwrap();
        Arc::new(Self {
            folder,
            catalog_calls: AtomicUsize::new(0),
            file_calls: AtomicUsize::new(0),
            hold_files: Mutex::new(None),
            hold_catalog: Mutex::new(None),
        })
    }

    fn local(&self) -> LocalFolderSource {
        LocalFolderSource::new(&self.folder)
    }

    pub fn calls(&self) -> usize {
        self.catalog_calls.load(Ordering::SeqCst) + self.file_calls.load(Ordering::SeqCst)
    }

    /// Publishes `catalog` and the files of its entries; `files` may differ from what the
    /// catalog lists, to make a broken download.
    pub fn publish(&self, catalog: &str) {
        fs::write(self.local().catalog_path(), catalog).unwrap();
    }

    pub fn put(&self, id: &str, version: &str, path: &str, bytes: &[u8]) {
        let target = self.local().file_path(id, version, path).unwrap();
        fs::create_dir_all(target.parent().unwrap()).unwrap();
        fs::write(target, bytes).unwrap();
    }

    /// Publishes every file of `entries` as listed.
    pub fn put_all(&self, entries: &[TestEntry]) {
        for entry in entries {
            for (path, bytes) in &entry.files {
                self.put(&entry.id, &entry.version, path, bytes);
            }
        }
    }
}

impl Source for TestSource {
    fn open_catalog(&self) -> Result<Download, SourceError> {
        self.catalog_calls.fetch_add(1, Ordering::SeqCst);
        let mut download = self.local().open_catalog()?;
        if let Some(gate) = self.hold_catalog.lock().unwrap().clone() {
            download.reader = Box::new(Gated {
                inner: download.reader,
                gate,
                passed: false,
            });
        }
        Ok(download)
    }

    fn open_file(&self, entry: &Entry, file: &FileSpec) -> Result<Download, SourceError> {
        self.file_calls.fetch_add(1, Ordering::SeqCst);
        let mut download = self.local().open_file(entry, file)?;
        if let Some(gate) = self.hold_files.lock().unwrap().clone() {
            download.reader = Box::new(Gated {
                inner: download.reader,
                gate,
                passed: false,
            });
        }
        Ok(download)
    }
}

/// One entry of a hand-written catalog.
#[derive(Debug, Clone)]
pub struct TestEntry {
    pub id: String,
    pub category: &'static str,
    pub title: String,
    pub title_de: String,
    pub version: String,
    pub license: String,
    pub source: String,
    pub files: Vec<(String, Vec<u8>)>,
    pub gpu: Vec<&'static str>,
    pub min_memory_mib: u64,
    pub min_gpu_memory_mib: u64,
    pub depends_on: Vec<String>,
}

impl TestEntry {
    pub fn new(id: &str, title: &str, version: &str, files: &[(&str, &[u8])]) -> Self {
        Self {
            id: id.to_owned(),
            category: "models",
            title: title.to_owned(),
            title_de: format!("{title} (de)"),
            version: version.to_owned(),
            license: "Apache-2.0".to_owned(),
            source: format!("https://models.example.org/{id}"),
            files: files
                .iter()
                .map(|(path, bytes)| ((*path).to_owned(), bytes.to_vec()))
                .collect(),
            gpu: Vec::new(),
            min_memory_mib: 0,
            min_gpu_memory_mib: 0,
            depends_on: Vec::new(),
        }
    }
}

/// `text` as a JSON string.
fn json(text: &str) -> String {
    let mut out = String::from("\"");
    for character in text.chars() {
        match character {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            control if control.is_control() => {
                out.push_str(&format!("\\u{:04x}", u32::from(control)))
            }
            other => out.push(other),
        }
    }
    out.push('"');
    out
}

fn list(items: &[String]) -> String {
    format!("[{}]", items.join(","))
}

/// The catalog of `entries` at `revision`, as the text of its file.
pub fn catalog(revision: u64, entries: &[TestEntry]) -> String {
    let entries: Vec<String> = entries
        .iter()
        .map(|entry| {
            let files: Vec<String> = entry
                .files
                .iter()
                .map(|(path, bytes)| {
                    format!(
                        "{{\"path\":{},\"bytes\":{},\"sha256\":{}}}",
                        json(path),
                        bytes.len(),
                        json(&easylabs_ir::fingerprint(bytes))
                    )
                })
                .collect();
            let gpu: Vec<String> = entry.gpu.iter().map(|vendor| json(vendor)).collect();
            let depends: Vec<String> = entry.depends_on.iter().map(|id| json(id)).collect();
            format!(
                "{{\"id\":{},\"category\":{},\"title\":{{\"en\":{},\"de\":{}}},\"purpose\":{{\"en\":{},\"de\":{}}},\"version\":{},\"license\":{},\"source\":{},\"availability\":\"published\",\"files\":{},\"requirements\":{{\"os\":[],\"arch\":[],\"gpu_vendor\":{},\"min_memory_mib\":{},\"min_gpu_memory_mib\":{}}},\"depends_on\":{}}}",
                json(&entry.id),
                json(entry.category),
                json(&entry.title),
                json(&entry.title_de),
                json(&format!("What {} is for.", entry.title)),
                json(&format!("Wofür {} gut ist.", entry.title_de)),
                json(&entry.version),
                json(&entry.license),
                json(&entry.source),
                list(&files),
                list(&gpu),
                entry.min_memory_mib,
                entry.min_gpu_memory_mib,
                list(&depends),
            )
        })
        .collect();
    format!(
        "{{\"schema_version\":1,\"revision\":{revision},\"entries\":{}}}",
        list(&entries)
    )
}

/// The entries most tests use: a tiny model, a dataset of 300 kB (more than one block of a
/// download), an entry for NVIDIA only, and one that needs 15,000 MiB of memory.
pub fn standard_entries() -> Vec<TestEntry> {
    let mut stories = TestEntry::new(
        "data.stories",
        "Short stories",
        "1.0.0",
        &[("stories.txt", &vec![b'a'; 300_000])],
    );
    stories.category = "data";
    let mut cuda = TestEntry::new(
        "compute.test-cuda",
        "Test CUDA",
        "0.1.0",
        &[("worker.bin", b"cuda")],
    );
    cuda.category = "compute";
    cuda.gpu = vec!["nvidia"];
    let mut large = TestEntry::new(
        "models.large",
        "Large model",
        "1.0.0",
        &[("large.bin", b"large")],
    );
    large.min_memory_mib = 15_000;
    vec![
        TestEntry::new(
            "models.tiny",
            "Tiny model",
            "1.0.0",
            &[
                ("model.bin", b"tiny model weights"),
                ("config.json", b"{\"d\":1}"),
            ],
        ),
        stories,
        cuda,
        large,
    ]
}
