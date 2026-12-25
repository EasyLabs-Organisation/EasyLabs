//! The thread of a training job: it drives the worker, checks every event it reports and
//! is the only writer of the event log and the manifest of the run, and the only one that
//! names its checkpoints and its other files.
//!
//! The job never waits for the worker without a deadline from [`WorkerTimes`]: the
//! greeting, every line while it trains, the stop after a cancel request and the end of
//! its process each have one. When one passes, the worker is ended with every process it
//! started; a run that had started records why in its log (a failure, or the cancel that
//! was asked for) and can be continued from its last checkpoint.
//!
//! Another machine that computes the segment is not a worker to end when this computer fails;
//! the module `away` says what ends it.
//!
//! The log is on the disk before the job goes on, with one exception: the steps of a small
//! model come faster than a disk takes single lines, so a step whose next line waits already
//! goes there together with that one. While the job waits for the worker, and before a
//! checkpoint gets its name, every line is there.

mod away;

pub(crate) use away::{AwayPlan, Seen, Task, clear};

use crate::{
    CoreError, Failure, JobEnd, WorkerProgram, WorkerTimes,
    job::Feed,
    protocol::{Request, TrainJob, WorkerMessage, cancel_line, decode_line, encode_line},
    publish::{EventWriter, begin_new_run},
    run_folder,
    segment_rules::SegmentRules,
    shown_paths::KnownFolders,
    text::clean_text,
    worker_process::{Inbox, Input, Wait, WorkerProcess},
    worker_rules::{Check, cap_limits, diagnosis, failed_event, text_budget, verify_checkpoint},
};
use easylabs_ir::{
    EngineInfo, Event, HeldLock, JsonFile, LeftOver, Limits, MAX_JSON_BYTES, RetryLimits,
    RunFileKind, RunManifest, SCHEMA_VERSION, check_relative_path, remove_left_over,
};
use std::{
    fs,
    io::ErrorKind,
    path::{Path, PathBuf},
    sync::mpsc::SyncSender,
    time::Instant,
};

/// The worker program, the times a worker is given and the folders of the machine its
/// messages must not name.
#[derive(Debug, Clone)]
pub(crate) struct WorkerSettings {
    pub(crate) program: WorkerProgram,
    pub(crate) times: WorkerTimes,
    pub(crate) folders: KnownFolders,
}

/// How a segment of a run begins.
#[derive(Debug)]
pub(crate) enum Start {
    /// A new run; the manifest is written once the worker has started, with its engine and
    /// device.
    New {
        /// The manifest without engine and device.
        draft: Box<RunManifest>,
    },
    /// A run that is continued.
    Resume {
        /// The manifest of the run.
        manifest: Box<RunManifest>,
        /// The device the run continues from: the one its last checkpoint was computed on.
        device: String,
        /// Whether the user consented to continue the run on another device.
        allow_other_device: bool,
        /// The bytes of the log before its torn tail.
        valid_bytes: u64,
    },
}

/// Everything a training job needs, prepared and checked by the core.
#[derive(Debug)]
pub(crate) struct TrainPlan {
    pub(crate) project: PathBuf,
    pub(crate) run_path: PathBuf,
    pub(crate) job: TrainJob,
    /// The number of the segment, counted from 1: its checkpoints go to
    /// `checkpoints/part<segment>`.
    pub(crate) segment: u64,
    pub(crate) steps: u64,
    /// Whether the recipe trains an adapter.
    pub(crate) adapter: bool,
    /// Whether the recipe trains on preference pairs.
    pub(crate) pairs: bool,
    pub(crate) limits: Limits,
    pub(crate) start: Start,
    /// The lock of the run, held until the job ends.
    pub(crate) lock: Option<HeldLock>,
    /// The temporary files that preparing the run could not remove, named by their paths
    /// inside the project; the job reports them first.
    pub(crate) left_over: Vec<LeftOver>,
    /// The machine that computes the segment; none for a worker on this computer.
    pub(crate) away: Option<AwayPlan>,
}

/// Runs the job `plan` to its end.
pub(crate) fn run(
    mut plan: TrainPlan,
    settings: &WorkerSettings,
    inputs: Inbox,
    readers: SyncSender<Input>,
    feed: &Feed,
) -> JobEnd {
    let away = plan.away.take();
    let resume = plan
        .job
        .resume
        .as_ref()
        .map(|resume| (resume.step, resume.loss));
    // A segment that resumes at the last step finishes on the checkpoint it resumes from.
    let plan_checkpoint = plan
        .job
        .resume
        .as_ref()
        .map(|resume| (resume.file.clone(), resume.sha256.clone()));
    let rules = SegmentRules::new(
        &plan.job.run_id,
        plan.steps,
        resume,
        text_budget(&plan.limits),
    )
    .with_adapter(plan.adapter)
    .with_pairs(plan.pairs);
    let mut runner = Runner {
        wait: Wait::within(settings.times.greeting, "did not greet"),
        plan,
        settings,
        inputs,
        feed,
        worker: None,
        away: None,
        log: None,
        engine: None,
        last_checkpoint: plan_checkpoint,
        adapter: None,
        rules,
        cancel_requested: false,
        staged_left_over: Vec::new(),
    };
    let end = match away {
        Some(away) => runner.drive_away(away, readers),
        None => runner.drive(readers),
    };
    if let Some(mut worker) = runner.worker.take() {
        worker.kill();
    }
    let left = runner.leave_machine();
    if runner.keeps_fetched(left) {
        // The machine has more of the run; what was fetched of it stays for whoever connects
        // again.
        return end;
    }
    // What the worker staged and the core did not name is no checkpoint; it goes while the
    // job still holds the lock of the run.
    let staging = runner.plan.run_path.join(&runner.plan.job.staging_folder);
    crate::crash_points::reached("removing the staging folder at the end of a job", || {});
    let _ = fs::remove_dir_all(staging);
    // Most of what could not be removed while the job ran went with the folder. Only what is
    // still there is reported, so that no message names a file that is gone.
    for left in std::mem::take(&mut runner.staged_left_over) {
        if fs::symlink_metadata(&left.path).is_ok() {
            feed.left_over(left);
        }
    }
    end
}

struct Runner<'a> {
    plan: TrainPlan,
    settings: &'a WorkerSettings,
    inputs: Inbox,
    feed: &'a Feed,
    worker: Option<WorkerProcess>,
    /// The machine that computes the segment instead of a worker.
    away: Option<away::Away>,
    log: Option<EventWriter>,
    engine: Option<EngineInfo>,
    rules: SegmentRules,
    /// File and checksum of the last checkpoint of the run the job accepted.
    last_checkpoint: Option<(String, String)>,
    /// File and checksum of the trained adapter the job accepted.
    adapter: Option<(String, String)>,
    cancel_requested: bool,
    /// The files in the staging folder that could not be removed when they should have been,
    /// each once; the end of the job removes the folder and reports those that stay.
    staged_left_over: Vec<LeftOver>,
    /// What the job waits for now, and until when.
    wait: Wait,
}

impl Runner<'_> {
    fn drive(&mut self, readers: SyncSender<Input>) -> JobEnd {
        // What preparing the run could not remove is reported before anything else.
        for left in std::mem::take(&mut self.plan.left_over) {
            self.feed.left_over(left);
        }
        let limits = cap_limits(&self.plan.limits.worker);
        let tail = text_budget(&self.plan.limits);
        match WorkerProcess::start(
            &self.settings.program,
            limits,
            MAX_JSON_BYTES,
            tail,
            readers,
        ) {
            Ok(worker) => self.worker = Some(worker),
            Err(error) => return self.fail_early(Failure::from(&error)),
        }
        self.wait = Wait::within(self.settings.times.greeting, "did not greet");
        let engine = match self.await_hello() {
            Ok(engine) => engine,
            Err(end) => return end,
        };
        if let Start::Resume { manifest, .. } = &self.plan.start
            && manifest.engine != engine
        {
            let error = CoreError::EngineChanged {
                recorded: format!("{} {}", manifest.engine.name, manifest.engine.version),
                found: format!("{} {}", engine.name, engine.version),
            };
            return self.fail_early(Failure::from(&error));
        }
        self.engine = Some(engine);
        let request = Request::Train {
            schema_version: SCHEMA_VERSION,
            job: self.plan.job.clone(),
        };
        let sent = encode_line(&request).and_then(|line| self.worker_mut()?.send(&line));
        if let Err(error) = sent {
            return self.fail_early(Failure::from(&error));
        }
        self.wait = Wait::silence(self.settings.times.silence);
        loop {
            let end = match self.wait.receive(&self.inputs) {
                None => self.on_timeout(),
                Some(Input::Cancel) => {
                    self.on_cancel();
                    continue;
                }
                Some(Input::Line(bytes)) => match self.on_line(&bytes) {
                    Some(end) => end,
                    None => {
                        if !self.cancel_requested {
                            self.wait = Wait::silence(self.settings.times.silence);
                        }
                        continue;
                    }
                },
                Some(Input::TooLong) => self.violation(&CoreError::WorkerProtocol {
                    detail: format!("a line of its output is longer than {MAX_JSON_BYTES} bytes"),
                }),
                Some(Input::ReadFailed(detail)) => {
                    self.violation(&CoreError::WorkerProtocol { detail })
                }
                Some(Input::Closed { partial }) => self.on_closed(partial),
            };
            return end;
        }
    }

    fn worker_mut(&mut self) -> Result<&mut WorkerProcess, CoreError> {
        self.worker
            .as_mut()
            .ok_or_else(|| CoreError::WorkerProtocol {
                detail: "the worker is gone".to_owned(),
            })
    }

    fn await_hello(&mut self) -> Result<EngineInfo, JobEnd> {
        let budget = text_budget(&self.plan.limits);
        let error = match self.wait.receive(&self.inputs) {
            None => self.wait.timeout(),
            Some(Input::Cancel) => return Err(self.cancelled_early()),
            Some(Input::Line(bytes)) => match decode_line::<WorkerMessage>(&bytes) {
                Ok(WorkerMessage::Hello {
                    schema_version,
                    engine,
                }) if schema_version == SCHEMA_VERSION => {
                    let usable = |text: &str| {
                        !text.is_empty()
                            && text.len() <= budget
                            && !text.chars().any(char::is_control)
                    };
                    if usable(&engine.name) && usable(&engine.version) {
                        return Ok(engine);
                    }
                    CoreError::WorkerProtocol {
                        detail: "the greeting names no usable engine".to_owned(),
                    }
                }
                Ok(WorkerMessage::Failure { failure }) => return Err(self.fail_early(failure)),
                Ok(_) => CoreError::WorkerProtocol {
                    detail: "its first line is not a greeting of this protocol version".to_owned(),
                },
                Err(detail) => protocol_error(&detail, &bytes),
            },
            Some(Input::Closed { partial }) => self.exited(partial),
            Some(Input::TooLong) => CoreError::WorkerProtocol {
                detail: format!("a line of its output is longer than {MAX_JSON_BYTES} bytes"),
            },
            Some(Input::ReadFailed(detail)) => CoreError::WorkerProtocol { detail },
        };
        Err(self.fail_early(Failure::from(&error)))
    }

    fn on_line(&mut self, bytes: &[u8]) -> Option<JobEnd> {
        let message = decode_line::<WorkerMessage>(bytes);
        let of_a_step = match &message {
            Ok(WorkerMessage::Event { event }) => is_of_a_step(event),
            _ => false,
        };
        if !of_a_step && let Err(end) = self.flush_log() {
            return Some(end);
        }
        match message {
            Ok(WorkerMessage::Event { event }) => self.on_event(event),
            Ok(WorkerMessage::LeftOver {
                target,
                file,
                reason,
            }) => self.on_left_over(&target, &file, &reason),
            Ok(WorkerMessage::Failure { failure }) => Some(self.on_failure(failure)),
            // A sign of life while the worker reads pairs or computes what the model gives all
            // of them; how far it is, the log does not say.
            Ok(WorkerMessage::Progress { .. }) if self.plan.pairs => None,
            Ok(_) => Some(self.violation(&CoreError::WorkerProtocol {
                detail: "it sent an answer that does not belong to a training order".to_owned(),
            })),
            Err(detail) => Some(self.violation(&protocol_error(&detail, bytes))),
        }
    }

    fn on_event(&mut self, event: Event) -> Option<JobEnd> {
        let broken = |detail: String| CoreError::WorkerEvent { detail };
        let refused = match event.to_line() {
            Ok(_) => self.rules.refuse(&event),
            Err(error) => Some(error.to_string()),
        };
        if let Some(detail) = refused {
            self.keep_unwritten();
            return Some(self.violation(&broken(detail)));
        }
        if let Event::Started { device, .. } = &event {
            let device = device.clone();
            if let Some(error) = self.refused_move(&device) {
                return Some(self.fail_early(Failure::from(&error)));
            }
            if let Some(end) = self.begin(&event, device) {
                return Some(end);
            }
            self.rules.accept(&event);
            return None;
        }
        let event = match event {
            Event::Checkpoint { step, file, sha256 } => {
                match self.take_checkpoint(step, &file, &sha256) {
                    Ok(Some(named)) => named,
                    // The checkpoint is not taken: the run continues from the one before it.
                    Ok(None) => return self.stopped_checking(),
                    Err(error) => return Some(self.violation(&error)),
                }
            }
            Event::File {
                step,
                kind,
                file,
                sha256,
                bytes,
            } => {
                match self.take_file(kind, &file, &sha256, bytes) {
                    Ok(Some(named)) => Event::File {
                        step,
                        kind,
                        file: named,
                        sha256,
                        bytes,
                    },
                    // The file is not taken: the run continues from its last checkpoint.
                    Ok(None) => return self.stopped_checking(),
                    Err(error) => return Some(self.violation(&error)),
                }
            }
            other => other,
        };
        if let Event::Finished { .. } = &event {
            return Some(self.finish(&event));
        }
        if let Err(end) = self.append(&event) {
            return Some(end);
        }
        self.rules.accept(&event);
        match event {
            Event::Cancelled { .. } => Some(self.end_after_final(JobEnd::Cancelled)),
            // The rules refuse a failure the worker reports as an event: it never gets here.
            Event::Failed { .. }
            | Event::Finished { .. }
            | Event::Started { .. }
            | Event::Parameters { .. }
            | Event::Measures { .. }
            | Event::File { .. }
            | Event::Step { .. }
            | Event::Checkpoint { .. } => None,
        }
    }

    /// Takes the checkpoint of `step` the worker reported as `file` with the checksum
    /// `sha256`: it must be the file of that step in the folder the worker stages
    /// checkpoints in, with that checksum. The core then gives it its name among the
    /// checkpoints of the run, in the folder of this segment, and returns the checkpoint as
    /// the log records it. None if the check was stopped ([`Self::stop_checking`]); nothing
    /// is named then.
    ///
    /// The log records the step before its checkpoint, and the checkpoint only once it has
    /// its name: a stop at any point in between leaves a checkpoint of a step the log
    /// records, which a reader of the run accepts.
    fn take_checkpoint(
        &mut self,
        step: u64,
        file: &str,
        sha256: &str,
    ) -> Result<Option<Event>, CoreError> {
        let staged = format!("{}/step{step}.safetensors", self.plan.job.staging_folder);
        let named = run_folder::checkpoint_place(self.plan.segment, step);
        if let Some(checked) = self.named_before(&staged, &named, sha256)? {
            self.last_checkpoint = Some((named.clone(), sha256.to_owned()));
            return Ok((checked == Check::Same).then(|| Event::Checkpoint {
                step,
                file: named,
                sha256: sha256.to_owned(),
            }));
        }
        // After the last step, and after the one the user wants the run to stop at, the worker
        // writes no other checkpoint for its stop.
        let stop_after = self.plan.job.stop_after;
        let is_last = step == self.plan.steps || stop_after.is_some_and(|after| step >= after);
        let checked = if is_last {
            self.verify_wanted(file, &staged, sha256)?
        } else {
            self.verify_staged(file, &staged, sha256)?
        };
        if checked == Check::Stopped {
            return Ok(None);
        }
        let (named, left) = run_folder::name_checkpoint(
            &self.plan.project,
            &self.plan.job.run_id,
            self.plan.segment,
            step,
            &self.plan.run_path.join(&staged),
            &self.plan.limits,
        )?;
        self.keep_left_over(&staged, left);
        self.last_checkpoint = Some((named.clone(), sha256.to_owned()));
        Ok(Some(Event::Checkpoint {
            step,
            file: named,
            sha256: sha256.to_owned(),
        }))
    }

    /// Takes the file of `kind` the worker reported as `file` with `bytes` bytes and the
    /// checksum `sha256`, as [`Self::take_checkpoint`] takes a checkpoint, and returns the name
    /// the core gave it. The rules say when a file of its kind is accepted.
    fn take_file(
        &mut self,
        kind: RunFileKind,
        file: &str,
        sha256: &str,
        bytes: u64,
    ) -> Result<Option<String>, CoreError> {
        let name = run_folder::file_name(kind);
        let staged = format!("{}/{name}", self.plan.job.staging_folder);
        let named = run_folder::file_place(self.plan.segment, kind);
        if let Some(checked) = self.named_before(&staged, &named, sha256)? {
            if kind == RunFileKind::Adapter {
                self.adapter = Some((named.clone(), sha256.to_owned()));
            }
            return Ok((checked == Check::Same).then_some(named));
        }
        if self.verify_wanted(file, &staged, sha256)? == Check::Stopped {
            return Ok(None);
        }
        let path = self.plan.run_path.join(&staged);
        let found = fs::symlink_metadata(&path)
            .map_err(|error| CoreError::io("reading the size of", &path, &error))?
            .len();
        if found != bytes {
            return Err(CoreError::CheckpointRefused {
                detail: format!("\"{name}\" has {found} bytes, the worker reported {bytes}"),
            });
        }
        let (named, left) = run_folder::name_file(
            &self.plan.project,
            &self.plan.job.run_id,
            self.plan.segment,
            kind,
            &path,
            &self.plan.limits,
        )?;
        self.keep_left_over(&staged, left);
        if kind == RunFileKind::Adapter {
            self.adapter = Some((named.clone(), sha256.to_owned()));
        }
        Ok(Some(named))
    }

    /// Checks the file the worker reported as `file`: it has to be `staged` and have the checksum
    /// `sha256`. A worker of this computer wrote it here, so if it cannot be read, it is refused.
    /// One of another machine was fetched, and the failure stays one of this computer.
    fn verify_staged(&self, file: &str, staged: &str, sha256: &str) -> Result<Check, CoreError> {
        verify_checkpoint(
            &self.plan.project,
            &self.plan.job.run_folder,
            file,
            staged,
            sha256,
            &self.plan.limits,
            &|| self.stop_checking(),
        )
        .map_err(|error| match error {
            CoreError::Path(_) | CoreError::Verify(_) if self.away.is_none() => {
                CoreError::CheckpointRefused {
                    detail: format!("{error} ({})", error.code()),
                }
            }
            error => error,
        })
    }

    /// [`Self::verify_staged`] for a file the worker writes only once and may have gone on after:
    /// without it the rules refuse what the worker reports next, and a run that did all its steps
    /// would fail because somebody stopped it. So a first request to cancel only tells the worker
    /// to stop, and the file is checked within the time the worker has for that.
    fn verify_wanted(
        &mut self,
        file: &str,
        staged: &str,
        sha256: &str,
    ) -> Result<Check, CoreError> {
        let checked = self.verify_staged(file, staged, sha256)?;
        if checked == Check::Same || self.cancel_requested {
            return Ok(checked);
        }
        self.on_cancel();
        self.verify_staged(file, staged, sha256)
    }

    /// The worker reported the finish of the run. It counts only once the worker and every
    /// process it started are gone and the checkpoint of the last step, and the file of a
    /// trained adapter, are still the files the worker reported: until then the finish is
    /// neither written to the log nor passed on. A file that changed or went away meanwhile
    /// ends the job as failed.
    fn finish(&mut self, finished: &Event) -> JobEnd {
        let grace = self.settings.times.exit;
        if let Some(worker) = self.worker.as_mut() {
            worker.close_input();
            let _ = worker.wait_for_exit(grace);
            // Ends what is still running under the cap, the worker or what it started.
            worker.kill();
        }
        match self.verify_last_files() {
            Ok(Check::Same) => {}
            // Cancelled before the finish was proven: the run stops at its last step.
            Ok(Check::Stopped) => {
                self.cancel_requested = true;
                return self.on_timeout();
            }
            Err(error) => return self.violation(&error),
        }
        if let Err(end) = self.append(finished) {
            return end;
        }
        self.rules.accept(finished);
        JobEnd::Finished
    }

    /// Checks once more that the last checkpoint of the run and the file of its adapter, if it
    /// trained one, are the files the worker reported.
    fn verify_last_files(&self) -> Result<Check, CoreError> {
        let Some((file, sha256)) = &self.last_checkpoint else {
            return Err(CoreError::CheckpointRefused {
                detail: "the run finished without a checkpoint of its last step".to_owned(),
            });
        };
        let checked = self.verify_again("the checkpoint of the last step", file, sha256)?;
        match &self.adapter {
            Some((file, sha256)) if checked == Check::Same => {
                self.verify_again("the trained adapter", file, sha256)
            }
            _ => Ok(checked),
        }
    }

    /// Checks once more that `file`, which is `what`, has the checksum `sha256`.
    fn verify_again(&self, what: &str, file: &str, sha256: &str) -> Result<Check, CoreError> {
        verify_checkpoint(
            &self.plan.project,
            &self.plan.job.run_folder,
            file,
            file,
            sha256,
            &self.plan.limits,
            &|| self.stop_checking(),
        )
        .map_err(|error| CoreError::CheckpointRefused {
            detail: format!(
                "once the worker had ended, {what} was no longer the file it reported: {}",
                match error {
                    CoreError::CheckpointRefused { detail } => detail,
                    other => format!("{other} ({})", other.code()),
                }
            ),
        })
    }

    /// Whether a check of a checkpoint stops before its next piece: a first request to
    /// cancel waits, or the time a cancelled worker has to stop is over. Once the job was
    /// cancelled, a further request changes nothing: a cancel may be asked for any number of
    /// times, and the checkpoint the worker writes for its stop is still taken.
    fn stop_checking(&self) -> bool {
        if self.cancel_requested {
            Instant::now() >= self.wait.deadline
        } else {
            self.inputs.cancel_waiting()
        }
    }

    /// A check of a checkpoint was stopped. After a new request to cancel, the worker is
    /// told to stop and the job goes on waiting for its report; once the time to stop is
    /// over, the run is cancelled at its last step.
    fn stopped_checking(&mut self) -> Option<JobEnd> {
        if self.cancel_requested {
            Some(self.on_timeout())
        } else {
            self.on_cancel();
            None
        }
    }

    /// The error for a run that would continue on `device`, another device than the one
    /// its last checkpoint was computed on, without the consent of the user. Nothing of the
    /// segment is written then: the run stays as it was. The same graphics card with
    /// another driver is no other device ([`is_same_device`]).
    fn refused_move(&self, device: &str) -> Option<CoreError> {
        match &self.plan.start {
            Start::Resume {
                device: recorded,
                allow_other_device: false,
                ..
            } if !is_same_device(recorded, device) => {
                let budget = text_budget(&self.plan.limits);
                Some(CoreError::DeviceChanged {
                    recorded: clean_text(recorded, false, budget),
                    found: clean_text(device, false, budget),
                })
            }
            _ => None,
        }
    }

    /// Starts the log of a new run with its start and then writes its manifest, or opens the
    /// log of a resumed run and appends the start. The start is passed on once both are
    /// written. Returns how the job ends if that fails.
    ///
    /// The start of a new run is on the disk before its manifest: a run with a manifest
    /// always has a log that begins with its start, so a log that is missing, empty or
    /// damaged in its first line beside a manifest has lost the history of the run. A folder
    /// without a manifest whose log holds at most the start holds no run yet (the table of
    /// `runs`). The manifest is checked before anything is written.
    fn begin(&mut self, started: &Event, device: String) -> Option<JobEnd> {
        let events = self.plan.run_path.join("events.jsonl");
        // The file whose temporary file may stay: the manifest of a new run, the kept end
        // of the log of a resumed one.
        let shown = match self.plan.start {
            Start::New { .. } => self.in_run("manifest.json"),
            Start::Resume { .. } => self.in_run("events.jsonl"),
        };
        // The record is complete before the start pins it: with the engine and the device of
        // a new run.
        if let Start::New { draft } = &mut self.plan.start {
            draft.engine = self.engine.clone().unwrap_or(EngineInfo {
                name: String::new(),
                version: String::new(),
            });
            draft.device = device;
        }
        let record = match &self.plan.start {
            Start::New { draft } => draft.record_fingerprint(),
            Start::Resume { manifest, .. } => manifest.record_fingerprint(),
        };
        let started = match record {
            Ok(record) => bound_to(started, record),
            Err(error) => return Some(self.fail_early(Failure::from(&CoreError::from(error)))),
        };
        let started = &started;
        let away = self.away.as_ref();
        let sent_before = away.is_some_and(away::Away::was_sent_before);
        let opened = match &mut self.plan.start {
            Start::New { draft } => {
                let manifest_path = self.plan.run_path.join("manifest.json");
                let limits = &self.plan.limits;
                draft
                    .check(limits)
                    .and_then(|()| draft.to_json())
                    .map_err(CoreError::from)
                    .and_then(|bytes| {
                        crate::project_write::check_json_size(&bytes, "manifest.json", limits)?;
                        if sent_before {
                            forget_lone_start(&events)?;
                        }
                        let (log, written, left) =
                            begin_new_run(&manifest_path, &bytes, &events, started)?;
                        Ok((log, Some(written), left))
                    })
            }
            Start::Resume { valid_bytes, .. } => EventWriter::resume(
                &events,
                *valid_bytes,
                self.plan.limits.files.max_streamed_bytes,
            )
            .map(|(log, left)| (log, None, left)),
        };
        let written = match opened {
            Ok((log, written, left)) => {
                self.log = Some(log);
                if let Some(left) = left {
                    self.feed.left_over(left.beside(&shown));
                }
                written
            }
            Err(error) => {
                let end = self.let_go_after(&error).unwrap_or_else(|| {
                    self.keep_unwritten();
                    self.fail_early(Failure::from(&error))
                });
                // What the failure leaves behind is reported too, if it is still there
                // once a new run that never started is forgotten.
                for left in error.left_over() {
                    if fs::symlink_metadata(&left.path).is_ok() {
                        self.feed.left_over(left.clone().beside(&shown));
                    }
                }
                return Some(end);
            }
        };
        match written {
            Some(written) => {
                self.feed.event(started.clone(), written);
                None
            }
            None => self
                .append(started)
                .err()
                .inspect(|_| self.keep_unwritten()),
        }
    }

    /// Appends `event` to the log and passes it on. A failure in it is a [`Self::diagnosed`]
    /// one already.
    ///
    /// The line is on the disk then, unless it is one of a step and the next line of the worker
    /// waits already: that one is taken next, so both are flushed together.
    fn append(&mut self, event: &Event) -> Result<(), JobEnd> {
        let here = self.away.is_none();
        let before_another = here && is_of_a_step(event) && self.inputs.line_waits();
        let written = match self.log.as_mut() {
            Some(log) if before_another => log.append_before_another(event),
            Some(log) => log.append(event),
            None => Err(CoreError::WorkerProtocol {
                detail: "the event log is not open".to_owned(),
            }),
        };
        match written {
            Ok(written) => {
                self.feed.event(event.clone(), written);
                Ok(())
            }
            Err(error) => Err(self.log_failed(&error)),
        }
    }

    /// Flushes the lines of the log to the disk that are not there yet.
    fn flush_log(&mut self) -> Result<(), JobEnd> {
        let flushed = self.log.as_mut().map_or(Ok(()), EventWriter::flush);
        flushed.map_err(|error| self.log_failed(&error))
    }

    /// The end of a job whose log could not be written.
    fn log_failed(&mut self, error: &CoreError) -> JobEnd {
        if let Some(end) = self.let_go_after(error) {
            return end;
        }
        self.kill_worker();
        JobEnd::Failed(self.diagnosed(Failure::from(error)))
    }

    fn on_failure(&mut self, failure: Failure) -> JobEnd {
        if !self.started() {
            return self.fail_early(failure);
        }
        let failure = self.diagnosed(failure);
        let event = failed_event(self.rules.last_step, &failure);
        if let Err(end) = self.append(&event) {
            return end;
        }
        self.end_after_final(JobEnd::Failed(failure))
    }

    /// A request to cancel: the worker is told and gets [`WorkerTimes::cancel`] to report
    /// its stop; lines it writes meanwhile do not extend that time.
    fn on_cancel(&mut self) {
        if self.cancel_requested {
            return;
        }
        self.cancel_requested = true;
        if let Some(away) = &self.away {
            // It has times of its own.
            away.stop();
            return;
        }
        self.wait = Wait::within(self.settings.times.cancel, "did not stop");
        if let Some(worker) = self.worker.as_mut() {
            let _ = worker.send(&cancel_line());
            worker.close_input();
        }
    }

    /// The time of the current wait passed: the worker is ended. After a cancel request
    /// the run counts as cancelled at its last step; otherwise the silence is a failure.
    fn on_timeout(&mut self) -> JobEnd {
        self.kill_worker();
        if !self.cancel_requested {
            let error = self.wait.timeout();
            return self.violation(&error);
        }
        if !self.started() {
            return self.cancelled_early();
        }
        match self.append(&Event::Cancelled {
            step: self.rules.last_step,
        }) {
            Ok(()) => JobEnd::Cancelled,
            Err(end) => end,
        }
    }

    fn on_closed(&mut self, partial: bool) -> JobEnd {
        let error = self.exited(partial);
        if self.cancel_requested {
            if !self.started() {
                return self.cancelled_early();
            }
            return match self.append(&Event::Cancelled {
                step: self.rules.last_step,
            }) {
                Ok(()) => JobEnd::Cancelled,
                Err(end) => end,
            };
        }
        self.violation(&error)
    }

    /// The error for a worker whose output ended: how it exited and what it wrote last.
    fn exited(&mut self, partial: bool) -> CoreError {
        match self.worker.as_mut() {
            Some(worker) => worker.exited(self.settings.times.exit, partial),
            None => CoreError::WorkerExited {
                status: "gone".to_owned(),
                tail: String::new(),
            },
        }
    }

    /// The path inside the project of the file `relative` of the run.
    fn in_run(&self, relative: &str) -> String {
        format!("{}/{relative}", self.plan.job.run_folder)
    }

    /// Removes the temporary file the worker could not remove after it wrote `target`, a
    /// checkpoint it stages for this segment, and keeps what stays for the end of the job. A
    /// message about any other file breaks the protocol.
    fn on_left_over(&mut self, target: &str, file: &str, reason: &str) -> Option<JobEnd> {
        let budget = text_budget(&self.plan.limits);
        let in_segment = target
            .strip_prefix(self.plan.job.staging_folder.as_str())
            .and_then(|rest| rest.strip_prefix('/'))
            .is_some_and(|name| !name.is_empty() && !name.contains(['/', '\\']));
        if !in_segment || check_relative_path(target, budget).is_err() {
            return Some(
                self.violation(&CoreError::WorkerProtocol {
                    detail: "it named a temporary file of a file that is no checkpoint staged \
                         for this segment"
                        .to_owned(),
                }),
            );
        }
        let path = self.plan.run_path.join(target);
        // The worker is done with the file, so it can go now; what still stays is kept.
        let mut stays: Vec<LeftOver> = match remove_left_over(&path, &RetryLimits::default()) {
            Ok(cleanup) => {
                let in_use = cleanup.in_use.into_iter().map(|name| LeftOver {
                    path: path.with_file_name(&name).display().to_string(),
                    reason: "a write that is still running holds it".to_owned(),
                    kind: ErrorKind::ResourceBusy,
                    os_code: None,
                    shown: name,
                });
                cleanup.failed.into_iter().chain(in_use).collect()
            }
            Err(error) => {
                let name = clean_text(file, false, budget);
                vec![LeftOver {
                    path: path.with_file_name(&name).display().to_string(),
                    reason: format!("{}; {error}", clean_text(reason, false, budget)),
                    kind: error.kind(),
                    os_code: None,
                    shown: name,
                }]
            }
        };
        // A file the worker named that is no temporary file of the usual form is left
        // alone; if it is still there, it is kept as the worker reported it.
        let named = clean_text(file, false, budget);
        let plain = !named.is_empty()
            && named != "."
            && named != ".."
            && !named.contains(['/', '\\', ':'])
            && Some(named.as_str()) != path.file_name().and_then(|name| name.to_str());
        if plain {
            let named_path = path.with_file_name(&named);
            let listed = stays
                .iter()
                .any(|left| Path::new(&left.path) == named_path.as_path());
            let there = fs::symlink_metadata(&named_path).is_ok_and(|found| found.is_file());
            if there && !listed {
                stays.push(LeftOver {
                    path: named_path.display().to_string(),
                    reason: clean_text(reason, false, budget),
                    kind: ErrorKind::Other,
                    os_code: None,
                    shown: named,
                });
            }
        }
        self.keep_left_over(target, stays);
        None
    }

    /// Keeps `left`, files that stayed in the folder of `target`, a file of the staging folder
    /// named relative to the run, until the end of the job says which of them are still there.
    fn keep_left_over(&mut self, target: &str, left: impl IntoIterator<Item = LeftOver>) {
        let shown = self.in_run(target);
        for left in left {
            let kept = &mut self.staged_left_over;
            if kept.iter().all(|known| known.path != left.path) {
                kept.push(left.beside(&shown));
            }
        }
    }

    /// Ends the worker and records the broken rule: in the log once the run has started,
    /// otherwise by removing what the new run had made. A run on another machine is let go of
    /// instead if this computer failed: that breaks no rule.
    fn violation(&mut self, error: &CoreError) -> JobEnd {
        if let Some(end) = self.let_go_after(error) {
            return end;
        }
        self.kill_worker();
        let failure = Failure::from(error);
        if !self.started() {
            return self.fail_early(failure);
        }
        let failure = self.diagnosed(failure);
        let event = failed_event(self.rules.last_step, &failure);
        match self.append(&event) {
            Ok(()) => JobEnd::Failed(failure),
            Err(end) => end,
        }
    }

    /// After a final event: the worker gets [`WorkerTimes::exit`] to end, then it is ended.
    fn end_after_final(&mut self, end: JobEnd) -> JobEnd {
        let grace = self.settings.times.exit;
        if let Some(worker) = self.worker.as_mut() {
            worker.close_input();
            if worker.wait_for_exit(grace).is_none() {
                worker.kill();
            }
        }
        end
    }

    /// Whether the start of this segment is in the log of the run.
    fn started(&self) -> bool {
        self.rules.started
    }

    /// The job failed before its run started.
    fn fail_early(&mut self, failure: Failure) -> JobEnd {
        self.kill_worker();
        self.forget_new_run();
        JobEnd::Failed(self.diagnosed(failure))
    }

    /// `failure` as the job ends with it and the log records it: complete, with the paths
    /// inside the project named relative to it and the other folders of the machine by
    /// what they are, then cleaned and bounded ([`diagnosis`]). Every failure of a job
    /// passes here before it leaves the job.
    fn diagnosed(&self, failure: Failure) -> Failure {
        let folders = self.settings.folders.with(&self.plan.project, ".");
        diagnosis(failure, &self.plan.limits, &folders)
    }

    /// The job was cancelled before its run started.
    fn cancelled_early(&mut self) -> JobEnd {
        self.kill_worker();
        self.forget_new_run();
        JobEnd::Cancelled
    }

    /// Removes what a segment that never started made: the whole folder of a new run, or
    /// the folder a resumed segment stages checkpoints in, so that the run is left as it
    /// was. The worker is ended before. As long as something of the segment may be on a machine,
    /// everything stays: whoever connects again goes on with what was fetched.
    fn forget_new_run(&mut self) {
        if self.started() || self.stays_on_machine() {
            return;
        }
        match self.plan.start {
            Start::New { .. } => {
                self.plan.lock = None;
                // If the folder stays, it holds no run the list shows: it has no manifest, and
                // its log holds at most the start. Temporary files in it that were reported
                // stay reported.
                let _ = fs::remove_dir_all(&self.plan.run_path);
            }
            Start::Resume { .. } => {
                let folder = self.plan.run_path.join(&self.plan.job.staging_folder);
                let _ = fs::remove_dir_all(folder);
            }
        }
    }

    fn kill_worker(&mut self) {
        if let Some(worker) = self.worker.as_mut() {
            worker.kill();
        }
        if let Some(away) = &self.away {
            away.stop();
        }
    }
}

/// Whether `recorded` and `found` name one device. A worker names a graphics card with its
/// driver, `<card> (<interface>, driver <version>)`. A new driver does not make another device
/// of the card: whoever updated it goes on with the run without a consent to a move, and the
/// log names the driver of every segment.
///
/// ```
/// use easylabs_core::is_same_device;
///
/// let before = "Radeon RX 7800 (Vulkan, driver 25.1)";
/// assert!(is_same_device(before, "Radeon RX 7800 (Vulkan, driver 25.2)"));
/// assert!(!is_same_device(before, "CPU"));
/// ```
pub fn is_same_device(recorded: &str, found: &str) -> bool {
    fn card(name: &str) -> &str {
        name.split_once(", driver ").map_or(name, |(card, _)| card)
    }
    card(recorded) == card(found)
}

/// Whether `event` is one a run reports with every step. What a log loses of them, the run
/// computes again when it continues from its last checkpoint.
fn is_of_a_step(event: &Event) -> bool {
    matches!(event, Event::Step { .. } | Event::Measures { .. })
}

/// Removes the log `events` of a run that has no manifest yet, if there is one. It holds the
/// start alone, which belongs to no run, and the machine the run was sent to has just reported
/// that start again.
fn forget_lone_start(events: &Path) -> Result<(), CoreError> {
    match fs::remove_file(events) {
        Err(error) if !easylabs_ir::nothing_at(events, &error) => {
            Err(CoreError::io("removing", events, &error))
        }
        _ => Ok(()),
    }
}

/// `started` as the log records it: with the fingerprint of the record of the run
/// ([`RunManifest::record_fingerprint`]), which binds the log to the manifest and the copies
/// it pins. The core writes it; whatever a worker put there is not taken.
fn bound_to(started: &Event, record: String) -> Event {
    match started {
        Event::Started {
            schema_version,
            run_id,
            step,
            device,
            ..
        } => Event::Started {
            schema_version: *schema_version,
            run_id: run_id.clone(),
            step: *step,
            device: device.clone(),
            inputs_sha256: Some(record),
        },
        other => other.clone(),
    }
}

/// The error for a line that is not a message of the protocol.
fn protocol_error(detail: &str, line: &[u8]) -> CoreError {
    let shown = clean_text(&String::from_utf8_lossy(line), false, 120);
    CoreError::WorkerProtocol {
        detail: format!("{detail}; the line begins with \"{shown}\""),
    }
}
