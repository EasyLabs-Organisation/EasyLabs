//! What the core needs to know about the machine and the program it runs as.

use easylabs_ir::Hardware;
use std::{ffi::OsString, path::PathBuf, time::Duration};

/// The program the core starts as its worker, with the arguments it puts in front of
/// everything else.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkerProgram {
    /// The program, normally `easylabs-worker` next to the program that uses the core.
    pub program: PathBuf,
    /// Arguments for the program.
    pub arguments: Vec<OsString>,
}

impl WorkerProgram {
    /// The program without arguments.
    pub fn new(program: impl Into<PathBuf>) -> Self {
        Self {
            program: program.into(),
            arguments: Vec::new(),
        }
    }
}

/// How a run is started or continued.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct RunOptions {
    /// The user's confirmation of the free profile for this run, where the project asks for
    /// that profile. It counts for this start or continuation only, and it is recorded in
    /// the settings of the user once the run is prepared.
    pub confirm_free: bool,
    /// Stop the run as if it were cancelled once this many of its steps are done: it keeps a
    /// checkpoint of them and can be continued. None trains to the end.
    pub stop_after: Option<u64>,
    /// The user's consent to continue a run on another device than the one its last
    /// checkpoint was computed on. Without it such a run is refused: on another device its
    /// numbers may differ from those of a run in one piece. A graphics card with another driver
    /// is the same device. The log of the run records the device of every segment.
    pub allow_other_device: bool,
}

/// How long the core waits for a worker at each point of its work. When a time passes, the
/// core ends the worker together with every process it started (they share its cap) and
/// reports the job as failed or cancelled; it never waits for a worker without a limit.
///
/// The caller chooses the times: a window may give a slow machine more time than a test.
/// No wait lasts longer than 30 days, however long the time chosen; a time of zero still
/// takes what the worker has already written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WorkerTimes {
    /// From the start of the worker to its greeting.
    pub greeting: Duration,
    /// From the order to the one answer of a short order (devices, blocks, a check).
    pub answer: Duration,
    /// The longest silence of a worker that trains, evaluates or tries a model out: from the
    /// order to its first line, and between two of its lines. One step of a run, one batch of
    /// an evaluation, one token of an answer, or reading the data and the checkpoint has to
    /// fit into it.
    pub silence: Duration,
    /// From a request to cancel (a cancel line and the closed input) to the end of the
    /// worker's report. Lines the worker writes meanwhile do not extend it.
    pub cancel: Duration,
    /// From the last line a worker had to write (a final event or an answer) or the end of
    /// its output to the end of its process.
    pub exit: Duration,
}

/// The settings of a [`Core`](crate::Core).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CoreConfig {
    /// The folder of the settings of the user on this machine. It holds the decisions about
    /// project folders and confirmations of the free profile (`trust.json`), never inside a
    /// project folder.
    pub settings: PathBuf,
    /// What is known about the machine; the limits of every profile follow from it.
    pub hardware: Hardware,
    /// The worker program.
    pub worker: WorkerProgram,
    /// How long the core waits for a worker.
    pub times: WorkerTimes,
}
