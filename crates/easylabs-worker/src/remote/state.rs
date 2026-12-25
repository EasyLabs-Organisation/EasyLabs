//! What the commands on a machine know of each other: files in the folder of the run.
//!
//! | File | Meaning |
//! |---|---|
//! | `remote.cancel` | the run is to stop; whoever finds it starts nothing |
//! | `remote.starting` | locked while a start or a cancel decides what holds |
//! | `remote.alive` | locked for as long as the process of the run lives |
//! | `remote.pid` | the number of that process, written once it holds the lock |
//! | `remote.worker.json` | the engine and the number of the process that computes |
//!
//! Whether a run lives is asked of the lock and never of a process number: the system takes
//! back a lock from a process that is gone, however it ended, while a number can soon belong to
//! another program.

use super::file_failure;
use crate::{codes, failure::failure};
use easylabs_core::Failure;
use easylabs_ir::{EngineInfo, WriteOptions, write_atomic};
use serde_json::json;
use std::{
    fs::{self, File, OpenOptions, TryLockError},
    io,
    path::{Path, PathBuf},
    thread,
    time::{Duration, Instant},
};

/// How long a command waits for a lock that another one holds for a moment.
const LOCK_WAIT: Duration = Duration::from_secs(30);
/// How often it looks.
const LOCK_POLL: Duration = Duration::from_millis(20);
/// The most bytes of a file of the state that are read.
const MAX_STATE_BYTES: u64 = 64 * 1024;

/// The folder of a run with the files of its state.
pub(super) struct RunState {
    folder: PathBuf,
}

/// The process that computes, as the run noted it.
pub(super) struct Computing {
    pub(super) engine: EngineInfo,
    pub(super) process: u32,
}

impl RunState {
    /// The state of the run in `folder`, which need not exist yet.
    pub(super) fn of(folder: &Path) -> Self {
        Self {
            folder: folder.to_path_buf(),
        }
    }

    fn file(&self, name: &str) -> PathBuf {
        self.folder.join(name)
    }

    /// Makes the folder of the run if it is missing.
    pub(super) fn make_folder(&self) -> Result<(), Failure> {
        fs::create_dir_all(&self.folder)
            .map_err(|error| file_failure("making the folder of the run", &error))
    }

    /// Leaves the mark of a cancel. Leaving it twice changes nothing.
    pub(super) fn mark_cancelled(&self) -> Result<(), Failure> {
        self.write("remote.cancel", b"")
    }

    /// Whether the run was cancelled. If the system cannot tell, it was not: the next look
    /// comes soon.
    pub(super) fn is_cancelled(&self) -> bool {
        self.file("remote.cancel").exists()
    }

    /// Waits until no other command decides about the run, and keeps others from it until the
    /// returned file is closed.
    pub(super) fn decide(&self) -> Result<File, Failure> {
        let lock = self
            .lock_file("remote.starting")
            .map_err(|error| file_failure("opening a lock of the run", &error))?;
        wait_for(&lock)?;
        Ok(lock)
    }

    /// Says that the calling process is the run, for as long as the returned file is open.
    pub(super) fn live(&self) -> Result<File, Failure> {
        let lock = self
            .lock_file("remote.alive")
            .map_err(|error| file_failure("opening a lock of the run", &error))?;
        // Somebody who looks holds the lock for a moment.
        wait_for(&lock)?;
        self.write("remote.pid", std::process::id().to_string().as_bytes())?;
        Ok(lock)
    }

    /// Whether the process of the run lives.
    pub(super) fn is_alive(&self) -> Result<bool, Failure> {
        let path = self.file("remote.alive");
        let lock = match File::open(&path) {
            Ok(lock) => lock,
            Err(error) if easylabs_ir::nothing_at(&path, &error) => return Ok(false),
            Err(error) => return Err(file_failure("opening a lock of the run", &error)),
        };
        // Shared, so that two who look at the same time do not take each other for the run.
        match lock.try_lock_shared() {
            Ok(()) => Ok(false),
            Err(TryLockError::WouldBlock) => Ok(true),
            Err(TryLockError::Error(error)) => {
                Err(file_failure("asking for a lock of the run", &error))
            }
        }
    }

    /// The number of the process of the run, once it lives.
    pub(super) fn process(&self) -> Option<u32> {
        let text = self.read("remote.pid")?;
        std::str::from_utf8(&text).ok()?.trim().parse().ok()
    }

    /// Notes the process that computes and its engine.
    pub(super) fn note_computing(&self, engine: &EngineInfo, process: u32) -> Result<(), Failure> {
        let note = json!({"engine": engine, "process": process});
        self.write("remote.worker.json", note.to_string().as_bytes())
    }

    /// The process that computes, once it is known.
    pub(super) fn computing(&self) -> Option<Computing> {
        let note = easylabs_ir::parse(&self.read("remote.worker.json")?).ok()?;
        Some(Computing {
            engine: EngineInfo {
                name: note.get("engine")?.get("name")?.as_str()?.to_owned(),
                version: note.get("engine")?.get("version")?.as_str()?.to_owned(),
            },
            process: note.get("process")?.as_u64()?.try_into().ok()?,
        })
    }

    fn write(&self, name: &str, bytes: &[u8]) -> Result<(), Failure> {
        write_atomic(&self.file(name), bytes, WriteOptions { overwrite: true })
            .map(drop)
            .map_err(|error| {
                failure(
                    codes::IO,
                    format!("writing the state of the run failed ({})", error.code()),
                )
            })
    }

    /// A file of the state; none if it is missing, not readable or too large for one.
    fn read(&self, name: &str) -> Option<Vec<u8>> {
        easylabs_ir::read_bounded(&self.file(name), MAX_STATE_BYTES).ok()
    }

    /// The lock file `name`. It holds nothing; only its lock means something.
    fn lock_file(&self, name: &str) -> io::Result<File> {
        OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(self.file(name))
    }
}

/// Locks `file` for the calling process alone, waiting up to [`LOCK_WAIT`] for others.
fn wait_for(file: &File) -> Result<(), Failure> {
    let started = Instant::now();
    loop {
        match file.try_lock() {
            Ok(()) => return Ok(()),
            Err(TryLockError::WouldBlock) if started.elapsed() < LOCK_WAIT => {
                thread::sleep(LOCK_POLL);
            }
            Err(TryLockError::WouldBlock) => {
                return Err(failure(
                    codes::REMOTE_START,
                    format!(
                        "another command holds the run for longer than {} s",
                        LOCK_WAIT.as_secs()
                    ),
                ));
            }
            Err(TryLockError::Error(error)) => {
                return Err(file_failure("asking for a lock of the run", &error));
            }
        }
    }
}
