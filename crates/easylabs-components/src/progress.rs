//! Progress reports and the signal that cancels an install.

use serde::Serialize;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

/// How far an install has come.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Progress {
    /// The id of the entry.
    pub entry: String,
    /// The path of the file being loaded.
    pub file: String,
    /// The position of that file in the entry, from 0.
    pub file_index: usize,
    /// The number of files of the entry.
    pub file_count: usize,
    /// Bytes of that file loaded and checked so far.
    pub file_bytes_done: u64,
    /// The size of that file.
    pub file_bytes_total: u64,
    /// Bytes of the entry loaded and checked so far.
    pub bytes_done: u64,
    /// The size of all files of the entry.
    pub bytes_total: u64,
}

/// A signal that asks a running install to stop. Clones share the same signal, so one can
/// be given to the install and another kept by the interface.
#[derive(Debug, Clone, Default)]
pub struct CancelSignal(Arc<AtomicBool>);

impl CancelSignal {
    /// A signal that has not been given.
    pub fn new() -> Self {
        Self::default()
    }

    /// Asks the install to stop. It stops before the next block of bytes and removes what it
    /// has written.
    pub fn cancel(&self) {
        self.0.store(true, Ordering::SeqCst);
    }

    /// Whether the signal was given.
    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }
}
