//! Following a run: the events of the machine into the local copy, the checkpoints into
//! the local folder, through broken connections and a cancel.

use crate::{
    Cancel, CommandEnd, EndReason, Flow, Frame, MachineId, OutputLine, RemoteError, RemoteRuntime,
    RunObserver, RunOutcome, RunPhase, RunPlan,
    cancel::pause,
    error_code::DOWNLOAD_TOO_LARGE,
    follow_command,
    limits::REMEMBERED_CHECKPOINTS,
    local_events::{LocalEvents, checkpoint_present, event_of_line},
    parse_frame,
    partial::PARTIAL_NAMES,
    remote_path::{MAX_ARGUMENT_BYTES, check_relative},
    run::{cancel_run, stop_after, worker_failure},
};
use easylabs_ir::{Event, PathError, RunStatus};
use std::{
    collections::{HashSet, VecDeque},
    path::{Path, PathBuf},
};

/// The local file of the checkpoint `file` (a path the machine named) below `folder`.
///
/// Refused are names that Windows would read as something else (devices such as `CON`,
/// a part that ends in a dot or a space, short 8.3 names), names of partial copies
/// (`.part`, `.part.id`, which a download writes next to its target) and any part below
/// `folder` that is a link or junction: nothing is written outside the run folder.
pub(crate) fn local_checkpoint(folder: &Path, file: &str) -> Result<PathBuf, RemoteError> {
    check_relative(file)?;
    let name = file.rsplit('/').next().unwrap_or(file).to_ascii_lowercase();
    // These endings cover every name of a partial copy.
    if name.ends_with(".part") || name.ends_with(".part.id") {
        return Err(RemoteError::InvalidRemotePath {
            reason: "a checkpoint may not end in .part or .part.id, the names of partial copies",
        });
    }
    std::fs::create_dir_all(folder).map_err(|error| {
        RemoteError::local("the local folder for checkpoints could not be made", &error)
    })?;
    // The file and the partial copies a download may write next to it, with their records.
    let next_to_it = PARTIAL_NAMES
        .iter()
        .flat_map(|(part, record)| [*part, *record]);
    for suffix in std::iter::once("").chain(next_to_it) {
        let path = format!("{file}{suffix}");
        easylabs_ir::resolve_in_project(folder, &path, MAX_ARGUMENT_BYTES).map_err(|error| {
            match error {
                // The machine chose the name.
                PathError::Invalid { .. } => RemoteError::InvalidRemotePath {
                    reason: "an event names a file whose name Windows reads as something else",
                },
                _ => RemoteError::LocalFile {
                    reason: "the checkpoint file would not lie in the local folder for checkpoints, a part of its path is a link or a junction, or the folder cannot be looked at",
                    kind: None,
                },
            }
        })?;
    }
    Ok(folder.join(file))
}

/// Refuses a file that does not lie directly in the folder `only_in`, if there is one.
fn check_place(only_in: Option<&str>, file: &str) -> Result<(), RemoteError> {
    let Some(folder) = only_in else {
        return Ok(());
    };
    let name = file
        .strip_prefix(folder)
        .and_then(|rest| rest.strip_prefix('/'));
    match name {
        Some(name) if !name.is_empty() && !name.contains('/') => Ok(()),
        _ => Err(RemoteError::InvalidRemotePath {
            reason: "an event names a file outside of the folder a run saves its files in",
        }),
    }
}

/// The local checkpoint files of a follow, each once, in the order of their events: the
/// latest [`REMEMBERED_CHECKPOINTS`] of them, so that a machine that names new files
/// without end cannot fill the memory.
#[derive(Default)]
struct Fetched {
    order: VecDeque<PathBuf>,
    seen: HashSet<PathBuf>,
    /// How many fell out of `order`.
    dropped: u64,
}

impl Fetched {
    fn add(&mut self, path: PathBuf) {
        if !self.seen.insert(path.clone()) {
            return;
        }
        self.order.push_back(path);
        if self.order.len() > REMEMBERED_CHECKPOINTS
            && let Some(oldest) = self.order.pop_front()
        {
            self.seen.remove(&oldest);
            self.dropped = self.dropped.saturating_add(1);
        }
    }
}

/// An event that names a file (a checkpoint, or another file of the run) waiting for that
/// file. The line is saved in the local event file only after the file is fetched and
/// checked: were it saved first, a follow after a crash would start behind it and never fetch
/// the file.
struct Checkpoint {
    step: u64,
    file: String,
    sha256: String,
    line: String,
    event: Event,
}

/// What one follow command brought.
struct Session<'a> {
    local: &'a mut LocalEvents,
    observer: &'a mut dyn RunObserver,
    checkpoint: Option<Checkpoint>,
    /// The worker reported the end of the follow.
    ended: bool,
    failure: Option<RemoteError>,
    progressed: bool,
    /// The local folder for checkpoints.
    local_checkpoints: &'a Path,
    /// The folder a file has to lie in, if there is one ([`RunPlan::only_in`]).
    only_in: Option<&'a str>,
    /// Checkpoints that were already there with the right checksum.
    present: &'a mut Fetched,
    cancel: &'a Cancel,
}

impl Session<'_> {
    fn line(&mut self, line: OutputLine) -> Flow {
        let OutputLine::Stdout(text) = &line else {
            self.observer.output(&line);
            return Flow::Continue;
        };
        match parse_frame(text.untrusted()) {
            Ok(Some(frame)) => self.frame(frame),
            Ok(None) => {
                self.observer.output(&line);
                Flow::Continue
            }
            Err(error) => self.fail(error),
        }
    }

    fn fail(&mut self, error: RemoteError) -> Flow {
        self.failure = Some(error);
        Flow::Stop
    }

    fn frame(&mut self, frame: Frame) -> Flow {
        match frame {
            Frame::Event { end, line } => match self.event(end, &line) {
                Ok(flow) => flow,
                Err(error) => self.fail(error),
            },
            Frame::Engine(engine) => {
                self.observer.engine(&engine);
                Flow::Continue
            }
            Frame::Resources(sample) => {
                self.observer.resources(&sample);
                Flow::Continue
            }
            Frame::End { offset, reason } => {
                if offset != self.local.offset {
                    return self.fail(RemoteError::protocol(
                        "the follow ended at another byte than the local copy",
                    ));
                }
                let is_final = self.local.last().is_some_and(Event::is_final);
                if is_final != (reason == EndReason::Final) {
                    let detail = if is_final {
                        "the worker reports that the run ended without a final event, but the last event is final"
                    } else {
                        "the worker reports the final event, but the last event is not final"
                    };
                    let error = self.local.contradiction(detail);
                    return self.fail(error);
                }
                self.ended = true;
                Flow::Continue
            }
            Frame::Error { code, message } => {
                let error = worker_failure(&code, &message, &mut *self.observer);
                self.fail(error)
            }
            Frame::Beat { .. } | Frame::Started { .. } | Frame::CancelSent | Frame::NotRunning => {
                Flow::Continue
            }
        }
    }

    /// Checks a line against the local copy, appends it and passes its event on. A
    /// checkpoint stops the follow so that it is fetched before more events come.
    fn event(&mut self, end: u64, line: &str) -> Result<Flow, RemoteError> {
        let length = u64::try_from(line.len())
            .unwrap_or(u64::MAX)
            .saturating_add(1);
        if end != self.local.offset.saturating_add(length) {
            return Err(RemoteError::protocol(
                "an event line does not end where the local copy and the line say",
            ));
        }
        let event = event_of_line(line)?;
        self.local.check(&event)?;
        if let Event::Checkpoint { step, file, sha256 }
        | Event::File {
            step, file, sha256, ..
        } = &event
        {
            check_place(self.only_in, file)?;
            // A checkpoint fetched before (the follow is continued after a crash) is not
            // fetched again, and the follow goes on.
            let local = local_checkpoint(self.local_checkpoints, file)?;
            if checkpoint_present(&local, sha256, self.cancel)? {
                self.present.add(local);
            } else {
                self.checkpoint = Some(Checkpoint {
                    step: *step,
                    file: file.clone(),
                    sha256: sha256.clone(),
                    line: line.to_owned(),
                    event,
                });
                return Ok(Flow::Stop);
            }
        }
        self.local.append(line, event.clone())?;
        self.progressed = true;
        self.observer.event(&event);
        Ok(Flow::Continue)
    }
}

/// The bytes of all files below `folder`; 0 if there is no such folder. Links are not
/// followed.
pub(crate) fn folder_bytes(folder: &Path) -> std::io::Result<u64> {
    let mut bytes = 0u64;
    let mut open = vec![folder.to_path_buf()];
    while let Some(folder) = open.pop() {
        let entries = match std::fs::read_dir(&folder) {
            Err(error) if easylabs_ir::nothing_at(&folder, &error) => continue,
            entries => entries?,
        };
        for entry in entries {
            let entry = entry?;
            // Does not follow a link.
            let kind = entry.file_type()?;
            if kind.is_dir() {
                open.push(entry.path());
            } else if kind.is_file() {
                bytes = bytes.saturating_add(entry.metadata()?.len());
            }
        }
    }
    Ok(bytes)
}

/// The error for the next file of a run that has no room here. The run is as healthy as before.
fn no_room() -> RemoteError {
    RemoteError::LocalFile {
        reason: "there is no room on this computer for the next file of the run",
        kind: None,
    }
}

/// Fetches a checkpoint into the local folder, unless it is there already. `held` counts
/// the bytes of that folder.
fn fetch_checkpoint(
    runtime: &mut dyn RemoteRuntime,
    machine: &MachineId,
    plan: &RunPlan,
    checkpoint: &Checkpoint,
    held: &mut u64,
    observer: &mut dyn RunObserver,
    cancel: &Cancel,
) -> Result<PathBuf, RemoteError> {
    let local = local_checkpoint(&plan.local_checkpoints, &checkpoint.file)?;
    if checkpoint_present(&local, &checkpoint.sha256, cancel)? {
        return Ok(local);
    }
    if *held >= plan.max_checkpoint_bytes {
        return Err(no_room());
    }
    if let Some(parent) = local.parent() {
        std::fs::create_dir_all(parent).map_err(|error| {
            RemoteError::local("the local folder of a checkpoint could not be made", &error)
        })?;
    }
    observer.phase(&RunPhase::FetchingCheckpoint {
        step: checkpoint.step,
    });
    // What an earlier try fetched is on the disk already. A disk that does not say how much
    // room it has is found to be full by the write.
    let begun: u64 = PARTIAL_NAMES
        .iter()
        .filter_map(|(part, _)| {
            let part = plan
                .local_checkpoints
                .join(format!("{}{part}", checkpoint.file));
            std::fs::metadata(part).ok()
        })
        .map(|meta| meta.len())
        .sum();
    let room = easylabs_core::free_disk_bytes(&plan.local_checkpoints)
        .map_or(u64::MAX, |free| free.saturating_add(begun));
    runtime.limit_downloads(plan.max_file_bytes.min(room));
    let remote = plan.run_dir.join(&checkpoint.file)?;
    let fetched = runtime.download(
        machine,
        &remote,
        &local,
        Some(&checkpoint.sha256),
        &mut |transfer| observer.transfer(transfer),
        cancel,
    );
    match fetched {
        Ok(_) => {}
        // A file of the run may be larger than the room here, so its size alone says nothing
        // against the run.
        Err(RemoteError::Transfer { reason })
            if reason == DOWNLOAD_TOO_LARGE && room < plan.max_file_bytes =>
        {
            return Err(no_room());
        }
        Err(error) => return Err(error),
    }
    let size = std::fs::metadata(&local).map_or(0, |meta| meta.len());
    *held = held.saturating_add(size);
    Ok(local)
}

/// Follows a run that was started, from where the local event file ends, until the
/// worker reports its end.
///
/// Broken connections are made again; [`RunPlan::max_reconnects`] in a row without a new
/// event end the follow with [`RemoteError::GaveUp`]. A machine that does not let this
/// computer in again (its key or the login is refused) and a checkpoint whose download
/// broke off count as broken connections too: they say nothing about the run, so they do
/// not end it. When `cancel` is given, the run is asked to stop and followed for up to
/// [`RunPlan::cancel_grace`] more, measured on the [`clock`](RemoteRuntime::clock) of the
/// runtime. With [`Cancel::leave`] the follow ends at once with [`RemoteError::LetGo`] and the
/// run is not touched, also when it was asked to stop before. A cancel that comes only once the
/// worker has said that the run is over, and everything of it is here, has nothing left to stop:
/// the follow ends as it would have without it.
///
/// A failure of this computer (a local file cannot be read or written, or there is no room for
/// a checkpoint) says nothing about the run either: the follow ends with that error,
/// [`RemoteError::LocalFile`], and the run goes on, unless it was asked to stop.
///
/// Any other failure (a damaged checkpoint, an answer that does not fit) asks the run to stop:
/// the result is [`RemoteError::RunStopped`] when the worker confirmed it, else
/// [`RemoteError::RunMayBeActive`], which says that the run may still use the machine.
/// Only [`RemoteError::GaveUp`], [`RemoteError::LetGo`] and [`RemoteError::LocalFile`] leave the
/// run going, so that it can be followed again.
pub fn follow_run(
    runtime: &mut dyn RemoteRuntime,
    machine: &MachineId,
    plan: &RunPlan,
    observer: &mut dyn RunObserver,
    cancel: &Cancel,
) -> Result<RunOutcome, RemoteError> {
    follow(runtime, machine, plan, observer, cancel).map_err(|cause| match cause {
        // Whatever was going on broke off for it.
        RemoteError::Cancelled if cancel.is_left() => RemoteError::LetGo,
        cause if cause.is_failure_here() && !cancel.stops() => cause,
        cause => stop_after(runtime, machine, plan, observer, cancel, cause),
    })
}

fn follow(
    runtime: &mut dyn RemoteRuntime,
    machine: &MachineId,
    plan: &RunPlan,
    observer: &mut dyn RunObserver,
    cancel: &Cancel,
) -> Result<RunOutcome, RemoteError> {
    let mut local = LocalEvents::open(&plan.local_events, runtime.limits(), &plan.run_id)?;
    let retry = runtime.limits().retry;
    let poll = runtime.limits().poll_interval;
    let mut outcome = RunOutcome {
        status: RunStatus::Incomplete,
        last_step: None,
        checkpoints: Vec::new(),
        checkpoints_dropped: 0,
        reconnects: 0,
    };
    let mut fetched = Fetched::default();
    let mut held = folder_bytes(&plan.local_checkpoints).map_err(|error| {
        RemoteError::local("the local folder for checkpoints could not be read", &error)
    })?;
    let mut in_a_row = 0;
    let mut cancelling: Option<Cancel> = None;
    loop {
        if cancel.is_left() {
            return Err(RemoteError::LetGo);
        }
        if cancelling.is_none() && cancel.is_cancelled() {
            observer.phase(&RunPhase::Cancelling);
            let fresh = cancel.last_wait(runtime.clock(), plan.cancel_grace);
            cancel_run(runtime, machine, plan, observer, &fresh)?;
            cancelling = Some(fresh);
        }
        let active = cancelling.as_ref().unwrap_or(cancel);
        observer.phase(&RunPhase::Following { from: local.offset });
        let command = follow_command(
            &plan.worker.remote,
            &plan.events,
            local.offset,
            &plan.follow,
        );
        let mut session = Session {
            local: &mut local,
            observer: &mut *observer,
            checkpoint: None,
            ended: false,
            failure: None,
            progressed: false,
            local_checkpoints: &plan.local_checkpoints,
            only_in: plan.only_in.as_deref(),
            present: &mut fetched,
            cancel: active,
        };
        let result = runtime.execute(machine, &command, &mut |line| session.line(line), active);
        let Session {
            checkpoint,
            ended,
            failure,
            progressed,
            ..
        } = session;
        if let Some(error) = failure {
            return Err(error);
        }
        if progressed {
            in_a_row = 0;
        }
        let error = if let Some(checkpoint) = checkpoint {
            let fetch = fetch_checkpoint(
                runtime,
                machine,
                plan,
                &checkpoint,
                &mut held,
                observer,
                active,
            );
            match fetch {
                Ok(path) => {
                    fetched.add(path);
                    local.append(&checkpoint.line, checkpoint.event.clone())?;
                    observer.event(&checkpoint.event);
                    in_a_row = 0;
                    continue;
                }
                // A cancel during the download: the top of the loop asks the run to
                // stop; the checkpoint line was not saved and comes again.
                Err(RemoteError::Cancelled)
                    if cancel.is_left() || (cancelling.is_none() && cancel.is_cancelled()) =>
                {
                    continue;
                }
                Err(RemoteError::Cancelled) if cancelling.is_some() => {
                    return Err(RemoteError::TimedOut {
                        what: "fetching a checkpoint while the cancelled run ends",
                    });
                }
                // The checkpoint line was not saved, so it comes again and the partial copy
                // is continued.
                Err(error) if error.is_break() => error,
                Err(error) => return Err(error),
            }
        } else if ended {
            // The signal may come while the connection still closes; the command then ends as
            // cancelled, although it had said everything.
            let stopped_late = matches!(result, Err(RemoteError::Cancelled)) && !cancel.is_left();
            if let Err(error) = &result
                && !stopped_late
                && !error.is_break()
            {
                return Err(error.clone());
            }
            // `end final` and `end gone` differ only in whether the last event is final.
            outcome.status = match local.last() {
                Some(Event::Finished { .. }) => RunStatus::Finished,
                Some(Event::Failed { .. }) => RunStatus::Failed,
                Some(Event::Cancelled { .. }) => RunStatus::Cancelled,
                _ => RunStatus::Incomplete,
            };
            outcome.last_step = local.last().map(Event::step);
            outcome.checkpoints_dropped = fetched.dropped;
            outcome.checkpoints = fetched.order.into();
            observer.phase(&RunPhase::Finished);
            return Ok(outcome);
        } else {
            match result {
                Ok(CommandEnd::Exited { .. }) => {
                    return Err(RemoteError::protocol(
                        "the follow command of the worker ended without an end frame",
                    ));
                }
                Ok(CommandEnd::Stopped) => continue,
                Err(RemoteError::Cancelled)
                    if cancel.is_left() || (cancelling.is_none() && cancel.is_cancelled()) =>
                {
                    continue;
                }
                Err(RemoteError::Cancelled) if cancelling.is_some() => {
                    return Err(RemoteError::TimedOut {
                        what: "waiting for the cancelled run to write its last event",
                    });
                }
                Err(error) if error.is_break() => error,
                Err(error) => return Err(error),
            }
        };
        in_a_row += 1;
        outcome.reconnects = outcome.reconnects.saturating_add(1);
        if in_a_row > plan.max_reconnects {
            return Err(RemoteError::GaveUp {
                reconnects: in_a_row,
                last: Box::new(error),
            });
        }
        observer.phase(&RunPhase::Reconnecting {
            attempt: in_a_row,
            cause: error,
        });
        // A cancel during the pause is handled at the top of the loop.
        let _ = pause(
            retry.delay(in_a_row),
            poll,
            cancelling.as_ref().unwrap_or(cancel),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::local_checkpoint;

    /// Makes `link` a link to the folder `target`: a junction on Windows (no rights
    /// needed), a symbolic link elsewhere, judged by its result.
    fn folder_link(link: &std::path::Path, target: &std::path::Path) {
        easylabs_ir::test_links::link_folder(link, target);
    }

    #[test]
    fn a_link_in_place_of_the_partial_copy_of_a_checkpoint_is_refused() {
        let dir =
            std::env::temp_dir().join(format!("easylabs-remote-part-link-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let folder = dir.join("checkpoints");
        let outside = dir.join("outside");
        std::fs::create_dir_all(&folder).expect("folder");
        std::fs::create_dir_all(&outside).expect("outside");
        for name in [
            "step-1.bin.part",
            "step-1.bin.part.id",
            "step-1.bin.easylabs.part",
            "step-1.bin.easylabs.part.id",
        ] {
            folder_link(&folder.join(name), &outside);
            let error = local_checkpoint(&folder, "step-1.bin").expect_err(name);
            assert_eq!(error.code(), "EL-REMOTE-033", "{name}: {error}");
            easylabs_ir::test_links::remove_link(&folder.join(name));
        }
        assert!(local_checkpoint(&folder, "step-1.bin").is_ok());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
