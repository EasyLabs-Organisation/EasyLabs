//! Computing a segment of a run of the core on a machine.
//!
//! On the machine every segment has a folder of its own below the working folder:
//!
//! ```text
//! <working folder>/<place of the segment>/
//!     easylabs-worker      the worker
//!     order.json           what it is to compute
//!     project/             the files of the project the run needs, where the project has them
//!         runs/<run>/      the folder of the run, with the events and what the run saves
//! ```
//!
//! The folder goes once the run is over and everything it reported is here. It stays while the
//! run may still compute, and after a run that was stopped because something of it did not fit:
//! it then holds what was not fetched, until the user has it removed. A folder that is to go and
//! is not found counts as being there still: its disk may be missing just now, or this is another
//! machine.
//!
//! What fails on this computer, such as writing to a full disk, says nothing about the run. Once
//! the run has begun, it goes on there then, and whoever connects again takes it up.

use super::{
    MachineError,
    limits::{CANCEL_GRACE, FOLLOW, MAX_RECONNECTS},
    report::{Reporter, signal_of},
};
use crate::{
    Cancel, MachineId, RemoteError, RemotePath, RemoteRuntime, RunOutcome, RunPlan, Upload,
    follow::folder_bytes,
    follow_run,
    local_events::event_of_line,
    remove_run,
    run::{begin_run, has_folder, has_worker, stop_run, worker_was_silent},
};
use easylabs_core::{AwayEnd, AwayLink, AwaySegment, Elsewhere, Failure, Left, MachineNews};
use easylabs_ir::Hardware;
use std::{
    fmt,
    path::{Path, PathBuf},
};

/// A machine that computes segments of runs for the core.
pub struct RemoteMachine {
    name: String,
    /// The identifier of the connection.
    connection: String,
    hardware: Hardware,
    runtime: Box<dyn RemoteRuntime>,
    /// The machine as the runtime names it.
    id: MachineId,
    /// The folder on the machine that holds the folders of the segments.
    work_dir: RemotePath,
    /// The worker for the machine, on this computer.
    worker: PathBuf,
}

impl fmt::Debug for RemoteMachine {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("RemoteMachine")
            .field("name", &self.name)
            .field("hardware", &self.hardware)
            .finish_non_exhaustive()
    }
}

/// How a machine is done after `error`, with `left` there.
fn failed(error: impl Into<MachineError>, left: Left) -> AwayEnd {
    let error: MachineError = error.into();
    AwayEnd {
        failure: Some(Failure::from(&error)),
        left,
    }
}

/// The size of the worker for other machines in the file `worker`: it goes to the machine with
/// every segment.
///
/// # Errors
///
/// [`MachineError::WorkerMissing`] if it is not there: then nothing can be computed on another
/// machine, but a run that is there already can be followed.
pub fn worker_size(worker: &Path) -> Result<u64, MachineError> {
    match std::fs::metadata(worker) {
        Ok(meta) if meta.is_file() => Ok(meta.len()),
        _ => Err(MachineError::WorkerMissing),
    }
}

/// Whether the local copy of the events ends with the end of the run.
fn has_the_end(plan: &RunPlan) -> bool {
    let Ok(text) = std::fs::read_to_string(&plan.local_events) else {
        return false;
    };
    text.lines()
        .last()
        .and_then(|line| event_of_line(line).ok())
        .is_some_and(|event| event.is_final())
}

/// Whether the local copy of the events holds any.
fn has_events(plan: &RunPlan) -> bool {
    std::fs::metadata(&plan.local_events).is_ok_and(|meta| meta.len() > 0)
}

/// What is left on the machine of the run of `plan`, as far as this computer knows without
/// asking there: the run may still compute, unless the copy of its events here has its end.
fn left_unasked(plan: &RunPlan) -> Left {
    if has_the_end(plan) {
        Left::Files
    } else {
        Left::Run
    }
}

impl RemoteMachine {
    /// The machine `id` of `runtime`, which has `hardware` and the working folder `work_dir`,
    /// under the name `name` the user gave it. `worker` is the worker for it on this computer.
    /// Its connection has no identifier until [`RemoteMachine::with_connection`] gives it one.
    pub fn new(
        name: String,
        hardware: Hardware,
        runtime: Box<dyn RemoteRuntime>,
        id: MachineId,
        work_dir: RemotePath,
        worker: PathBuf,
    ) -> Self {
        Self {
            name,
            connection: String::new(),
            hardware,
            runtime,
            id,
            work_dir,
            worker,
        }
    }

    /// The machine with the identifier `connection` for its connection.
    pub fn with_connection(mut self, connection: String) -> Self {
        self.connection = connection;
        self
    }

    /// The plan for `segment`.
    fn plan(&self, segment: &AwaySegment) -> Result<RunPlan, MachineError> {
        let folder = self.work_dir.join(&segment.place)?;
        let project = folder.join("project")?;
        // The path of a file on the machine is the one inside the project, so its names have
        // to be ones every shell reads as they are.
        let on_machine = |file: &str| {
            project.join(file).map_err(|_| MachineError::FileName {
                file: file.to_owned(),
            })
        };
        let run_dir = on_machine(&segment.run_folder)?;
        let job = folder.join("order.json")?;
        let mut files = vec![Upload {
            local: segment.order.clone(),
            remote: job.clone(),
        }];
        for part in &segment.files {
            files.push(Upload {
                local: part.local.clone(),
                remote: on_machine(&part.file)?,
            });
        }
        let held = folder_bytes(&segment.run_path).map_err(|error| {
            RemoteError::local("the local folder of the run could not be read", &error)
        })?;
        Ok(RunPlan {
            run_id: segment.run_id.clone(),
            worker: Upload {
                local: self.worker.clone(),
                remote: folder.join("easylabs-worker")?,
            },
            files,
            job,
            events: run_dir.join("events.jsonl")?,
            run_dir,
            folder,
            local_events: segment.events_copy.clone(),
            local_checkpoints: segment.run_path.clone(),
            only_in: Some(segment.staging_folder.clone()),
            max_checkpoint_bytes: held.saturating_add(segment.max_bytes),
            // The worker has every file it saves in memory first, so none can be larger than the
            // memory of the machine; twice that leaves room for how it is measured.
            max_file_bytes: self.hardware.memory_mib.saturating_mul(2 * 1024 * 1024),
            follow: FOLLOW,
            max_reconnects: MAX_RECONNECTS,
            cancel_grace: CANCEL_GRACE,
        })
    }

    /// Removes the folder of the segment, in a time of its own.
    fn remove(
        &mut self,
        plan: &RunPlan,
        link: &AwayLink,
        cancel: &Cancel,
    ) -> Result<(), RemoteError> {
        link.news(MachineNews::Clearing);
        let limit = self.runtime.limits().short_command();
        let own = cancel.last_wait(self.runtime.clock(), limit);
        remove_run(&mut *self.runtime, &self.id, plan, &own)
    }

    /// What is left on the machine after its folder was to be removed.
    fn left_after_removal(&mut self, plan: &RunPlan, link: &AwayLink, cancel: &Cancel) -> Left {
        match self.remove(plan, link, cancel) {
            Ok(()) => Left::Nothing,
            Err(_) => Left::Files,
        }
    }

    /// How the machine is done with the segment of `plan` after `result`. `began` says whether
    /// the run has begun there.
    fn done(
        &mut self,
        plan: &RunPlan,
        began: bool,
        result: Result<RunOutcome, RemoteError>,
        link: &AwayLink,
        cancel: &Cancel,
    ) -> AwayEnd {
        let error = match result {
            // Every event and every file it names are here. They go there only once the core has
            // taken them too.
            Ok(_) => {
                return AwayEnd {
                    failure: None,
                    left: if link.all_taken() {
                        self.left_after_removal(plan, link, cancel)
                    } else {
                        Left::Files
                    },
                };
            }
            Err(error) => error,
        };
        let left = match &error {
            RemoteError::LetGo
            | RemoteError::GaveUp { .. }
            | RemoteError::RunMayBeActive { .. } => Left::Run,
            // Nobody asked the run to stop.
            error if began && error.is_failure_here() => Left::Run,
            RemoteError::RunFilesLeft { .. } => Left::Files,
            RemoteError::RunStopped { .. } if has_events(plan) => Left::Files,
            RemoteError::RunStopped { .. } => {
                if self.may_have_begun(plan, cancel) {
                    // What it computed while nobody followed it is there only. Files alone would
                    // be removed by the next connection.
                    Left::Run
                } else {
                    self.left_after_removal(plan, link, cancel)
                }
            }
            // Before the start, and what was sent until then is gone again.
            _ => Left::Nothing,
        };
        failed(error, left)
    }

    /// Whether the run of `plan` may have begun on the machine. Its event file is there from
    /// the start on, and goes again only if nothing began. A machine that does not say whether
    /// the file is there rules nothing out.
    fn may_have_begun(&mut self, plan: &RunPlan, cancel: &Cancel) -> bool {
        let limit = self.runtime.limits().checksum_timeout;
        let own = cancel.last_wait(self.runtime.clock(), limit);
        let found = self.runtime.checksum(&self.id, &plan.events, &own);
        !matches!(found, Err(RemoteError::RemoteFileMissing))
    }

    /// Whether the run of `plan` can have been started: its worker is there. This is asked also
    /// for a run that is to stop, but not for one that is let go of.
    fn was_sent(&mut self, plan: &RunPlan, cancel: &Cancel) -> Result<bool, RemoteError> {
        let limit = self.runtime.limits().checksum_timeout;
        let own = cancel.last_wait(self.runtime.clock(), limit);
        has_worker(&mut *self.runtime, &self.id, plan, &own)
    }

    /// Whether the folder of the run of `plan` is on the machine.
    fn is_there(&mut self, plan: &RunPlan, cancel: &Cancel) -> Result<bool, RemoteError> {
        let limit = self.runtime.limits().short_command();
        let own = cancel.last_wait(self.runtime.clock(), limit);
        has_folder(&mut *self.runtime, &self.id, plan, &own)
    }
}

impl Elsewhere for RemoteMachine {
    fn name(&self) -> &str {
        &self.name
    }

    fn connection(&self) -> &str {
        &self.connection
    }

    fn hardware(&self) -> Hardware {
        self.hardware
    }

    fn compute(&mut self, segment: &AwaySegment, link: &AwayLink) -> AwayEnd {
        link.news(MachineNews::Connecting);
        let cancel = signal_of(link);
        let plan = match worker_size(&self.worker).and_then(|_| self.plan(segment)) {
            Ok(plan) => plan,
            Err(error) => return failed(error, Left::Nothing),
        };
        let mut reporter = Reporter::new(link, &cancel, &plan);
        let runtime = &mut *self.runtime;
        let begun = begin_run(runtime, &self.id, &plan, &mut reporter, &cancel);
        let began = begun.is_ok();
        let result =
            begun.and_then(|()| follow_run(runtime, &self.id, &plan, &mut reporter, &cancel));
        // If the worker had said anything, the error would tell what became of the run.
        let silent = match &result {
            Err(RemoteError::RunFilesLeft { cause }) => worker_was_silent(cause),
            Err(error) => worker_was_silent(error),
            Ok(_) => false,
        };
        let end = self.done(&plan, began, result, link, &cancel);
        if silent {
            return failed(MachineError::WorkerDoesNotRun, end.left);
        }
        end
    }

    fn rejoin(&mut self, segment: &AwaySegment, link: &AwayLink) -> AwayEnd {
        link.news(MachineNews::Connecting);
        let cancel = signal_of(link);
        let plan = match self.plan(segment) {
            Ok(plan) => plan,
            Err(error) => return failed(error, Left::Run),
        };
        let mut reporter = Reporter::new(link, &cancel, &plan);
        // Before anything is asked of the machine: a trouble on this computer is no reason to
        // stop the run there.
        if let Err(error) = reporter.repeat(&plan, self.runtime.limits()) {
            return failed(error, Left::Run);
        }
        let found = self.was_sent(&plan, &cancel).and_then(|sent| {
            // The worker is sent first, so a folder without it holds a run that never began.
            Ok((sent, sent || self.is_there(&plan, &cancel)?))
        });
        match found {
            Ok((true, _)) => {}
            // Every event is here, so nothing is missed. What the core has not taken waits for
            // the next connection, also if the folder on the machine is gone: the copy here is
            // then the only one.
            Ok(_) if has_the_end(&plan) => {
                let left = if link.all_taken() {
                    self.left_after_removal(&plan, link, &cancel)
                } else {
                    Left::Files
                };
                return AwayEnd {
                    failure: None,
                    left,
                };
            }
            Ok((_, true)) if !has_events(&plan) && !self.may_have_begun(&plan, &cancel) => {
                let left = self.left_after_removal(&plan, link, &cancel);
                return failed(MachineError::NeverBegan, left);
            }
            // A folder that is not found says nothing about the run: a disk may be missing, or
            // this may be another machine at the same address. One without the worker holds
            // what the run computed, which cannot be followed any more.
            Ok(_) => return failed(MachineError::FolderMissing, Left::Run),
            Err(RemoteError::Cancelled) if cancel.is_left() => {
                return failed(RemoteError::LetGo, left_unasked(&plan));
            }
            Err(error) => return failed(error, left_unasked(&plan)),
        }
        let runtime = &mut *self.runtime;
        let result = follow_run(runtime, &self.id, &plan, &mut reporter, &cancel);
        let unheard = matches!(&result, Err(RemoteError::RunStopped { .. })) && !has_events(&plan);
        let end = self.done(&plan, true, result, link, &cancel);
        // The worker was there, and there was no event file.
        if unheard && end.left != Left::Run {
            return failed(MachineError::NeverBegan, end.left);
        }
        end
    }

    fn find(&mut self, segment: &AwaySegment, link: &AwayLink) -> Result<(), Failure> {
        link.news(MachineNews::Connecting);
        let cancel = signal_of(link);
        let plan = self.plan(segment).map_err(|error| Failure::from(&error))?;
        let error: MachineError = match self.is_there(&plan, &cancel) {
            Ok(true) => return Ok(()),
            Ok(false) => MachineError::Unproven,
            Err(RemoteError::Cancelled) if cancel.is_left() => RemoteError::LetGo.into(),
            Err(error) => error.into(),
        };
        Err(Failure::from(&error))
    }

    fn clear(&mut self, segment: &AwaySegment, link: &AwayLink) -> AwayEnd {
        link.news(MachineNews::Connecting);
        let cancel = signal_of(link);
        let plan = match self.plan(segment) {
            Ok(plan) => plan,
            Err(error) => return failed(error, Left::Run),
        };
        let mut reporter = Reporter::new(link, &cancel, &plan);
        let stopped = self.was_sent(&plan, &cancel).and_then(|there| {
            if !there {
                return Ok(());
            }
            let runtime = &mut *self.runtime;
            stop_run(runtime, &self.id, &plan, &mut reporter, &cancel)
        });
        if let Err(error) = stopped {
            return failed(error, Left::Run);
        }
        match self.remove(&plan, link, &cancel) {
            Ok(()) => AwayEnd {
                failure: None,
                left: Left::Nothing,
            },
            Err(RemoteError::RemoteFileMissing) => {
                failed(MachineError::NothingRemoved, Left::Files)
            }
            Err(error) => failed(error, Left::Files),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{RemoteMachine, worker_size};
    use crate::{RemoteLimits, RemotePath, SshRuntime, SshTarget, machines::limits::settings};
    use easylabs_core::{AwaySegment, PartKind, PartToSend};
    use easylabs_ir::Hardware;
    use std::path::PathBuf;

    fn machine() -> RemoteMachine {
        let target = SshTarget {
            host: "lab.example".to_owned(),
            port: 22,
            user: "anna".to_owned(),
            key_file: None,
            work_dir: RemotePath::new("/home/anna/easylabs").expect("folder"),
        };
        // Never started: it only has to be the full path of a program.
        let client = std::env::current_exe().expect("this program");
        let limits = RemoteLimits::for_unit_tests();
        let runtime = SshRuntime::new(target, settings(client), limits).expect("runtime");
        RemoteMachine::new(
            "Attic".to_owned(),
            Hardware { memory_mib: 1_024 },
            Box::new(runtime),
            crate::MachineId::new("attic"),
            RemotePath::new("/home/anna/easylabs").expect("folder"),
            PathBuf::from("no-such-worker"),
        )
    }

    fn segment(file: &str) -> AwaySegment {
        let run_path = std::env::temp_dir().join("easylabs-no-such-run");
        AwaySegment {
            run_id: "run-1".to_owned(),
            place: "run-1-part1-6f".to_owned(),
            run_folder: "runs/run-1".to_owned(),
            staging_folder: "staging".to_owned(),
            order: run_path.join("remote").join("part1.order.json"),
            files: vec![PartToSend {
                kind: PartKind::Data,
                file: file.to_owned(),
                local: PathBuf::from("train.bin"),
                bytes: 7,
            }],
            events_copy: run_path.join("remote").join("part1.jsonl"),
            run_path,
            max_bytes: 1_000,
        }
    }

    #[test]
    fn everything_of_a_segment_lies_in_its_own_folder() {
        let plan = machine().plan(&segment("data/train.bin")).expect("plan");
        let folder = "/home/anna/easylabs/run-1-part1-6f";
        assert_eq!(plan.folder.as_str(), folder);
        let sent: Vec<&str> = std::iter::once(&plan.worker)
            .chain(&plan.files)
            .map(|upload| upload.remote.as_str())
            .collect();
        assert_eq!(
            sent,
            [
                format!("{folder}/easylabs-worker"),
                format!("{folder}/order.json"),
                format!("{folder}/project/data/train.bin"),
            ]
        );
        assert_eq!(plan.job.as_str(), format!("{folder}/order.json"));
        let run_dir = format!("{folder}/project/runs/run-1");
        assert_eq!(plan.run_dir.as_str(), run_dir);
        assert_eq!(plan.events.as_str(), format!("{run_dir}/events.jsonl"));
        assert_eq!(plan.max_checkpoint_bytes, 1_000);
        assert_eq!(plan.max_file_bytes, 2 * 1_024 * 1_024 * 1_024);
    }

    #[test]
    fn a_name_a_shell_could_misread_is_refused_with_the_file() {
        for file in [
            "data/my train.bin",
            "data/gr\u{f6}\u{df}e.bin",
            "data/$(id).bin",
        ] {
            let error = machine().plan(&segment(file)).expect_err(file);
            assert_eq!(error.code(), "EL-REMOTE-118");
            assert!(error.to_string().contains(file), "{error}");
        }
    }

    #[test]
    fn a_missing_worker_is_noticed_before_anything_is_sent() {
        let error = worker_size(&machine().worker).expect_err("no worker");
        assert_eq!(error.code(), "EL-REMOTE-117");
    }
}
