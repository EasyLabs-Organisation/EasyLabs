//! Resuming a run: the one way from an event log to a checkpoint file.

use crate::{
    Event, EventError, EventLog, Limits, PathError, VerifiedFile, VerifyError, read_bounded,
    resolve_in_project, verify_file,
};
use std::path::{Path, PathBuf};

/// A checkpoint of a run whose path stays inside the project folder.
///
/// Only [`EventLog::resume_point`] makes one, so a value of this type has passed the path
/// checks; [`CheckpointRef::open`] adds the check of size and checksum.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckpointRef {
    step: u64,
    path: PathBuf,
    sha256: String,
    /// The path inside the project, which a message names.
    relative: String,
}

impl CheckpointRef {
    /// The number of steps the checkpoint holds.
    pub fn step(&self) -> u64 {
        self.step
    }

    /// The path of the checkpoint file, resolved inside the project folder.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The SHA-256 checksum the log recorded for the checkpoint.
    pub fn sha256(&self) -> &str {
        &self.sha256
    }

    /// Opens the checkpoint file once its checksum matches the one the log recorded. The
    /// file may hold at most `limits.files.max_streamed_bytes` bytes.
    pub fn open(&self, limits: &Limits) -> Result<VerifiedFile, VerifyError> {
        verify_file(
            &self.path,
            &self.sha256,
            None,
            limits.files.max_streamed_bytes,
        )
        .map_err(|error| error.with_shown(&self.relative))
    }
}

impl EventLog {
    /// Reads the event log at `path`, which may hold at most `max_bytes` bytes, under the
    /// rules of [`EventLog::parse`].
    pub fn load(path: &Path, max_bytes: u64) -> Result<Self, EventError> {
        Self::parse(&read_bounded(path, max_bytes)?)
    }

    /// The checkpoint a run resumes from: the last one of the log, if there is one.
    ///
    /// `project` is the project folder and `run_folder` the folder of the run inside it,
    /// written with `/`. The path of the checkpoint is relative to the run folder; the two
    /// are resolved together with [`resolve_in_project`], with
    /// `limits.graph.max_text_bytes` as the longest path, so neither may leave the project
    /// folder or pass through a link. The checksum is checked when the checkpoint is
    /// opened with [`CheckpointRef::open`]; this is the one way from a log to a checkpoint.
    pub fn resume_point(
        &self,
        project: &Path,
        run_folder: &str,
        limits: &Limits,
    ) -> Result<Option<CheckpointRef>, PathError> {
        let Some(Event::Checkpoint { step, file, sha256 }) = self.last_checkpoint() else {
            return Ok(None);
        };
        let relative = format!("{run_folder}/{file}");
        let path = resolve_in_project(project, &relative, limits.graph.max_text_bytes)?;
        Ok(Some(CheckpointRef {
            step: *step,
            path,
            sha256: sha256.clone(),
            relative,
        }))
    }
}
