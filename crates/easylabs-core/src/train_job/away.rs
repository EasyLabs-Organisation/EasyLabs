//! A training job whose segment another machine computes.
//!
//! The machine works on a thread of its own and reports through an [`AwayLink`] into the queue
//! a worker of this computer would write to, so the job checks, names and writes as always.
//! What differs is time and the end. The job sets the machine no deadlines: it has its own for
//! everything that travels. And a job can end while the run goes on: then nothing of the run is
//! decided or removed here, and the note in its folder says where it is. So a job ends that
//! cannot use a file of this computer, for example because the disk is full: that says nothing
//! against the run, and only what does, or the user, stops it. A machine of which only the user
//! says that the run was sent there has to find the folder of the run before all that.

use super::Runner;
use crate::{
    CoreError, Failure, JobEnd,
    elsewhere::{
        ALL_REPORTED, AwayEnd, AwayError, AwayLink, AwaySegment, Elsewhere, Left, Note, Wish,
        WishCell, set_aside,
    },
    job::Feed,
    protocol::{LineRead, WorkerMessage, decode_line, read_line_bounded},
    publish::EventWriter,
    run_folder::{STAGING_FOLDER, checkpoint_place, file_place},
    segment_rules::SegmentRules,
    text::shown,
    train_job::Start,
    worker_process::{Inbox, Input, Wait, inbox},
    worker_rules::{Check, verify_checkpoint},
};
use easylabs_ir::{
    EngineInfo, Event, MAX_JSON_BYTES, VerifyError, WriteLimits, WriteOptions, is_missing,
    nothing_at, write_atomic_from,
};
use std::{
    fs::{self, File},
    io::{self, BufReader, Read},
    path::Path,
    sync::mpsc::SyncSender,
    thread::{self, JoinHandle},
    time::Duration,
};

/// The machine for a segment, and what it has to do.
#[derive(Debug)]
pub(crate) struct AwayPlan {
    pub(crate) machine: Box<dyn Elsewhere>,
    pub(crate) segment: AwaySegment,
    /// The note in the folder of the run, as it is written there, or will be for an unproven
    /// machine once that is proven.
    pub(crate) note: Note,
    /// Whether only the user says that the segment was sent to this machine. Then the machine has
    /// to find the folder of the segment first, and without it nothing changes, here or there.
    pub(crate) unproven: bool,
    pub(crate) task: Task,
    pub(crate) wish: WishCell,
}

/// What the machine has to do with a segment.
#[derive(Debug)]
pub(crate) enum Task {
    /// Get it and compute it.
    Compute,
    /// Go on reporting it. With what the log holds of it already, if it has begun.
    Rejoin(Option<Box<Seen>>),
}

/// What the log of a run holds of the segment that is on a machine.
#[derive(Debug)]
pub(crate) struct Seen {
    /// The last of its events that does not end it. The machine reports the events from the
    /// first one on, and the log needs those after this one.
    pub(crate) last: Event,
    /// The rules after these events.
    pub(crate) rules: SegmentRules,
    /// File and checksum of the last checkpoint of the run.
    pub(crate) last_checkpoint: Option<(String, String)>,
    /// File and checksum of the adapter, if the segment has saved it.
    pub(crate) adapter: Option<(String, String)>,
    /// The bytes of the log up to the end of its last whole line; without that line if it is an
    /// end the core wrote while the machine had more to report.
    pub(crate) valid_bytes: u64,
}

/// The machine at work, as its job sees it.
pub(super) struct Away {
    wish: WishCell,
    name: String,
    note: Note,
    /// Whether this is the machine the segment was sent to. As long as only the user says so,
    /// the note about the run stays as it is.
    proven: bool,
    thread: Option<JoinHandle<Done>>,
    /// How the machine is done, once it is.
    end: Option<AwayEnd>,
    /// What the log holds already, until the machine has reported the last event of it. The log
    /// is not touched before.
    searching: Option<Known>,
    /// Whether the core took the end the machine reported.
    taken: bool,
    /// Whether an earlier job sent the segment: the machine may have computed it for long while
    /// nobody followed it.
    sent_before: bool,
}

/// The end of the log of a run that is connected to again.
struct Known {
    last: Event,
    valid_bytes: u64,
}

impl Drop for Away {
    fn drop(&mut self) {
        // The machine waits for this answer.
        self.wish.settle(false);
    }
}

/// Whether `reported` is the event the core recorded as `recorded`. The core gives files their
/// names and binds the start to the record of the run, so these are not compared.
fn is_same(recorded: &Event, reported: &Event) -> bool {
    match (recorded, reported) {
        (
            Event::Started {
                run_id,
                step,
                device,
                ..
            },
            Event::Started {
                run_id: other_run,
                step: other_step,
                device: other_device,
                ..
            },
        ) => run_id == other_run && step == other_step && device == other_device,
        (
            Event::Checkpoint { step, sha256, .. },
            Event::Checkpoint {
                step: other_step,
                sha256: other_sha256,
                ..
            },
        ) => step == other_step && sha256 == other_sha256,
        (
            Event::File {
                step, kind, sha256, ..
            },
            Event::File {
                step: other_step,
                kind: other_kind,
                sha256: other_sha256,
                ..
            },
        ) => step == other_step && kind == other_kind && sha256 == other_sha256,
        (recorded, reported) => recorded == reported,
    }
}

impl Away {
    /// Asks the machine to stop the run.
    pub(super) fn stop(&self) {
        self.wish.set(Wish::Stop);
    }

    /// Whether an earlier job sent the segment to the machine.
    pub(super) fn was_sent_before(&self) -> bool {
        self.sent_before
    }
}

/// Whether `error` says that this computer could not use one of its files.
fn is_failure_here(error: &CoreError) -> bool {
    match error {
        CoreError::Io { .. }
        | CoreError::Publish { .. }
        | CoreError::Path(_)
        | CoreError::Verify(VerifyError::Io { .. }) => true,
        CoreError::LeftBehind { error, .. } => is_failure_here(error),
        _ => false,
    }
}

/// Whether the file `event` names is not on this computer: neither where it was fetched to, nor
/// under the name the core gives a file of the segment `number` of the run in `run_path`.
fn is_gone(event: &Event, number: u64, run_path: &Path) -> bool {
    let named = match event {
        Event::Checkpoint { step, .. } => checkpoint_place(number, *step),
        Event::File { kind, .. } => file_place(number, *kind),
        _ => return false,
    };
    // A fetched file waits under the last part of that name.
    let name = named.rsplit('/').next().unwrap_or(&named);
    is_missing(&run_path.join(STAGING_FOLDER).join(name)) && is_missing(&run_path.join(&named))
}

/// How many bytes of the copy of the events of `segment` come before the first one whose file the
/// log still needs and this computer does not have any more. `last` is the last event the log has
/// of the segment, which is the segment `number` of its run. None if no file is gone.
fn bytes_before_gone(
    segment: &AwaySegment,
    number: u64,
    last: Option<&Event>,
) -> io::Result<Option<u64>> {
    let file = match File::open(&segment.events_copy) {
        Ok(file) => file,
        Err(error) if nothing_at(&segment.events_copy, &error) => return Ok(None),
        Err(error) => return Err(error),
    };
    let mut lines = BufReader::new(file);
    let mut before: u64 = 0;
    // The log needs nothing up to this event.
    let mut known = last;
    while let LineRead::Line(line) = read_line_bounded(&mut lines, MAX_JSON_BYTES)? {
        let text = std::str::from_utf8(&line).ok();
        let Some(event) = text.and_then(|text| Event::from_line(text).ok()) else {
            // Whoever repeats the copy sees to a damaged one.
            break;
        };
        match known {
            Some(last) if is_same(last, &event) => known = None,
            None if is_gone(&event, number, &segment.run_path) => return Ok(Some(before)),
            _ => {}
        }
        let length = u64::try_from(line.len()).unwrap_or(u64::MAX);
        // With its line break.
        before = before.saturating_add(length).saturating_add(1);
    }
    Ok(None)
}

/// Has the machine report `segment` once more from the first event on whose file is gone here, so
/// that the file is fetched again; `number` and `last` as for [`bytes_before_gone`]. A fetched
/// file waits for the log in a folder that an export of the run empties, or somebody who tidies
/// up. The copy of the events is cut there and stays whole under another name.
fn forget_gone(segment: &AwaySegment, number: u64, last: Option<&Event>) -> Result<(), CoreError> {
    let copy = &segment.events_copy;
    let failed = |error: io::Error| CoreError::io("reading", copy, &error);
    let Some(before) = bytes_before_gone(segment, number, last).map_err(failed)? else {
        return Ok(());
    };
    // A stop after this leaves no copy: then everything is read from the machine once more.
    let whole = set_aside(copy, |count: u32| {
        copy.with_extension(format!("whole-{count}.jsonl"))
    })?;
    let mut still_here = File::open(&whole)
        .map_err(|error| CoreError::io("reading", &whole, &error))?
        .take(before);
    let options = WriteOptions { overwrite: false };
    write_atomic_from(copy, &mut still_here, options, &WriteLimits::new(before))
        .map(drop)
        .map_err(CoreError::from)
}

/// Says that the machine is done when it is dropped, also when its thread panics.
struct HangUp(SyncSender<Input>);

impl Drop for HangUp {
    fn drop(&mut self) {
        let _ = self.0.send(Input::Closed { partial: false });
    }
}

/// How the thread of a machine is done.
struct Done {
    end: AwayEnd,
    /// Whether this is the machine the segment was sent to.
    proven: bool,
}

/// Has `machine` do `work` with `segment` on a thread of its own. `unproven` is the note about a
/// machine of which only the user says that the segment was sent there: it is written once the
/// folder of the segment was found, and without that folder nothing else is done.
fn set_to_work(
    mut machine: Box<dyn Elsewhere>,
    segment: AwaySegment,
    link: AwayLink,
    readers: SyncSender<Input>,
    unproven: Option<Note>,
    work: impl FnOnce(&mut dyn Elsewhere, &AwaySegment, &AwayLink) -> AwayEnd + Send + 'static,
) -> io::Result<JoinHandle<Done>> {
    thread::Builder::new()
        .name("machine".to_owned())
        .spawn(move || {
            let _done = HangUp(readers);
            if let Some(note) = unproven {
                let noted = machine.find(&segment, &link).and_then(|()| {
                    note.write(&segment.run_path)
                        .map_err(|error| Failure::from(&error))
                });
                if let Err(failure) = noted {
                    return Done {
                        end: AwayEnd {
                            failure: Some(failure),
                            left: Left::Run,
                        },
                        proven: false,
                    };
                }
            }
            Done {
                end: work(&mut *machine, &segment, &link),
                proven: true,
            }
        })
}

/// How a machine is done whose thread went away: nobody knows what it left there.
fn lost() -> AwayEnd {
    AwayEnd {
        failure: Some(Failure::new(
            "EL-CORE-024",
            "the connection stopped with an internal error",
        )),
        left: Left::Run,
    }
}

impl Runner<'_> {
    /// Has the machine of `plan` compute the segment and drives the job to its end.
    pub(super) fn drive_away(&mut self, plan: AwayPlan, readers: SyncSender<Input>) -> JobEnd {
        for left in std::mem::take(&mut self.plan.left_over) {
            self.feed.left_over(left);
        }
        let AwayPlan {
            machine,
            segment,
            note,
            unproven,
            task,
            wish,
        } = plan;
        let mut searching = None;
        let compute = matches!(task, Task::Compute);
        if let Task::Rejoin(Some(seen)) = task {
            searching = Some(Known {
                last: seen.last,
                valid_bytes: seen.valid_bytes,
            });
            self.rules = seen.rules;
            self.last_checkpoint = seen.last_checkpoint;
            self.adapter = seen.adapter;
        }
        let name = shown(machine.name());
        let link = AwayLink::new(readers.clone(), Box::new(self.feed.machine()), wish.clone());
        let number = self.plan.segment;
        let last = searching.as_ref().map(|known| known.last.clone());
        let spawned = set_to_work(
            machine,
            segment,
            link,
            readers,
            unproven.then(|| note.clone()),
            move |machine, segment, link| {
                if compute {
                    return machine.compute(segment, link);
                }
                match forget_gone(segment, number, last.as_ref()) {
                    Ok(()) => machine.rejoin(segment, link),
                    // Nothing was asked of the machine, so the run is there as before.
                    Err(error) => AwayEnd {
                        failure: Some(Failure::from(&error)),
                        left: Left::Run,
                    },
                }
            },
        );
        let begun = spawned.is_ok();
        self.away = Some(Away {
            wish,
            name,
            note,
            proven: !unproven,
            end: (!begun).then(|| AwayEnd {
                failure: Some(Failure::new(
                    "EL-CORE-009",
                    "a thread to talk to the machine could not be started",
                )),
                // Nothing was sent; what was there before still is.
                left: if compute { Left::Nothing } else { Left::Run },
            }),
            thread: spawned.ok(),
            searching,
            taken: false,
            sent_before: !compute,
        });
        if !begun {
            return self.on_away_done();
        }
        self.wait = Wait::silence(Duration::MAX);
        loop {
            let end = match self.wait.receive(&self.inputs) {
                Some(Input::Cancel) => {
                    self.cancel_requested = true;
                    self.kill_worker();
                    None
                }
                Some(Input::Line(bytes)) => self.on_away_line(&bytes),
                Some(Input::Closed { .. }) => Some(self.on_away_done()),
                // The machine reports whole lines of its own, and its silence has no limit here.
                Some(Input::TooLong | Input::ReadFailed(_)) | None => {
                    self.wait = Wait::silence(Duration::MAX);
                    None
                }
            };
            if let Some(end) = end {
                return end;
            }
        }
    }

    /// A line the machine reported.
    fn on_away_line(&mut self, bytes: &[u8]) -> Option<JobEnd> {
        if bytes == ALL_REPORTED {
            if self.is_searching() {
                return Some(self.events_unknown());
            }
            if let Some(away) = &self.away {
                away.wish.settle(true);
            }
            return None;
        }
        let message = decode_line::<WorkerMessage>(bytes);
        let ends = match &message {
            Ok(WorkerMessage::Event { event }) => event.is_final(),
            Ok(WorkerMessage::Failure { .. }) => true,
            _ => false,
        };
        if self.is_searching() {
            match &message {
                Ok(WorkerMessage::Event { event }) if !ends => return self.look_for(event),
                _ if ends => return Some(self.events_unknown()),
                _ => {}
            }
        } else if let Ok(WorkerMessage::Event {
            event: Event::Cancelled { .. },
        }) = &message
            && !self.started()
        {
            // Stopped before it began there.
            return Some(self.cancelled_early());
        }
        if let Ok(WorkerMessage::Hello { engine, .. }) = &message {
            return self.on_away_engine(engine.clone());
        }
        let before = self.log.as_ref().map(EventWriter::length);
        let end = self.on_line(bytes);
        let written = self.log.as_ref().map(EventWriter::length) != before;
        // A finish that was refused is recorded as a failure: the machine has the finish still.
        let refused = matches!(message, Ok(WorkerMessage::Event { .. }))
            && matches!(end, Some(JobEnd::Failed(_)));
        if let Some(away) = self.away.as_mut() {
            away.taken = ends && written && !refused;
        }
        end
    }

    /// Whether the machine has not reported the last event of the log yet.
    fn is_searching(&self) -> bool {
        self.away
            .as_ref()
            .is_some_and(|away| away.searching.is_some())
    }

    /// Compares `event`, which the machine reported again, with the last one of the log. Once
    /// they are the same, the log is opened for the events after it.
    fn look_for(&mut self, event: &Event) -> Option<JobEnd> {
        let away = self.away.as_mut()?;
        let known = away
            .searching
            .take_if(|known| is_same(&known.last, event))?;
        let events = self.plan.run_path.join("events.jsonl");
        let most = self.plan.limits.files.max_streamed_bytes;
        match EventWriter::resume(&events, known.valid_bytes, most) {
            Ok((log, left)) => {
                self.log = Some(log);
                if let Some(left) = left {
                    self.feed
                        .left_over(left.beside(&self.in_run("events.jsonl")));
                }
                None
            }
            // The log is as it was; the files stay on the machine.
            Err(error) => Some(self.log_failed(&error)),
        }
    }

    /// The machine is at its end and did not report the last event of the log. Nothing is
    /// written, and nothing is removed.
    fn events_unknown(&self) -> JobEnd {
        let error = CoreError::from(AwayError::EventsUnknown {
            run: self.plan.job.run_id.clone(),
            machine: self.machine_name(),
        });
        JobEnd::Failed(self.diagnosed(Failure::from(&error)))
    }

    /// The name the user gave the machine.
    fn machine_name(&self) -> String {
        self.away
            .as_ref()
            .map_or_else(String::new, |away| away.name.clone())
    }

    /// The end of a job whose run goes on without this computer because of `reason`. `cause` is
    /// the code of what lies behind that, if the user has to know it.
    fn goes_on(&self, reason: String, cause: Option<String>) -> JobEnd {
        let error = CoreError::from(AwayError::GoesOn {
            machine: self.machine_name(),
            reason,
        });
        JobEnd::Failed(self.diagnosed(Failure {
            cause,
            ..Failure::from(&error)
        }))
    }

    /// The end of a job that `error` broke off, if that is a failure of this computer while the
    /// run may compute on its machine: the run is let go of and goes on there, and nothing of it
    /// is written to the log. None if there is nothing to let go of: the run is computed here, is
    /// to stop, or is over there.
    pub(super) fn let_go_after(&mut self, error: &CoreError) -> Option<JobEnd> {
        let away = self.away.as_ref()?;
        let stops = away.wish.now() == Wish::Stop || self.inputs.cancel_waiting();
        if stops || !is_failure_here(error) {
            return None;
        }
        away.wish.set(Wish::Leave);
        // What the machine has is missing here, also of a segment that did not begin here.
        away.wish.settle(false);
        if self.machine_end().left != Left::Run {
            return None;
        }
        let failure = Failure::from(error);
        Some(self.goes_on(failure.to_string(), Some(failure.code)))
    }

    /// The machine said with which engine it computes. It has to be the one the run was made
    /// with.
    fn on_away_engine(&mut self, engine: EngineInfo) -> Option<JobEnd> {
        if let Start::Resume { manifest, .. } = &self.plan.start
            && manifest.engine != engine
        {
            let error = CoreError::EngineChanged {
                recorded: format!("{} {}", manifest.engine.name, manifest.engine.version),
                found: format!("{} {}", engine.name, engine.version),
            };
            if self.is_searching() {
                self.kill_worker();
                return Some(JobEnd::Failed(self.diagnosed(Failure::from(&error))));
            }
            return Some(self.violation(&error));
        }
        self.engine = Some(engine);
        None
    }

    /// The machine is done without a last event that ended the job.
    fn on_away_done(&mut self) -> JobEnd {
        let end = self.machine_end();
        let wish = self
            .away
            .as_ref()
            .map_or(Wish::GoOn, |away| away.wish.now());
        match end.failure {
            // The run goes on without this computer: nothing about it is decided here.
            failure if end.left == Left::Run => {
                // Whoever let go of the run knows why there is no connection to it.
                let cause = failure
                    .as_ref()
                    .filter(|_| wish != Wish::Leave)
                    .map(|failure| failure.code.clone());
                let reason = failure.map_or_else(
                    || "it said nothing about it".to_owned(),
                    |failure| failure.to_string(),
                );
                self.goes_on(reason, cause)
            }
            // The log holds more than the machine reported.
            _ if self.is_searching() => match end.failure {
                Some(failure) => JobEnd::Failed(self.diagnosed(failure)),
                None => self.events_unknown(),
            },
            // Asked to stop, or let go of before anything ran.
            _ if self.cancel_requested || wish != Wish::GoOn => self.cancelled_away(),
            Some(failure) => self.on_failure(failure),
            None => {
                let machine = self.machine_name();
                let error = CoreError::from(AwayError::Gone { machine });
                self.violation(&error)
            }
        }
    }

    /// The run was stopped, and the machine did not get to say so itself.
    fn cancelled_away(&mut self) -> JobEnd {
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

    /// Waits until the machine is done, which it is in the time of its own limits, and returns
    /// how. Nobody listens to it any more from then on, so it cannot wait for the job.
    fn machine_end(&mut self) -> AwayEnd {
        let nobody = AwayEnd {
            failure: None,
            left: Left::Nothing,
        };
        let started = self.started();
        let Some(away) = self.away.as_mut() else {
            return nobody;
        };
        // Of a segment that did not begin here there is nothing to keep there either, unless
        // `keep_unwritten` or `let_go_after` said otherwise: the first answer counts.
        away.wish.settle(away.taken || !started);
        if let Some(thread) = away.thread.take() {
            // The new inbox has no sender: whatever the machine still says is refused.
            drop(std::mem::replace(&mut self.inputs, inbox().0));
            let proven = away.proven;
            let done = thread.join().unwrap_or_else(|_| Done {
                end: lost(),
                proven,
            });
            away.proven = done.proven;
            away.end = Some(done.end);
        }
        away.end.clone().unwrap_or_else(lost)
    }

    /// An event of the machine did not get into the log, and the run does not go on there: this
    /// version does not take the event, or this computer could not write it while the run was to
    /// stop or was over ([`Self::let_go_after`]). Before the first one that says nothing against
    /// what the machine computed while nobody followed it, so all of it stays there for whoever
    /// connects once more. A segment this job sent has only just begun and goes.
    pub(super) fn keep_unwritten(&self) {
        if let Some(away) = &self.away
            && away.sent_before
        {
            away.wish.settle(false);
        }
    }

    /// Whether something of the run may still be on its machine once that was asked to stop it.
    /// Then the folder of the run stays, also of one that never began: it is the only place that
    /// says where the run or its files are.
    pub(super) fn stays_on_machine(&mut self) -> bool {
        let Some(away) = &self.away else {
            return false;
        };
        away.stop();
        self.machine_end().left != Left::Nothing
    }

    /// Whether what was fetched and has no name in the run yet stays, for whoever connects
    /// again: the core did not take everything, and the machine has it still.
    pub(super) fn keeps_fetched(&self, left: Left) -> bool {
        let taken = self.away.as_ref().is_none_or(|away| away.taken);
        left == Left::Run || (left == Left::Files && !taken)
    }

    /// Waits for the end of the machine, notes in the folder of the run what may still be
    /// there, and returns that. Nothing for a run on this computer.
    pub(super) fn leave_machine(&mut self) -> Left {
        let left = self.machine_end().left;
        let started = self.started();
        if let Some(away) = self.away.as_mut() {
            away.note.left = left;
            if started {
                // The run has its manifest now.
                away.note.draft = None;
            }
            // A run that never began and is not there either has no folder any more. A note
            // that cannot be written stays as it was: it then says more than is there, and
            // connecting once more finds that out. What another machine may have said changes
            // no note.
            if away.proven && self.plan.run_path.is_dir() {
                let _ = away.note.write(&self.plan.run_path);
            }
        }
        left
    }

    /// Whether the core gave the file `staged`, which the machine reports with `sha256`, its
    /// name `named` before: it stopped between that and writing the event to the log, and the
    /// machine reports the event again. None for a file that is still to be taken. If the core
    /// stopped while it named the file, it has both names, and `staged` goes with its folder.
    pub(super) fn named_before(
        &self,
        staged: &str,
        named: &str,
        sha256: &str,
    ) -> Result<Option<Check>, CoreError> {
        let run_path = &self.plan.run_path;
        let there = |file: &str| fs::symlink_metadata(run_path.join(file)).is_ok();
        if self.away.is_none() || !there(named) {
            return Ok(None);
        }
        let checked = verify_checkpoint(
            &self.plan.project,
            &self.plan.job.run_folder,
            named,
            named,
            sha256,
            &self.plan.limits,
            &|| self.stop_checking(),
        );
        match checked {
            // Something else has the name; giving it to `staged` says so.
            Err(_) if there(staged) => Ok(None),
            checked => checked.map(Some),
        }
    }
}

/// Has `machine` remove what `segment` left there, and notes it in the folder `run_path` of the
/// run: the whole job for a run that is over.
pub(crate) fn clear(
    plan: AwayPlan,
    run_path: &Path,
    inputs: &Inbox,
    readers: SyncSender<Input>,
    feed: &Feed,
) -> JobEnd {
    let AwayPlan {
        machine,
        segment,
        mut note,
        unproven,
        wish,
        ..
    } = plan;
    let link = AwayLink::new(readers.clone(), Box::new(feed.machine()), wish.clone());
    let spawned = set_to_work(
        machine,
        segment,
        link,
        readers,
        unproven.then(|| note.clone()),
        |machine, segment, link| machine.clear(segment, link),
    );
    let Ok(thread) = spawned else {
        return JobEnd::Failed(Failure::new(
            "EL-CORE-009",
            "a thread to talk to the machine could not be started",
        ));
    };
    let mut cancelled = false;
    let wait = Wait::silence(Duration::MAX);
    loop {
        match wait.receive(inputs) {
            Some(Input::Cancel) => {
                cancelled = true;
                wish.set(Wish::Leave);
            }
            Some(Input::Closed { .. }) | None => break,
            Some(_) => {}
        }
    }
    let Done { end, proven } = thread.join().unwrap_or_else(|_| Done {
        end: lost(),
        proven: !unproven,
    });
    if proven {
        note.left = end.left;
        if let Err(error) = note.write(run_path) {
            return JobEnd::Failed(Failure::from(&error));
        }
    }
    if end.left == Left::Nothing {
        // Nobody asks for what was fetched before any more.
        let _ = fs::remove_dir_all(run_path.join(STAGING_FOLDER));
    }
    match end.failure {
        _ if end.left == Left::Nothing => JobEnd::Finished,
        _ if cancelled => JobEnd::Cancelled,
        Some(failure) => JobEnd::Failed(failure),
        None => JobEnd::Finished,
    }
}
