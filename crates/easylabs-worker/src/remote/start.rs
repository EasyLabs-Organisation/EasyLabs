//! Starting a run on this machine, being that run, and stopping it.

use super::{Frames, file_failure, state::RunState, usage};
use crate::{codes, failure::failure};
use easylabs_core::{
    CoreError, Failure, SegmentOrder, SegmentRecord, WorkerProgram, compute_segment,
};
use easylabs_ir::{EngineInfo, Event, MAX_JSON_BYTES, flush_file_data, resolve_in_project};
use std::{
    fs::{self, File, OpenOptions},
    io::{ErrorKind, Write},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    thread,
    time::{Duration, Instant},
};

/// How long the process of a run may take to say that it lives.
const START_WAIT: Duration = Duration::from_secs(30);
/// How often `remote start` looks whether it does.
const START_POLL: Duration = Duration::from_millis(20);

/// `remote start`: starts the run whose order is the file `job` as a process of its own,
/// which writes the events to `events`, and says so with `started <pid>`.
///
/// A run that was cancelled before, or that was started before, is not started.
pub(super) fn start(
    job: &Path,
    events: &Path,
    folder: &Path,
    frames: &mut Frames<'_>,
) -> Result<(), Failure> {
    if events.parent() != Some(folder) {
        return Err(usage("the event file has to lie in the folder of the run"));
    }
    // An order that cannot be used is refused here, where somebody listens.
    read_order(job, folder)?;
    let state = RunState::of(folder);
    let deciding = state.decide()?;
    if state.is_cancelled() {
        return Err(failure(
            codes::REMOTE_CANCELLED,
            "the run was cancelled before it began",
        ));
    }
    // The event file is there from the start on, also for a run that says nothing yet.
    match OpenOptions::new().write(true).create_new(true).open(events) {
        Ok(_) => {}
        Err(error) if error.kind() == ErrorKind::AlreadyExists => {
            return Err(failure(
                codes::REMOTE_STARTED,
                "this run was started before",
            ));
        }
        Err(error) => return Err(file_failure("making the event file", &error)),
    }
    let begun = spawn(job, events, folder)
        .map_err(|error| {
            failure(
                codes::REMOTE_START,
                format!(
                    "the process of the run could not be started: {}",
                    error.kind()
                ),
            )
        })
        .and_then(|mut run| await_life(&mut run, &state));
    let process = match begun {
        Ok(process) => process,
        Err(error) => {
            // Nothing runs, so the run may be started again.
            let _ = fs::remove_file(events);
            return Err(error);
        }
    };
    // Only now another command may look: it finds a run that lives.
    drop(deciding);
    // The run goes on whether or not somebody still listens.
    let _ = frames.send(&format!("started {process}"));
    Ok(())
}

/// Starts `remote run` as a process that outlives this one and the connection.
fn spawn(job: &Path, events: &Path, folder: &Path) -> std::io::Result<Child> {
    let mut command = Command::new(std::env::current_exe()?);
    command
        .args(["remote", "run", "--job"])
        .arg(job)
        .arg("--events")
        .arg(events)
        .arg("--run-dir")
        .arg(folder)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        // What ends the processes of the connection ends its group, not this one.
        command.process_group(0);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // CREATE_NO_WINDOW and CREATE_NEW_PROCESS_GROUP.
        command.creation_flags(0x0800_0000 | 0x0000_0200);
        easylabs_caps::handles::keep_standard_handles();
    }
    command.spawn()
}

/// Waits until `run` says that it lives and returns its number. A process that does not say so
/// in time is ended.
fn await_life(run: &mut Child, state: &RunState) -> Result<u32, Failure> {
    let started = Instant::now();
    loop {
        if state.process() == Some(run.id()) {
            return Ok(run.id());
        }
        let ended = !matches!(run.try_wait(), Ok(None));
        // It may have said so just before it ended.
        if ended && state.process() == Some(run.id()) {
            return Ok(run.id());
        }
        if ended || started.elapsed() >= START_WAIT {
            let _ = run.kill();
            let _ = run.wait();
            return Err(failure(
                codes::REMOTE_START,
                "the process of the run ended before it began or did not begin in time",
            ));
        }
        thread::sleep(START_POLL);
    }
}

/// `remote run`: is the run, from its first event to its last.
pub(super) fn run(job: &Path, events: &Path, folder: &Path) -> Result<(), Failure> {
    let state = RunState::of(folder);
    let _alive = state.live()?;
    let mut file = OpenOptions::new()
        .append(true)
        .open(events)
        .map_err(|error| file_failure("opening the event file", &error))?;
    let mut record = Record {
        state,
        events: &mut file,
        empty: true,
    };
    let computed = compute(job, folder, &mut record);
    if let Err(failure) = &computed
        && record.empty
    {
        // Nobody reads what this process says: whoever follows the run learns it from the
        // event file.
        let _ = record.event(&Event::Failed {
            step: 0,
            code: failure.code.clone(),
            message: failure.message.clone(),
        });
    }
    computed
}

/// Computes the run and records it.
fn compute(job: &Path, folder: &Path, record: &mut Record<'_>) -> Result<(), Failure> {
    let order = read_order(job, folder)?;
    let project = project_of(&order, folder)?;
    let staging = resolve_in_project(
        folder,
        &order.job.staging_folder,
        order.job.limits.graph.max_text_bytes,
    )
    .map_err(|error| failure(error.code(), error.to_string()))?;
    fs::create_dir_all(&staging)
        .map_err(|error| file_failure("making the folder for checkpoints", &error))?;
    let program = std::env::current_exe()
        .map_err(|error| file_failure("finding the program of the worker", &error))?;
    compute_segment(&order, &project, &WorkerProgram::new(program), record)
        .map_err(|error| Failure::from(&error))
}

/// `remote cancel`: leaves the mark that stops the run or keeps it from starting, and says
/// whether there is a run that has to stop.
pub(super) fn cancel(folder: &Path, frames: &mut Frames<'_>) -> Result<(), Failure> {
    let state = RunState::of(folder);
    state.make_folder()?;
    // The mark comes first: a start that decides right now either finds it or has the run
    // alive by the time it lets this command look.
    state.mark_cancelled()?;
    let deciding = state.decide()?;
    let answer = if state.is_alive()? {
        "cancel-sent"
    } else {
        "not-running"
    };
    drop(deciding);
    frames
        .send(answer)
        .map_err(|error| file_failure("answering the cancel", &error))
}

/// The order in the file `job`, for a run in `folder`.
fn read_order(job: &Path, folder: &Path) -> Result<SegmentOrder, Failure> {
    let most = u64::try_from(MAX_JSON_BYTES).unwrap_or(u64::MAX);
    let bytes = easylabs_ir::read_bounded(job, most).map_err(|_| {
        failure(
            codes::REMOTE_ORDER,
            "the order of the run is missing or cannot be read",
        )
    })?;
    let order = SegmentOrder::from_json(&bytes)
        .map_err(|error| failure(codes::REMOTE_ORDER, error.to_string()))?;
    project_of(&order, folder)?;
    Ok(order)
}

/// The project folder of `order` on this machine, for a run in `folder`.
fn project_of(order: &SegmentOrder, folder: &Path) -> Result<PathBuf, Failure> {
    order.project_of(folder).ok_or_else(|| {
        failure(
            codes::REMOTE_ORDER,
            "the order belongs to a run in another folder",
        )
    })
}

/// The event file of the run and its state.
struct Record<'a> {
    state: RunState,
    events: &'a mut File,
    /// Whether no event was written yet.
    empty: bool,
}

impl SegmentRecord for Record<'_> {
    fn greeted(&mut self, engine: &EngineInfo, process: u32) -> Result<(), CoreError> {
        self.state
            .note_computing(engine, process)
            .map_err(CoreError::Worker)
    }

    fn event(&mut self, event: &Event) -> Result<(), CoreError> {
        let line = event.to_line().map_err(|error| CoreError::WorkerEvent {
            detail: error.to_string(),
        })?;
        self.empty = false;
        let written = self.events.write_all(line.as_bytes()).and_then(|()| {
            // What names a file or ends the run has to outlast a power cut; a step need not.
            if event.is_final() || matches!(event, Event::Checkpoint { .. } | Event::File { .. }) {
                flush_file_data(self.events)
            } else {
                Ok(())
            }
        });
        written.map_err(|error| CoreError::Worker(file_failure("writing the event file", &error)))
    }

    fn cancelled(&mut self) -> bool {
        self.state.is_cancelled()
    }
}
