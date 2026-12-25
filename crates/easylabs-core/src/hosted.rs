//! Computing one segment of a run on a machine without a core: the part that stays beside the
//! worker there while the core that prepared the run is on another computer.
//!
//! The core of the user sends the files of the run and one [`SegmentOrder`]. The worker program
//! on the machine hands both to [`compute_segment`], which starts the worker proper under the
//! cap of the run, gives it the order and passes its events to a [`SegmentRecord`]. Every way a
//! worker can end becomes the last event of the segment, so that a reader who comes later sees
//! from the record alone what happened.
//!
//! Nothing here decides about the run. The core of the user checks every event and every file
//! once more when they reach it, as it does with a worker it started itself, and it alone
//! writes the log of the run and names its checkpoints.

use crate::{
    CoreError, Failure, KnownFolders, WorkerProgram, WorkerTimes,
    protocol::{Request, TrainJob, WorkerMessage, cancel_line, decode_line, encode_line},
    worker_process::{Inbox, Input, Wait, WorkerProcess, inbox},
    worker_rules::{cap_limits, diagnosis, failed_event, text_budget},
};
use easylabs_ir::{EngineInfo, Event, Limits, MAX_JSON_BYTES, SCHEMA_VERSION, check_relative_path};
use serde::{Deserialize, Serialize};
use std::{
    path::{Path, PathBuf},
    sync::mpsc::SyncSender,
    time::{Duration, Instant},
};

/// How often the record is asked whether the run is to stop.
const LOOK_AGAIN: Duration = Duration::from_millis(200);

/// The times of [`WorkerTimes`] a segment needs, in milliseconds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OrderTimes {
    /// [`WorkerTimes::greeting`].
    pub greeting_ms: u64,
    /// [`WorkerTimes::silence`].
    pub silence_ms: u64,
    /// [`WorkerTimes::cancel`].
    pub cancel_ms: u64,
    /// [`WorkerTimes::exit`].
    pub exit_ms: u64,
}

impl From<&WorkerTimes> for OrderTimes {
    fn from(times: &WorkerTimes) -> Self {
        let millis = |time: Duration| u64::try_from(time.as_millis()).unwrap_or(u64::MAX);
        Self {
            greeting_ms: millis(times.greeting),
            silence_ms: millis(times.silence),
            cancel_ms: millis(times.cancel),
            exit_ms: millis(times.exit),
        }
    }
}

/// What the core sends to a machine for one segment of a run, as a JSON file beside the files
/// of the run.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SegmentOrder {
    /// The version of the format.
    pub schema_version: u32,
    /// The order for the worker. Its project folder is empty: the folder of the user is
    /// nobody's business on the machine, and the machine knows its own
    /// ([`SegmentOrder::project_of`]).
    pub job: TrainJob,
    /// How long the worker is waited for.
    pub times: OrderTimes,
}

impl SegmentOrder {
    /// The order to compute `job` with `times`, without the folder of the project.
    pub fn new(job: &TrainJob, times: &WorkerTimes) -> Self {
        Self {
            schema_version: SCHEMA_VERSION,
            job: TrainJob {
                project: PathBuf::new(),
                ..job.clone()
            },
            times: OrderTimes::from(times),
        }
    }

    /// The order as the bytes of its file.
    ///
    /// # Errors
    ///
    /// [`CoreError::RequestTooLarge`] if the worker could not read it.
    pub fn to_json(&self) -> Result<Vec<u8>, CoreError> {
        encode_line(self).map(String::into_bytes)
    }

    /// Reads an order.
    ///
    /// # Errors
    ///
    /// [`CoreError::Invalid`] if `bytes` are no order of this version of the format, or if it
    /// names a folder outside of the run.
    pub fn from_json(bytes: &[u8]) -> Result<Self, CoreError> {
        let refused = |reason: String| CoreError::Invalid {
            what: "the order of the run".to_owned(),
            reason,
        };
        let value = easylabs_ir::parse(bytes).map_err(|error| refused(error.to_string()))?;
        if !value.is_object() {
            return Err(refused("expected an object with named fields".to_owned()));
        }
        let order = Self::deserialize(&value).map_err(|error| refused(error.to_string()))?;
        if order.schema_version != SCHEMA_VERSION {
            return Err(refused(format!(
                "it states version {}, this program reads version {SCHEMA_VERSION}",
                order.schema_version
            )));
        }
        let budget = text_budget(&order.job.limits);
        for folder in [&order.job.run_folder, &order.job.staging_folder] {
            check_relative_path(folder, budget).map_err(|error| refused(error.to_string()))?;
        }
        Ok(order)
    }

    /// The project folder on a machine where the run lies in `run_folder`; none if that folder
    /// does not end as the order says.
    pub fn project_of(&self, run_folder: &Path) -> Option<PathBuf> {
        let names = Path::new(&self.job.run_folder);
        if !run_folder.ends_with(names) {
            return None;
        }
        run_folder
            .ancestors()
            .nth(names.components().count())
            .map(Path::to_path_buf)
    }
}

/// Where a segment is recorded on the machine, and where the wish to stop it is found.
pub trait SegmentRecord {
    /// The worker runs as the process `process` and computes with `engine`. Called once,
    /// before the first event, unless the worker never came that far.
    ///
    /// # Errors
    ///
    /// An error ends the segment.
    fn greeted(&mut self, engine: &EngineInfo, process: u32) -> Result<(), CoreError>;

    /// The next event of the segment. The last one is final, and the worker is gone when it is
    /// recorded. A segment whose worker stopped before it began has that one event only.
    ///
    /// # Errors
    ///
    /// An error ends the segment: a run nobody can read about is not worth its time.
    fn event(&mut self, event: &Event) -> Result<(), CoreError>;

    /// Whether the segment was asked to stop; once true, always true.
    fn cancelled(&mut self) -> bool;
}

/// Computes the segment of `order` in the folder `project` with the worker `program`, under
/// the cap the order names, and hands what happens to `record`.
///
/// # Errors
///
/// Only what `record` answers, or that the order could not be put into words for the worker:
/// everything that happens to the worker is an event.
pub fn compute_segment(
    order: &SegmentOrder,
    project: &Path,
    program: &WorkerProgram,
    record: &mut dyn SegmentRecord,
) -> Result<(), CoreError> {
    let job = TrainJob {
        project: project.to_path_buf(),
        ..order.job.clone()
    };
    let request = encode_line(&Request::Train {
        schema_version: SCHEMA_VERSION,
        job,
    })?;
    let (inputs, readers, switch) = inbox();
    // The record is asked instead.
    drop(switch);
    let times = order.times;
    let mut segment = Segment {
        limits: order.job.limits,
        folders: KnownFolders::of_machine(project, &program.program).with(project, "."),
        step: order.job.resume.as_ref().map_or(0, |resume| resume.step),
        wait: Wait::within(Duration::from_millis(times.greeting_ms), "did not greet"),
        times,
        inputs,
        worker: None,
        cancelling: false,
        looked: Instant::now(),
        record,
    };
    let last = segment.drive(&request, program, readers)?;
    // Ends the worker, if it is still there, and everything it started.
    segment.worker = None;
    segment.record.event(&last)
}

/// A segment while it is computed.
struct Segment<'a> {
    limits: Limits,
    times: OrderTimes,
    folders: KnownFolders,
    inputs: Inbox,
    worker: Option<WorkerProcess>,
    /// The last step the worker reported.
    step: u64,
    cancelling: bool,
    /// When the record was asked last whether to stop.
    looked: Instant,
    /// What is waited for, and until when.
    wait: Wait,
    record: &'a mut dyn SegmentRecord,
}

impl Segment<'_> {
    /// Drives the worker and returns the last event, which is not recorded yet.
    fn drive(
        &mut self,
        request: &str,
        program: &WorkerProgram,
        readers: SyncSender<Input>,
    ) -> Result<Event, CoreError> {
        if self.record.cancelled() {
            return Ok(self.cancelled());
        }
        let started = WorkerProcess::start(
            program,
            cap_limits(&self.limits.worker),
            MAX_JSON_BYTES,
            text_budget(&self.limits),
            readers,
        );
        match started {
            Ok(worker) => self.worker = Some(worker),
            Err(error) => return Ok(self.failed(Failure::from(&error))),
        }
        let mut greeted = false;
        loop {
            let line = match self.receive() {
                None if self.cancelling => return Ok(self.cancelled()),
                None => return Ok(self.failed(Failure::from(&self.wait.timeout()))),
                Some(Input::Cancel) if greeted => {
                    self.ask_to_stop();
                    continue;
                }
                Some(Input::Cancel) => return Ok(self.cancelled()),
                Some(Input::Closed { .. }) if self.cancelling => return Ok(self.cancelled()),
                Some(Input::Closed { partial }) => return Ok(self.exited(partial)),
                Some(Input::TooLong) => {
                    return Ok(self.broken(format!(
                        "a line of its output is longer than {MAX_JSON_BYTES} bytes"
                    )));
                }
                Some(Input::ReadFailed(detail)) => return Ok(self.broken(detail)),
                Some(Input::Line(line)) => line,
            };
            match decode_line::<WorkerMessage>(&line) {
                Ok(WorkerMessage::Hello {
                    schema_version: SCHEMA_VERSION,
                    engine,
                }) if !greeted => {
                    greeted = true;
                    let process = self.worker.as_ref().map_or(0, WorkerProcess::id);
                    self.record.greeted(&engine, process)?;
                    if let Some(worker) = self.worker.as_mut()
                        && let Err(error) = worker.send(request)
                    {
                        return Ok(self.failed(Failure::from(&error)));
                    }
                }
                Ok(WorkerMessage::Event { event }) if greeted => {
                    self.step = event.step();
                    if event.is_final() {
                        self.let_worker_end();
                        return Ok(event);
                    }
                    self.record.event(&event)?;
                }
                Ok(WorkerMessage::Failure { failure }) => {
                    self.let_worker_end();
                    return Ok(self.failed(failure));
                }
                // The folder of the run is removed from the machine as a whole.
                Ok(WorkerMessage::LeftOver { .. } | WorkerMessage::Progress { .. }) if greeted => {}
                Ok(_) => {
                    return Ok(
                        self.broken("it sent an answer that does not belong here".to_owned())
                    );
                }
                Err(detail) => return Ok(self.broken(detail)),
            }
            if !self.cancelling {
                self.wait = Wait::silence(Duration::from_millis(self.times.silence_ms));
            }
        }
    }

    /// The next thing the worker said, or the wish to stop, whichever comes first; none once
    /// the wait is over.
    fn receive(&mut self) -> Option<Input> {
        loop {
            if !self.cancelling && self.looked.elapsed() >= LOOK_AGAIN {
                self.looked = Instant::now();
                if self.record.cancelled() {
                    return Some(Input::Cancel);
                }
            }
            let left = self.wait.deadline.saturating_duration_since(Instant::now());
            // The lines of a worker that is to stop do not extend its time.
            if self.cancelling && left.is_zero() {
                return None;
            }
            match self.inputs.receive_within(left.min(LOOK_AGAIN)) {
                Some(input) => return Some(input),
                None if left.is_zero() => return None,
                None => {}
            }
        }
    }

    /// Tells the worker to stop. It gets the time of a cancel to report its last checkpoint.
    fn ask_to_stop(&mut self) {
        self.cancelling = true;
        self.wait = Wait::within(Duration::from_millis(self.times.cancel_ms), "did not stop");
        if let Some(worker) = self.worker.as_mut() {
            let _ = worker.send(&cancel_line());
            worker.close_input();
        }
    }

    /// The end of a segment that was asked to stop.
    fn cancelled(&self) -> Event {
        Event::Cancelled { step: self.step }
    }

    /// The end of a segment whose worker's output ended before it was done.
    fn exited(&mut self, partial: bool) -> Event {
        let grace = Duration::from_millis(self.times.exit_ms);
        let error = match self.worker.as_mut() {
            Some(worker) => worker.exited(grace, partial),
            None => CoreError::WorkerExited {
                status: "gone".to_owned(),
                tail: String::new(),
            },
        };
        self.failed(Failure::from(&error))
    }

    /// The end of a segment whose worker broke the protocol.
    fn broken(&self, detail: String) -> Event {
        self.failed(Failure::from(&CoreError::WorkerProtocol { detail }))
    }

    /// The end of a segment that failed, with a failure that is cleaned, bounded and names no
    /// folder of the machine.
    fn failed(&self, failure: Failure) -> Event {
        failed_event(self.step, &diagnosis(failure, &self.limits, &self.folders))
    }

    /// Gives a worker that said its last word the time to end by itself.
    fn let_worker_end(&mut self) {
        if let Some(worker) = self.worker.as_mut() {
            worker.close_input();
            let _ = worker.wait_for_exit(Duration::from_millis(self.times.exit_ms));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{OrderTimes, SegmentOrder};
    use crate::{WorkerTimes, protocol::TrainJob};
    use easylabs_ir::{Hardware, SafetyProfile};
    use std::{path::Path, time::Duration};

    fn order() -> SegmentOrder {
        let second = Duration::from_secs(1);
        let job = TrainJob {
            project: Path::new("C:/Users/somebody/lab").to_path_buf(),
            run_folder: "runs/r1".to_owned(),
            run_id: "r1".to_owned(),
            recipe_sha256: "0".repeat(64),
            graph_sha256: "1".repeat(64),
            dataset_sha256: "2".repeat(64),
            blocks: Vec::new(),
            limits: SafetyProfile::Learning.limits(&Hardware { memory_mib: 16_384 }),
            staging_folder: "staging".to_owned(),
            resume: None,
            start: None,
            stop_after: Some(4),
        };
        let times = WorkerTimes {
            greeting: second,
            answer: second,
            silence: second * 2,
            cancel: second * 3,
            exit: Duration::MAX,
        };
        SegmentOrder::new(&job, &times)
    }

    #[test]
    fn an_order_keeps_everything_but_the_folder_of_the_user() {
        let order = order();
        assert_eq!(
            order.times,
            OrderTimes {
                greeting_ms: 1_000,
                silence_ms: 2_000,
                cancel_ms: 3_000,
                exit_ms: u64::MAX,
            }
        );
        let bytes = order.to_json().unwrap();
        assert!(!String::from_utf8_lossy(&bytes).contains("somebody"));
        assert_eq!(SegmentOrder::from_json(&bytes).unwrap(), order);
    }

    #[test]
    fn an_order_that_leaves_its_folder_or_is_of_another_version_is_refused() {
        for (field, value) in [
            ("run_folder", "../elsewhere"),
            ("run_folder", "/etc"),
            ("staging_folder", "../../other"),
        ] {
            let mut order = order();
            match field {
                "run_folder" => value.clone_into(&mut order.job.run_folder),
                _ => value.clone_into(&mut order.job.staging_folder),
            }
            let error = SegmentOrder::from_json(&order.to_json().unwrap()).unwrap_err();
            assert_eq!(error.code(), "EL-CORE-022", "{field} {value}: {error}");
        }
        let mut order = order();
        order.schema_version += 1;
        assert!(SegmentOrder::from_json(&order.to_json().unwrap()).is_err());
        assert!(SegmentOrder::from_json(b"[]").is_err());
        assert!(SegmentOrder::from_json(b"").is_err());
    }

    #[test]
    fn the_project_on_the_machine_is_found_from_the_folder_of_the_run() {
        let order = order();
        assert_eq!(
            order.project_of(Path::new("/home/a/easylabs/x1/lab/runs/r1")),
            Some(Path::new("/home/a/easylabs/x1/lab").to_path_buf())
        );
        assert_eq!(order.project_of(Path::new("/home/a/runs/r2")), None);
        assert_eq!(order.project_of(Path::new("/r1")), None);
    }
}
