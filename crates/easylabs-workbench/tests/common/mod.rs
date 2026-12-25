//! Helpers shared by the integration tests.

#![allow(dead_code)]

pub mod fake;

use easylabs_workbench::{TaskHandle, TaskPoll, TaskRunner, Waker};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicU32, AtomicUsize, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};

/// How long a test waits for a background thread before it gives up.
pub const PATIENCE: Duration = Duration::from_secs(20);

/// A fresh, empty folder for one test, inside the target folder of the build (never in a
/// folder of the user). The caller may remove it; leftovers are removed by `cargo clean`.
pub fn scratch_folder(test: &str) -> PathBuf {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!(
        "easylabs-workbench-{test}-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    if folder.exists() {
        fs::remove_dir_all(&folder).unwrap();
    }
    fs::create_dir_all(&folder).unwrap();
    folder
}

/// A waker that counts its calls and sends a signal for each one.
pub struct Wakes {
    pub waker: Waker,
    pub count: Arc<AtomicUsize>,
    signals: Mutex<mpsc::Receiver<()>>,
}

impl Wakes {
    pub fn new() -> Self {
        let (sender, receiver) = mpsc::channel();
        let count = Arc::new(AtomicUsize::new(0));
        let counted = Arc::clone(&count);
        let waker: Waker = Arc::new(move || {
            counted.fetch_add(1, Ordering::SeqCst);
            let _ = sender.send(());
        });
        Self {
            waker,
            count,
            signals: Mutex::new(receiver),
        }
    }

    pub fn count(&self) -> usize {
        self.count.load(Ordering::SeqCst)
    }

    /// Waits for the next call of the waker.
    pub fn wait(&self) {
        self.signals
            .lock()
            .unwrap()
            .recv_timeout(PATIENCE)
            .expect("the waker was not called");
    }
}

/// Polls `handle` until it is no longer running; the way a test stands in for the frames of
/// the window. Fails after [`PATIENCE`].
pub fn finish<T>(handle: &TaskHandle<T>) -> TaskPoll<T> {
    let started = Instant::now();
    loop {
        match handle.poll() {
            TaskPoll::Running(_) => {}
            other => return other,
        }
        assert!(started.elapsed() < PATIENCE, "the task did not end");
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// Waits until `runner` is idle: every task has ended and has woken the window. Only then
/// is the number of wakes final. Fails after [`PATIENCE`].
pub fn idle(runner: &TaskRunner) {
    let started = Instant::now();
    while !runner.is_idle() {
        assert!(
            started.elapsed() < PATIENCE,
            "the runner did not become idle"
        );
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// Every file below `folder` with its bytes, sorted by path.
pub fn snapshot(folder: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut found = Vec::new();
    collect(folder, &mut found);
    found.sort();
    found
}

fn collect(folder: &Path, found: &mut Vec<(PathBuf, Vec<u8>)>) {
    for entry in fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            found.push((path.clone(), Vec::new()));
            collect(&path, found);
        } else {
            let bytes = fs::read(&path).unwrap();
            found.push((path, bytes));
        }
    }
}

/// The names of the files directly in `folder`, sorted.
pub fn names_in(folder: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}
