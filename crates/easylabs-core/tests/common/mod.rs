//! Helpers shared by the integration tests of the core.
#![allow(dead_code)]

use easylabs_core::{CoreConfig, WorkerProgram, WorkerTimes};
use easylabs_ir::Hardware;
use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU32, Ordering},
    time::Duration,
};

/// A folder of its own for one test, removed again when the test ends in any way.
pub struct Scratch {
    pub root: PathBuf,
}

impl Scratch {
    /// A new, empty folder for the test `name`.
    pub fn new(name: &str) -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let root = std::env::temp_dir().join(format!(
            "easylabs-core-{name}-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        Self { root }
    }

    /// The path `relative` inside the folder.
    pub fn path(&self, relative: &str) -> PathBuf {
        self.root.join(relative)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

/// A machine with 16 GiB of memory.
pub fn hardware() -> Hardware {
    Hardware { memory_mib: 16_384 }
}

/// The settings of a core whose user settings live in `settings` and whose worker is
/// `worker`.
pub fn config(settings: &Path, worker: WorkerProgram) -> CoreConfig {
    CoreConfig {
        settings: settings.to_owned(),
        hardware: hardware(),
        worker,
        times: WorkerTimes {
            greeting: Duration::from_secs(20),
            answer: Duration::from_secs(20),
            silence: Duration::from_secs(20),
            cancel: Duration::from_secs(3),
            exit: Duration::from_secs(3),
        },
    }
}

/// A worker program that does not exist.
pub fn no_worker() -> WorkerProgram {
    WorkerProgram::new("easylabs-worker-that-does-not-exist")
}

/// Links to folders judged by their result, shared by the tests of the workspace.
#[allow(unused_imports)]
pub use easylabs_ir::test_links as links;
