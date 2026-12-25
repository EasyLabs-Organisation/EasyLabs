//! Telling the caller how far a step is, and letting it cancel.

use crate::DataError;
use std::ops::ControlFlow;

/// How many bytes a step reads between two progress reports.
///
/// This sets how often the caller hears from a step, not how much it may read.
pub const PROGRESS_INTERVAL_BYTES: u64 = 256 * 1024;

/// The part of a step that is running.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    /// A file is copied into the project folder.
    Copying,
    /// A file is checked against its manifest.
    Checking,
    /// A file is read to describe it.
    Describing,
    /// A file is read to decide which unit goes into which part.
    Grouping,
    /// A file is read a second time and its parts are written.
    Writing,
    /// The start of every entry is noted for the training reader.
    Indexing,
    /// The first entries of a file are shown, and the rest is read for its checksum.
    Previewing,
    /// The source folder of a media import is looked through. Here `done_bytes` counts the
    /// entries looked at so far and `total_bytes` the most that are looked at
    /// (`limits.media.max_source_entries`), not bytes.
    Collecting,
}

/// How far a step is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Progress {
    /// The part of the step that is running.
    pub stage: Stage,
    /// The bytes of the file read so far.
    pub done_bytes: u64,
    /// The size of the file in bytes.
    pub total_bytes: u64,
}

/// The callback a long step reports to. Returning [`ControlFlow::Break`] cancels the step,
/// which then ends with [`DataError::Cancelled`] and leaves nothing behind it started to
/// write.
pub type ProgressFn<'a> = dyn FnMut(Progress) -> ControlFlow<()> + 'a;

/// Reports the progress of reading one file: at the start, every
/// [`PROGRESS_INTERVAL_BYTES`], and at the end.
pub(crate) struct Reporter<'a, 'b> {
    callback: &'a mut ProgressFn<'b>,
    stage: Stage,
    total_bytes: u64,
    last: u64,
}

impl<'a, 'b> Reporter<'a, 'b> {
    /// A reporter for a file of `total_bytes` in `stage`.
    pub(crate) fn new(callback: &'a mut ProgressFn<'b>, stage: Stage, total_bytes: u64) -> Self {
        Self {
            callback,
            stage,
            total_bytes,
            last: 0,
        }
    }

    /// Reports `done_bytes` now.
    pub(crate) fn report(&mut self, done_bytes: u64) -> Result<(), DataError> {
        self.last = done_bytes;
        let progress = Progress {
            stage: self.stage,
            done_bytes,
            total_bytes: self.total_bytes,
        };
        match (self.callback)(progress) {
            ControlFlow::Continue(()) => Ok(()),
            ControlFlow::Break(()) => Err(DataError::Cancelled),
        }
    }

    /// Reports `done_bytes` if a whole interval has passed since the last report.
    pub(crate) fn advance(&mut self, done_bytes: u64) -> Result<(), DataError> {
        if done_bytes.saturating_sub(self.last) >= PROGRESS_INTERVAL_BYTES {
            self.report(done_bytes)
        } else {
            Ok(())
        }
    }
}
