//! Helpers shared by the integration tests.
#![allow(dead_code)]

use easylabs_data::{
    Content, DataLimits, DatasetRef, EncodeFailure, Encoder, ImportReport, ImportRequest,
    MediaLimits, Progress, import_dataset,
};
use easylabs_ir::{DatasetFormat, Hardware, SafetyProfile};
use std::{
    fs,
    ops::ControlFlow,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU32, Ordering},
};

/// A fresh folder for one test, holding an empty `project` folder and an empty `outside`
/// folder for files that are not part of the project. Removed with [`Scratch::remove`].
pub struct Scratch {
    pub root: PathBuf,
    pub project: PathBuf,
    pub outside: PathBuf,
}

impl Scratch {
    pub fn new(test: &str) -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let root = std::env::temp_dir().join(format!(
            "easylabs-data-{test}-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let project = root.join("project");
        let outside = root.join("outside");
        fs::create_dir_all(&project).unwrap();
        fs::create_dir_all(&outside).unwrap();
        Self {
            root,
            project,
            outside,
        }
    }

    /// Writes `bytes` to a file outside the project and returns its path.
    pub fn source(&self, name: &str, bytes: &[u8]) -> PathBuf {
        let path = self.outside.join(name);
        fs::write(&path, bytes).unwrap();
        path
    }

    /// The dataset `name` of the project.
    pub fn dataset<'a>(&'a self, name: &'a str) -> DatasetRef<'a> {
        DatasetRef {
            project: &self.project,
            name,
        }
    }

    /// Imports `bytes` as the split `train` of the dataset `name`.
    pub fn import(&self, name: &str, format: DatasetFormat, bytes: &[u8]) -> ImportReport {
        self.try_import(name, format, &Content::Any, bytes).unwrap()
    }

    /// Imports `bytes` as the split `train` of the dataset `name` under `content`.
    pub fn try_import(
        &self,
        name: &str,
        format: DatasetFormat,
        content: &Content,
        bytes: &[u8],
    ) -> Result<ImportReport, easylabs_data::DataError> {
        let source = self.source(&format!("{name}.source"), bytes);
        let request = ImportRequest {
            source: &source,
            project: &self.project,
            name,
            split: "train",
            format,
            content,
        };
        import_dataset(&request, &limits(), &mut go)
    }

    /// Every file and folder below the project folder, relative, with `/`, sorted.
    pub fn project_tree(&self) -> Vec<String> {
        let mut found = Vec::new();
        walk(&self.project, &self.project, &mut found);
        found.sort();
        found
    }

    pub fn remove(self) {
        fs::remove_dir_all(&self.root).unwrap();
    }
}

fn walk(root: &Path, folder: &Path, found: &mut Vec<String>) {
    for entry in fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        let relative = path
            .strip_prefix(root)
            .unwrap()
            .to_string_lossy()
            .replace('\\', "/");
        if path.is_dir() {
            found.push(format!("{relative}/"));
            walk(root, &path, found);
        } else {
            found.push(relative);
        }
    }
}

/// The limits the tests run under: the learning profile for names and paths, and file
/// bounds large enough for every test file.
pub fn limits() -> DataLimits {
    DataLimits {
        project: SafetyProfile::Learning.limits(&Hardware { memory_mib: 16_384 }),
        max_file_bytes: 16 * 1024 * 1024,
        max_line_bytes: 64 * 1024,
        max_entries: 1_000_000,
        max_listed: 16,
        media: MediaLimits {
            max_files: 1_000,
            max_file_bytes: 1 << 20,
            max_total_bytes: 1 << 26,
            max_name_bytes: 256,
            max_label_bytes: 64,
            max_depth: 4,
            max_source_entries: 4_096,
        },
    }
}

/// A progress callback that never cancels.
pub fn go(_progress: Progress) -> ControlFlow<()> {
    ControlFlow::Continue(())
}

/// The SHA-256 checksum of `bytes` as lower-case hex.
pub fn sha256(bytes: &[u8]) -> String {
    easylabs_ir::fingerprint(bytes)
}

/// A stand-in for a tokenizer: one id per UTF-8 byte; refuses the text "refuse".
pub struct Bytes;

impl Encoder for Bytes {
    fn encode(&mut self, text: &str) -> Result<Vec<u32>, EncodeFailure> {
        if text == "refuse" {
            return Err(EncodeFailure {
                code: "EL-TEST-001",
                message: "refused on purpose".to_owned(),
            });
        }
        Ok(text.bytes().map(u32::from).collect())
    }
}
