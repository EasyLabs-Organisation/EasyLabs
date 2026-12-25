//! A whole run on a remote machine: send the worker and the project, start, follow the
//! events into a local copy, fetch the checkpoints.
//!
//! The functions work with any [`RemoteRuntime`] and keep no state of their own between
//! calls: everything needed to continue is in the [`RunPlan`] and in the local event file.
//! So after a crash of EasyLabs, [`follow_run`] with the same plan continues where the
//! local file ends.

use crate::{
    Cancel, CommandEnd, Flow, FollowSettings, Frame, Lane, MachineId, OutputLine, PlainCode,
    RemoteCommand, RemoteError, RemotePath, RemoteRuntime, ResourceSample, Transfer, cancel::pause,
    cancel_command, limits::Budget, parse_frame, start_command,
};
use easylabs_ir::{EngineInfo, Event, RunStatus};
use std::{
    fmt,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

/// A local file and where it goes on the machine.
///
/// The debug output of the values of this module leaves out every path, local or on the
/// machine, and the name of the run: a path may hold the name of an account or a folder of
/// this computer.
#[derive(Clone, PartialEq, Eq)]
pub struct Upload {
    /// The local file.
    pub local: PathBuf,
    /// Its path on the machine.
    pub remote: RemotePath,
}

/// Everything a run on a machine needs.
#[derive(Clone, PartialEq, Eq)]
pub struct RunPlan {
    /// The name of the run.
    pub run_id: String,
    /// A folder on the machine that belongs to this run alone, at least two levels below `/`:
    /// everything of the run lies in it, the worker too. It is made for the account alone,
    /// so that nobody else on a shared machine reads the files, and [`run_remote`] removes it
    /// again when the run never started.
    pub folder: RemotePath,
    /// The EasyLabs worker for Linux; it is made executable after the upload.
    pub worker: Upload,
    /// The other files: the project, the job file, data.
    pub files: Vec<Upload>,
    /// The job file on the machine (one of `files`).
    pub job: RemotePath,
    /// The folder of the run on the machine; checkpoint paths are relative to it.
    pub run_dir: RemotePath,
    /// The event file on the machine.
    pub events: RemotePath,
    /// The local copy of the event file.
    pub local_events: PathBuf,
    /// The local folder for checkpoints; they keep their path below the run folder.
    pub local_checkpoints: PathBuf,
    /// The folder below `run_dir` that every file an event names has to lie in, directly. An
    /// event that names another one is refused before anything is fetched. None lets the machine
    /// choose any place below `local_checkpoints`.
    pub only_in: Option<String>,
    /// The most bytes `local_checkpoints` may hold when the next checkpoint is fetched. The
    /// machine decides how many checkpoints it names, and each may be as large as
    /// [`RemoteLimits::max_transfer_bytes`](crate::RemoteLimits::max_transfer_bytes): this
    /// limit keeps them from filling the disk. Once it is reached, the next checkpoint ends
    /// the follow and the run goes on; the folder can grow past it by one checkpoint at most.
    pub max_checkpoint_bytes: u64,
    /// The most bytes a single file an event names can have. A larger one is refused before
    /// anything of it is fetched, if the runtime learns its size first
    /// ([`RemoteRuntime::limit_downloads`]), and the run is asked to stop. So is one that only
    /// does not fit the free space of the disk, but then the run goes on.
    pub max_file_bytes: u64,
    /// The rhythm of the follow command.
    pub follow: FollowSettings,
    /// How many broken connections in a row, without a new event in between, are
    /// repaired before the follow gives up.
    pub max_reconnects: u32,
    /// How long, after a cancel was sent, the follow waits for the run's last event.
    pub cancel_grace: Duration,
}

/// What a run is doing, for the interface and a log. It holds no free text: the files are
/// named by their place in the plan, the reasons are errors (see `closed.rs`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RunPhase {
    /// A file is being sent.
    Uploading {
        /// Which file: 0 for the worker, then 1 for the first of [`RunPlan::files`].
        index: usize,
    },
    /// The checksum of a sent file is compared on the machine.
    Verifying {
        /// Which file, counted as for [`RunPhase::Uploading`].
        index: usize,
    },
    /// The worker starts the run.
    Starting,
    /// The events are followed from a byte position of the event file.
    Following {
        /// The position.
        from: u64,
    },
    /// The connection broke and is made again.
    Reconnecting {
        /// The how-manieth time in a row.
        attempt: u32,
        /// What broke.
        cause: RemoteError,
    },
    /// A checkpoint, or another file the run made, is fetched.
    FetchingCheckpoint {
        /// The step of its event.
        step: u64,
    },
    /// The run was asked to stop; its last event is awaited.
    Cancelling,
    /// The follow has ended.
    Finished,
}

/// Receives what happens during a run. Every method does nothing unless overridden.
pub trait RunObserver {
    /// The run entered a phase.
    fn phase(&mut self, _phase: &RunPhase) {}
    /// A transfer moved on.
    fn transfer(&mut self, _transfer: &Transfer) {}
    /// The run computes with this engine: known before its first event, and told again after
    /// every new connection that brings events. Its texts come from the machine; they are one
    /// line each.
    fn engine(&mut self, _engine: &EngineInfo) {}
    /// A new event was written to the local event file. The file it names, if it names one, is
    /// there already.
    fn event(&mut self, _event: &Event) {}
    /// A measurement of the machine arrived.
    fn resources(&mut self, _sample: &ResourceSample) {}
    /// A line of output that is not meant for EasyLabs (warnings of the system or of
    /// Python): text of the machine, kept apart from errors and phases (see
    /// [`RemoteText`](crate::RemoteText)).
    fn output(&mut self, _line: &OutputLine) {}
}

/// How a follow ended.
#[derive(Clone, PartialEq)]
pub struct RunOutcome {
    /// What the event file says.
    pub status: RunStatus,
    /// The step of the last event.
    pub last_step: Option<u64>,
    /// The local checkpoint files, in the order of their events: the latest 1024 of them
    /// at most, each once.
    pub checkpoints: Vec<PathBuf>,
    /// How many older checkpoint files fell out of `checkpoints` to keep it at that size.
    /// Their files stay in the local folder for checkpoints, and their events in the
    /// local event file.
    pub checkpoints_dropped: u64,
    /// How often the connection was made again in all.
    pub reconnects: u32,
}

impl fmt::Debug for Upload {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("Upload { .. }")
    }
}

impl fmt::Debug for RunPlan {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("RunPlan")
            .field("files", &self.files.len())
            .field("max_checkpoint_bytes", &self.max_checkpoint_bytes)
            .field("follow", &self.follow)
            .field("max_reconnects", &self.max_reconnects)
            .field("cancel_grace", &self.cancel_grace)
            .finish_non_exhaustive()
    }
}

impl fmt::Debug for RunOutcome {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("RunOutcome")
            .field("status", &self.status)
            .field("last_step", &self.last_step)
            .field("checkpoints", &self.checkpoints.len())
            .field("checkpoints_dropped", &self.checkpoints_dropped)
            .field("reconnects", &self.reconnects)
            .finish()
    }
}

/// Runs a short command. It gets a time of its own, whatever it prints: a machine that
/// sends a line now and then must not be able to hold a run for ever.
fn execute_short(
    runtime: &mut dyn RemoteRuntime,
    machine: &MachineId,
    command: &RemoteCommand,
    what: &'static str,
    output: &mut dyn FnMut(OutputLine) -> Flow,
    cancel: &Cancel,
) -> Result<CommandEnd, RemoteError> {
    let limited = cancel.within(runtime.clock(), runtime.limits().short_command());
    match runtime.execute(machine, command, output, &limited) {
        Err(RemoteError::Cancelled) if !cancel.is_cancelled() => {
            Err(RemoteError::TimedOut { what })
        }
        result => result,
    }
}

/// Runs a short command of the worker and collects its frames; other lines go to the
/// observer. `what` names it if it takes too long.
fn frames_of(
    runtime: &mut dyn RemoteRuntime,
    machine: &MachineId,
    command: &RemoteCommand,
    what: &'static str,
    observer: &mut dyn RunObserver,
    cancel: &Cancel,
) -> Result<(Vec<Frame>, CommandEnd), RemoteError> {
    let mut frames = Vec::new();
    let mut failure = None;
    let mut budget = Budget::new(runtime.limits());
    let end = execute_short(
        runtime,
        machine,
        command,
        what,
        &mut |line| {
            if let Err(error) = budget.take(&line) {
                failure = Some(error);
                return Flow::Stop;
            }
            if let OutputLine::Stdout(text) = &line {
                match parse_frame(text.untrusted()) {
                    Ok(Some(frame)) => {
                        frames.push(frame);
                        return Flow::Continue;
                    }
                    Ok(None) => {}
                    Err(error) => {
                        failure = Some(error);
                        return Flow::Stop;
                    }
                }
            }
            observer.output(&line);
            Flow::Continue
        },
        cancel,
    );
    match failure {
        Some(error) => Err(error),
        None => Ok((frames, end?)),
    }
}

/// The error of an `error` frame of the worker: its code. Its message is text of the
/// machine and goes to the observer as output, never into the error.
pub(crate) fn worker_failure(
    code: &PlainCode,
    message: &crate::RemoteText,
    observer: &mut dyn RunObserver,
) -> RemoteError {
    if !message.is_empty() {
        observer.output(&OutputLine::Stderr(message.clone()));
    }
    RemoteError::Worker { code: code.clone() }
}

/// The first `error` frame as an error.
fn worker_error(frames: &[Frame], observer: &mut dyn RunObserver) -> Option<RemoteError> {
    frames.iter().find_map(|frame| match frame {
        Frame::Error { code, message } => Some(worker_failure(code, message, observer)),
        _ => None,
    })
}

/// Runs a short command of the system and returns its standard output.
fn system(
    runtime: &mut dyn RemoteRuntime,
    machine: &MachineId,
    program: &str,
    args: &[&str],
    cancel: &Cancel,
) -> Result<Vec<String>, RemoteError> {
    let command = RemoteCommand {
        program: program.to_owned(),
        args: args.iter().map(|arg| (*arg).to_owned()).collect(),
        lane: Lane::Control,
    };
    let mut lines = Vec::new();
    let mut budget = Budget::new(runtime.limits());
    let mut failure = None;
    let end = execute_short(
        runtime,
        machine,
        &command,
        "a command of the system on the machine",
        &mut |line| {
            if let Err(error) = budget.take(&line) {
                failure = Some(error);
                return Flow::Stop;
            }
            if let OutputLine::Stdout(text) = line {
                lines.push(text.untrusted().to_owned());
            }
            Flow::Continue
        },
        cancel,
    );
    if let Some(error) = failure {
        return Err(error);
    }
    match end? {
        CommandEnd::Exited { code: Some(0) } => Ok(lines),
        CommandEnd::Exited { code } => Err(RemoteError::CommandFailed {
            reason: "a command of the system failed",
            exit_code: code,
        }),
        CommandEnd::Stopped => Err(RemoteError::CommandFailed {
            reason: "a command of the system was stopped",
            exit_code: None,
        }),
    }
}

/// Sends one file and checks on the machine that it arrived unchanged.
fn send_checked(
    runtime: &mut dyn RemoteRuntime,
    machine: &MachineId,
    (index, upload): (usize, &Upload),
    observer: &mut dyn RunObserver,
    cancel: &Cancel,
) -> Result<(), RemoteError> {
    observer.phase(&RunPhase::Uploading { index });
    let sent = runtime.upload(
        machine,
        &upload.local,
        &upload.remote,
        &mut |transfer| observer.transfer(transfer),
        cancel,
    )?;
    observer.phase(&RunPhase::Verifying { index });
    // The same way to the checksum as the transfers use (on SSH: sha256sum or shasum).
    let found = runtime.checksum(machine, &upload.remote, cancel)?;
    if found != sent {
        return Err(RemoteError::ChecksumMismatch);
    }
    Ok(())
}

/// Checks that everything of the run lies in its folder: what is outside of it would be
/// readable for others, and would stay behind when the folder goes.
fn check_folder(plan: &RunPlan) -> Result<(), RemoteError> {
    let refused = |reason| Err(RemoteError::InvalidRemotePath { reason });
    if plan.folder.parent().is_none() {
        return refused("the folder of a run has to lie at least two levels below /");
    }
    let inside = |path: &RemotePath| {
        path.as_str()
            .strip_prefix(plan.folder.as_str())
            .is_some_and(|rest| rest.starts_with('/'))
    };
    let sent = std::iter::once(&plan.worker)
        .chain(&plan.files)
        .map(|upload| &upload.remote);
    if sent
        .chain([&plan.job, &plan.run_dir, &plan.events])
        .all(inside)
    {
        Ok(())
    } else {
        refused("every file of a run has to lie in the folder of the run")
    }
}

/// Makes the folder of the run for the account alone, sends the worker and the files of the
/// plan, checks each on the machine and makes the worker executable.
///
/// A failure leaves on the machine what was sent until then; [`run_remote`] removes it, any
/// other caller does so with [`remove_run`].
pub fn prepare_run(
    runtime: &mut dyn RemoteRuntime,
    machine: &MachineId,
    plan: &RunPlan,
    observer: &mut dyn RunObserver,
    cancel: &Cancel,
) -> Result<(), RemoteError> {
    check_folder(plan)?;
    make_folder(runtime, machine, plan, cancel)?;
    send_files(runtime, machine, plan, observer, cancel)
}

/// Makes the folder of the run, open to the account alone.
fn make_folder(
    runtime: &mut dyn RemoteRuntime,
    machine: &MachineId,
    plan: &RunPlan,
    cancel: &Cancel,
) -> Result<(), RemoteError> {
    let folder = plan.folder.as_str();
    system(
        runtime,
        machine,
        "mkdir",
        &["-p", "-m", "700", "--", folder],
        cancel,
    )
    .map(drop)
}

/// Removes the folder of the run, and everything in it, from the machine. End the run
/// first: this does not look at what runs.
///
/// # Errors
///
/// [`RemoteError::RemoteFileMissing`] if the folder is not there. Nothing was removed then, and
/// nobody knows where the folder is: its disk may be missing just now.
///
/// A connection that breaks during the removal is made again as the retry policy allows.
pub fn remove_run(
    runtime: &mut dyn RemoteRuntime,
    machine: &MachineId,
    plan: &RunPlan,
    cancel: &Cancel,
) -> Result<(), RemoteError> {
    // The command itself does not say that there was nothing to remove.
    if !has_folder(runtime, machine, plan, cancel)? {
        return Err(RemoteError::RemoteFileMissing);
    }
    let folder = plan.folder.as_str();
    let retry = runtime.limits().retry;
    let poll = runtime.limits().poll_interval;
    let mut attempt = 1;
    loop {
        match system(runtime, machine, "rm", &["-rf", "--", folder], cancel) {
            // The folder was there a moment ago. If only the answer was lost, or a slow disk took
            // longer than a silent command may, it goes all the same, and a later look would find
            // nothing to remove. The command does no harm twice.
            Err(error) if error.is_connection_problem() && attempt < retry.attempts => {
                pause(retry.delay(attempt), poll, cancel)?;
                attempt += 1;
            }
            removed => return removed.map(drop),
        }
    }
}

/// After `cause` kept a run from starting: removes what was sent, in a time of its own, also
/// after a cancel. If that fails, the error says that files stay on the machine.
fn remove_unstarted(
    runtime: &mut dyn RemoteRuntime,
    machine: &MachineId,
    plan: &RunPlan,
    cause: RemoteError,
) -> RemoteError {
    let clock = runtime.clock();
    let own = Cancel::with_deadline_on(Arc::clone(&clock), clock.now() + plan.cancel_grace);
    match remove_run(runtime, machine, plan, &own) {
        Ok(()) => cause,
        Err(_) => RemoteError::RunFilesLeft {
            cause: Box::new(cause),
        },
    }
}

fn send_files(
    runtime: &mut dyn RemoteRuntime,
    machine: &MachineId,
    plan: &RunPlan,
    observer: &mut dyn RunObserver,
    cancel: &Cancel,
) -> Result<(), RemoteError> {
    for upload in std::iter::once(&plan.worker).chain(&plan.files).enumerate() {
        send_checked(runtime, machine, upload, observer, cancel)?;
    }
    make_executable(runtime, machine, plan, cancel)
}

fn make_executable(
    runtime: &mut dyn RemoteRuntime,
    machine: &MachineId,
    plan: &RunPlan,
    cancel: &Cancel,
) -> Result<(), RemoteError> {
    let worker = plan.worker.remote.as_str();
    system(runtime, machine, "chmod", &["755", worker], cancel).map(drop)
}

/// Whether the worker of the run is on the machine, ready to be used. It is sent before
/// everything else, so without it the run was never started there, and nothing of it can be.
pub(crate) fn has_worker(
    runtime: &mut dyn RemoteRuntime,
    machine: &MachineId,
    plan: &RunPlan,
    cancel: &Cancel,
) -> Result<bool, RemoteError> {
    match make_executable(runtime, machine, plan, cancel) {
        // The command does not say why it failed.
        Err(RemoteError::CommandFailed {
            exit_code: Some(_), ..
        }) => match runtime.checksum(machine, &plan.worker.remote, cancel) {
            Ok(_) => Ok(true),
            Err(RemoteError::RemoteFileMissing) => Ok(false),
            Err(error) => Err(error),
        },
        made => made.map(|()| true),
    }
}

/// Whether the folder of the run is on the machine. Asked by giving it the rights it has.
pub(crate) fn has_folder(
    runtime: &mut dyn RemoteRuntime,
    machine: &MachineId,
    plan: &RunPlan,
    cancel: &Cancel,
) -> Result<bool, RemoteError> {
    check_folder(plan)?;
    let folder = plan.folder.as_str();
    match system(runtime, machine, "chmod", &["700", folder], cancel) {
        Ok(_) => Ok(true),
        Err(RemoteError::CommandFailed {
            exit_code: Some(_), ..
        }) => Ok(false),
        Err(error) => Err(error),
    }
}

/// Starts the run with the worker and returns the process id it reported.
pub fn start_run(
    runtime: &mut dyn RemoteRuntime,
    machine: &MachineId,
    plan: &RunPlan,
    observer: &mut dyn RunObserver,
    cancel: &Cancel,
) -> Result<u64, RemoteError> {
    observer.phase(&RunPhase::Starting);
    let command = start_command(&plan.worker.remote, &plan.job, &plan.events, &plan.run_dir);
    let what = "starting the run on the machine";
    let (frames, end) = frames_of(runtime, machine, &command, what, observer, cancel)?;
    if let Some(error) = worker_error(&frames, observer) {
        return Err(error);
    }
    frames
        .iter()
        .find_map(|frame| match frame {
            Frame::Started { pid } => Some(*pid),
            _ => None,
        })
        .ok_or_else(|| RemoteError::CommandFailed {
            reason: NO_START,
            exit_code: exit_code(end),
        })
}

/// Asks the run to stop. `true` if the worker passed the request on, `false` if the run
/// had already ended.
pub fn cancel_run(
    runtime: &mut dyn RemoteRuntime,
    machine: &MachineId,
    plan: &RunPlan,
    observer: &mut dyn RunObserver,
    cancel: &Cancel,
) -> Result<bool, RemoteError> {
    let command = cancel_command(&plan.worker.remote, &plan.run_dir);
    let what = "asking the run to stop";
    let (frames, end) = frames_of(runtime, machine, &command, what, observer, cancel)?;
    if let Some(error) = worker_error(&frames, observer) {
        return Err(error);
    }
    for frame in &frames {
        match frame {
            Frame::CancelSent => return Ok(true),
            Frame::NotRunning => return Ok(false),
            _ => {}
        }
    }
    Err(RemoteError::CommandFailed {
        reason: NO_STOP,
        exit_code: exit_code(end),
    })
}

/// What [`start_run`] says if the worker ended without the frame about the start.
const NO_START: &str = "the worker did not report a start";
/// What [`cancel_run`] says if the worker ended without an answer.
const NO_STOP: &str = "the worker did not answer the cancel";

/// Whether `error`, of [`start_run`] or [`cancel_run`], says that the worker ended by itself
/// without a word. It answers both always, also with a refusal, so if neither gets an answer, the
/// system there does not run it: it may not, or it cannot load it.
pub(crate) fn worker_was_silent(error: &RemoteError) -> bool {
    matches!(
        error,
        RemoteError::CommandFailed {
            reason,
            exit_code: Some(_),
        } if *reason == NO_START || *reason == NO_STOP
    )
}

/// The exit code of a command that ended by itself.
fn exit_code(end: CommandEnd) -> Option<i32> {
    match end {
        CommandEnd::Exited { code } => code,
        CommandEnd::Stopped => None,
    }
}

/// Prepares, starts and follows a run until it ends.
///
/// When the run never started (the upload failed or was cancelled, or the start failed and
/// the worker confirmed that nothing runs), the folder of the run is removed from the machine;
/// [`RemoteError::RunFilesLeft`] says that this failed, or that the folder was not found. After
/// a run that did start, the caller removes it with [`remove_run`] once it has everything.
///
/// The local event file must not exist yet or be empty: a file with events belongs to a
/// run that is continued with [`follow_run`]. It and the local checkpoint folder are made
/// ready before anything is sent, so that a local problem never shows only after the
/// start. When `cancel` is given while the run is followed, the run is asked to stop and
/// followed for up to [`RunPlan::cancel_grace`] more; the result is then an outcome with
/// [`RunStatus::Cancelled`]. A failure of this computer after the start leaves the run going;
/// its error, [`RemoteError::LocalFile`], does not say whether the run had started. Any other
/// failure after the start asks the run to stop and says whether that was confirmed
/// ([`RemoteError::RunStopped`], [`RemoteError::RunMayBeActive`]), see [`follow_run`]. With
/// [`Cancel::leave`] nothing is started while files are still being sent; from the start on the
/// run is let go of ([`RemoteError::LetGo`]).
pub fn run_remote(
    runtime: &mut dyn RemoteRuntime,
    machine: &MachineId,
    plan: &RunPlan,
    observer: &mut dyn RunObserver,
    cancel: &Cancel,
) -> Result<RunOutcome, RemoteError> {
    begin_run(runtime, machine, plan, observer, cancel)?;
    crate::follow::follow_run(runtime, machine, plan, observer, cancel)
}

/// The first half of [`run_remote`]: sends everything and starts the run, which is then to be
/// followed with [`follow_run`]. After an error nobody has to follow it, unless the error says
/// that the run may be going.
pub(crate) fn begin_run(
    runtime: &mut dyn RemoteRuntime,
    machine: &MachineId,
    plan: &RunPlan,
    observer: &mut dyn RunObserver,
    cancel: &Cancel,
) -> Result<(), RemoteError> {
    refuse_used_events(&plan.local_events)?;
    crate::local_events::LocalEvents::open(&plan.local_events, runtime.limits(), &plan.run_id)?;
    std::fs::create_dir_all(&plan.local_checkpoints).map_err(|error| {
        RemoteError::local("the local folder for checkpoints could not be made", &error)
    })?;
    check_folder(plan)?;
    make_folder(runtime, machine, plan, cancel)?;
    if let Err(error) = send_files(runtime, machine, plan, observer, cancel) {
        return Err(remove_unstarted(runtime, machine, plan, error));
    }
    if let Err(error) = start_run(runtime, machine, plan, observer, cancel) {
        // Whoever follows the run again finds out whether it began.
        if cancel.is_left() {
            return Err(RemoteError::LetGo);
        }
        // The worker may have started the run before the failure.
        let ended = stop_after(runtime, machine, plan, observer, cancel, error);
        return Err(match ended {
            // Nothing runs, and nothing was reported that a person could want to keep.
            RemoteError::RunStopped { .. } => remove_unstarted(runtime, machine, plan, ended),
            // The system did not run the worker at all, so there is no run either.
            RemoteError::RunMayBeActive { cause, stop }
                if worker_was_silent(&cause) && worker_was_silent(&stop) =>
            {
                remove_unstarted(runtime, machine, plan, *cause)
            }
            other => other,
        });
    }
    Ok(())
}

/// After `cause` broke off a started run: asks the run to stop, with
/// [`RunPlan::cancel_grace`] as its time on the clock of the runtime, and turns `cause`
/// into an error that says whether the stop was confirmed. Confirmed means that the worker
/// answered `not-running`, which it does only when the run has ended or can no longer begin
/// (see `worker.rs`): `cancel-sent` says only that the request arrived, so the request
/// is repeated until the run is gone or the time is up. A connection that broke too often
/// ([`RemoteError::GaveUp`]) is passed on as it is: the run survives broken connections
/// on purpose and is followed again later, and that error says so. The same holds for a run
/// that was let go of ([`RemoteError::LetGo`]); a [`Cancel::leave`] also ends the wait here.
pub(crate) fn stop_after(
    runtime: &mut dyn RemoteRuntime,
    machine: &MachineId,
    plan: &RunPlan,
    observer: &mut dyn RunObserver,
    cancel: &Cancel,
    cause: RemoteError,
) -> RemoteError {
    if matches!(
        cause,
        RemoteError::GaveUp { .. }
            | RemoteError::LetGo
            | RemoteError::RunStopped { .. }
            | RemoteError::RunMayBeActive { .. }
    ) {
        return cause;
    }
    match stop_run(runtime, machine, plan, observer, cancel) {
        Ok(()) => RemoteError::RunStopped {
            cause: Box::new(cause),
        },
        Err(stop) => RemoteError::RunMayBeActive {
            cause: Box::new(cause),
            stop: Box::new(stop),
        },
    }
}

/// Asks the run to stop until the worker says that it is not running, for
/// [`RunPlan::cancel_grace`] at most or until the run is let go of with `cancel`.
pub(crate) fn stop_run(
    runtime: &mut dyn RemoteRuntime,
    machine: &MachineId,
    plan: &RunPlan,
    observer: &mut dyn RunObserver,
    cancel: &Cancel,
) -> Result<(), RemoteError> {
    observer.phase(&RunPhase::Cancelling);
    let deadline = cancel.last_wait(runtime.clock(), plan.cancel_grace);
    let poll = runtime.limits().poll_interval;
    while cancel_run(runtime, machine, plan, observer, &deadline)? {
        if crate::cancel::pause(poll, poll, &deadline).is_err() {
            return Err(RemoteError::TimedOut {
                what: "waiting for the run to end after it was asked to stop",
            });
        }
    }
    Ok(())
}

fn refuse_used_events(path: &Path) -> Result<(), RemoteError> {
    match std::fs::metadata(path) {
        Ok(meta) if meta.len() > 0 => Err(RemoteError::LocalFile {
            reason: "the local event file already holds events; continue that run with follow_run",
            kind: None,
        }),
        _ => Ok(()),
    }
}
