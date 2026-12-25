//! Jobs: work that runs on a thread of its own and reports through a feed that never
//! blocks the job and never grows without a limit.
//!
//! A caller who does not read holds at most [`BACKLOG`] events of a job in memory. Every
//! event a job passes on is a line of the event log of its run first, and the log is the
//! record of the run; so beyond the backlog the job keeps only where the next events are in
//! the log, and the handle of the caller reads them back from there when the caller gets to
//! them. The caller gets every event, in order, without a gap, and the job never waits for
//! the caller: a caller who does not read can neither slow down nor change the run.
//!
//! Events read back count only as the lines the job wrote: the job keeps where they end and
//! the SHA-256 checksum of their bytes, and the handle checks all of them before it passes
//! the first on. When the log no longer holds them as they were written, nothing more
//! reaches the caller but the end of the job as a failure.

use crate::{
    Failure, MachineReport, TryOutOutput,
    elsewhere::WishCell,
    protocol::{LineRead, read_line_bounded},
    publish::Written,
    text::clean_text,
    worker_process::{CancelSwitch, Inbox, Input, inbox},
};
use easylabs_ir::{Event, LeftOver, MAX_JSON_BYTES};
use sha2::{Digest, Sha256};
use std::{
    collections::VecDeque,
    fmt,
    fs::File,
    io::{BufReader, Seek, SeekFrom},
    panic::{AssertUnwindSafe, catch_unwind},
    path::PathBuf,
    sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError, mpsc::SyncSender},
    task::Waker,
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

/// How many events of a job wait at most in memory for a caller who does not read them.
pub(crate) const BACKLOG: usize = 1_024;

/// The number of a job, unique within one [`Core`](crate::Core).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct JobId(pub u64);

impl fmt::Display for JobId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}", self.0)
    }
}

/// How a job ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JobEnd {
    /// It did all it was asked.
    Finished,
    /// It failed; the event log of its run says so too, if the run had started.
    Failed(Failure),
    /// It was stopped on request; a run keeps its last checkpoint.
    Cancelled,
}

/// One message of a job.
#[derive(Debug, Clone, PartialEq)]
pub enum JobMessage {
    /// An event of the run, after it was written to the event log of the run.
    Event(Event),
    /// A temporary file of the run that could not be removed, named by its path inside the
    /// project. The file it belongs to is complete; [`easylabs_ir::remove_left_over`]
    /// removes it later. The job goes on. A file in the staging folder of the run is reported
    /// only at the end of the job, after that folder was removed, if it is still there.
    LeftOver(LeftOver),
    /// A piece of the answer of a model that is tried out
    /// ([`Core::try_out`](crate::Core::try_out)). It is written nowhere.
    Output(TryOutOutput),
    /// What another machine that computes the run does or uses now. It is written nowhere, it
    /// comes before every event that waits, and of each kind only the latest waits.
    Machine(MachineReport),
    /// The job ended; nothing follows.
    Ended(JobEnd),
}

/// Locks `mutex`; a thread that panicked while it held the lock left a value that is still
/// whole, as every change under these locks is a single step.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What waits for the caller of a job.
#[derive(Debug)]
enum Waiting {
    /// A message, held in memory.
    Message(JobMessage),
    /// Events in a row that are only in the event log.
    InLog(InLog),
}

/// Events in a row that are only in the event log: the first is the line that starts at
/// byte `offset`, the others follow it line by line up to byte `end`.
#[derive(Debug, Clone)]
struct InLog {
    /// Where the first of them starts.
    offset: u64,
    /// How many there are.
    events: u64,
    /// The byte after the last of them.
    end: u64,
    /// The checksum of their lines, line breaks included.
    checksum: Sha256,
    /// Whether each line started where the one before it ended.
    in_a_row: bool,
}

impl InLog {
    fn new(written: &Written) -> Self {
        Self {
            offset: written.offset,
            events: 1,
            end: written.end(),
            checksum: Sha256::new_with_prefix(written.line.as_bytes()),
            in_a_row: true,
        }
    }

    fn push(&mut self, written: &Written) {
        self.events = self.events.saturating_add(1);
        self.in_a_row &= written.offset == self.end;
        self.end = written.end();
        self.checksum.update(written.line.as_bytes());
    }
}

/// The queue between a job and its caller.
#[derive(Debug, Default)]
struct Queue {
    waiting: VecDeque<Waiting>,
    /// The events held in memory in `waiting`.
    held: usize,
    /// The latest word of the machine that computes the run about what it does.
    news: Option<MachineReport>,
    /// The latest word of that machine about what it uses.
    uses: Option<MachineReport>,
    /// Whether the job let go of its end of the queue.
    closed: bool,
    /// Whether the job passed on its end. It is set together with the end, so whoever
    /// reads the end finds it set.
    ended: bool,
}

/// What the thread of a job and the handle of its caller share.
#[derive(Debug, Default)]
struct Shared {
    queue: Mutex<Queue>,
    arrived: Condvar,
    waker: Mutex<Option<Waker>>,
}

impl Shared {
    /// Changes the queue with `change`, then wakes the caller.
    fn push(&self, change: impl FnOnce(&mut Queue)) {
        change(&mut lock(&self.queue));
        self.arrived.notify_all();
        let waker = lock(&self.waker).clone();
        if let Some(waker) = waker {
            waker.wake();
        }
    }
}

/// The sending end of the messages of a job. It never blocks.
#[derive(Debug)]
pub(crate) struct Feed {
    shared: Arc<Shared>,
}

impl Feed {
    /// Passes on `event`, which the event log holds as the line `written`. Beyond
    /// [`BACKLOG`] events that wait, only where it is in the log and what it holds is kept.
    pub(crate) fn event(&self, event: Event, written: Written) {
        self.shared.push(|queue| match queue.waiting.back_mut() {
            // Events after events that wait in the log are the next lines of the log.
            Some(Waiting::InLog(block)) => block.push(&written),
            _ if queue.held < BACKLOG => {
                queue.held += 1;
                queue
                    .waiting
                    .push_back(Waiting::Message(JobMessage::Event(event)));
            }
            _ => queue
                .waiting
                .push_back(Waiting::InLog(InLog::new(&written))),
        });
    }

    /// Passes on a temporary file of the run that could not be removed. It is not a line of
    /// the event log, so it waits in memory, after the events before it; there is one at
    /// most for each file the job writes, and only while another program holds it.
    pub(crate) fn left_over(&self, left: LeftOver) {
        self.shared.push(|queue| {
            queue
                .waiting
                .push_back(Waiting::Message(JobMessage::LeftOver(left)));
        });
    }

    /// Passes on a piece of the answer of a model. It is written nowhere, so it waits in
    /// memory; an answer has at most [`MAX_TRY_OUT_LENGTH`](crate::MAX_TRY_OUT_LENGTH) of
    /// them.
    pub(crate) fn output(&self, output: TryOutOutput) {
        self.shared.push(|queue| {
            queue
                .waiting
                .push_back(Waiting::Message(JobMessage::Output(output)));
        });
    }

    /// What passes on a report of the machine that computes the run, from any thread. It takes
    /// the place of the one before it, so a caller who does not read costs no memory.
    pub(crate) fn machine(&self) -> impl Fn(MachineReport) + Send + Sync + use<> {
        let shared = Arc::clone(&self.shared);
        move |report| {
            shared.push(|queue| {
                let slot = match report {
                    MachineReport::News(_) => &mut queue.news,
                    MachineReport::Use(_) => &mut queue.uses,
                };
                *slot = Some(report);
            });
        }
    }

    /// Passes on the end of the job; nothing follows it.
    pub(crate) fn end(&self, end: JobEnd) {
        self.shared.push(|queue| {
            queue.ended = true;
            queue
                .waiting
                .push_back(Waiting::Message(JobMessage::Ended(end)));
        });
    }
}

impl Drop for Feed {
    fn drop(&mut self) {
        self.shared.push(|queue| queue.closed = true);
    }
}

/// The run a job works on, or whose model it tries out, as its caller sees it.
#[derive(Debug, Clone)]
pub(crate) struct JobRun {
    /// The name of the run.
    pub(crate) run_id: String,
    /// The steps the recipe of the run plans.
    pub(crate) steps: u64,
    /// For a run that is continued, the device its record names.
    pub(crate) recorded_device: Option<String>,
    /// The event log of the run.
    pub(crate) log: PathBuf,
    /// The name of the machine that computes the run, if it is not this computer.
    pub(crate) machine: Option<String>,
}

/// Events the handle reads back from the event log, all of them checked once already.
#[derive(Debug)]
struct FromLog {
    lines: BufReader<File>,
    /// The events still to read.
    left: u64,
    /// Where the next line starts.
    at: u64,
    /// What the job wrote: where the last line ends and the checksum of all of them.
    end: u64,
    expected: Vec<u8>,
    /// The checksum of the lines read so far.
    checksum: Sha256,
}

/// What the handle of a caller keeps between two calls.
#[derive(Debug, Default)]
struct Reading {
    /// Events being read back from the log.
    from_log: Option<FromLog>,
    /// Why events could not be read back from the log; it becomes the end of the job.
    unread: Option<Failure>,
    /// The end, once the caller got it.
    ended: Option<JobEnd>,
}

/// How long a call of the handle waits for a message.
#[derive(Debug, Clone, Copy)]
enum Patience {
    Forever,
    Until(Instant),
}

/// A running or ended job: its number, its run, and the feed of its messages.
///
/// Events come in the order of the event log, without a gap. When events the job kept in
/// the log for the caller can no longer be read back as they were written (the log changed
/// while the job ran), no further event comes: the next message is the end of the job, a
/// failure with the code `EL-CORE-027`, once the job has ended.
#[derive(Debug)]
pub struct JobHandle {
    job: JobId,
    run: JobRun,
    shared: Arc<Shared>,
    reading: Mutex<Reading>,
    control: CancelSwitch,
}

impl JobHandle {
    /// The number of the job, for [`Core::cancel_job`](crate::Core::cancel_job).
    pub fn job(&self) -> JobId {
        self.job
    }

    /// The name of the run the job works on.
    pub fn run_id(&self) -> &str {
        &self.run.run_id
    }

    /// The steps the recipe of the run plans.
    pub fn steps(&self) -> u64 {
        self.run.steps
    }

    /// For a run that is continued, the device the record of the run names: the one it was
    /// made on. None for a new run.
    ///
    /// A run may move to another device; the start of each segment names the device it
    /// computes on ([`Event::Started`]). When that differs from this one, the numbers of the
    /// run may differ from those of a run that stays on one device, so a caller should
    /// show it.
    pub fn recorded_device(&self) -> Option<&str> {
        self.run.recorded_device.as_deref()
    }

    /// The name of the machine that computes the run; none for this computer.
    pub fn machine(&self) -> Option<&str> {
        self.run.machine.as_deref()
    }

    /// The messages that arrived since the last call, in order, at most [`BACKLOG`] events
    /// and the end; call again for more. Returns without waiting for the job. Events the
    /// job kept only in the event log are read back from it here. After the end it returns
    /// nothing.
    pub fn poll(&self) -> Vec<JobMessage> {
        let mut messages = Vec::new();
        while messages.len() < BACKLOG {
            match self.take(Patience::Until(Instant::now())) {
                Some(message @ JobMessage::Ended(_)) => {
                    messages.push(message);
                    break;
                }
                Some(message) => messages.push(message),
                None => break,
            }
        }
        messages
    }

    /// The next message, waiting at most `timeout` for it. After the end it is the end
    /// again.
    pub fn next(&self, timeout: Duration) -> Option<JobMessage> {
        let patience = Instant::now()
            .checked_add(timeout)
            .map_or(Patience::Forever, Patience::Until);
        self.take(patience)
            .or_else(|| self.ended().map(JobMessage::Ended))
    }

    /// Waits until the job ends, passing every message before the end to `visit`, and
    /// returns how it ended.
    pub fn wait_with(&self, visit: &mut dyn FnMut(&JobMessage)) -> JobEnd {
        loop {
            match self.take(Patience::Forever) {
                Some(JobMessage::Ended(end)) => return end,
                Some(message) => visit(&message),
                None => return self.ended().unwrap_or_else(lost_end),
            }
        }
    }

    /// Whether the job has ended, read or not: its end waits for the caller or was taken,
    /// or its thread went away. A caller that does not read the messages of a job learns
    /// here that it no longer runs.
    pub fn has_ended(&self) -> bool {
        let queue = lock(&self.shared.queue);
        queue.ended || queue.closed
    }

    /// Asks the job to stop. A run writes a checkpoint and ends as cancelled; a worker that
    /// does not stop in time is ended.
    pub fn cancel(&self) {
        self.control.cancel();
    }

    /// Asks to be woken whenever a message arrives from now on. Messages that arrived
    /// before did not wake anyone: call [`poll`](Self::poll) once after setting it.
    pub fn set_waker(&self, waker: Waker) {
        *lock(&self.shared.waker) = Some(waker);
    }

    /// The end, once the caller got it.
    fn ended(&self) -> Option<JobEnd> {
        lock(&self.reading).ended.clone()
    }

    /// The next message, waiting as `patience` allows; none if none came in time or the
    /// caller already got the end.
    fn take(&self, patience: Patience) -> Option<JobMessage> {
        let mut reading = lock(&self.reading);
        if reading.ended.is_some() {
            return None;
        }
        loop {
            if let Some(event) = read_back(&mut reading) {
                return Some(JobMessage::Event(event));
            }
            let next = {
                let mut queue = lock(&self.shared.queue);
                loop {
                    let report = queue.news.take().or_else(|| queue.uses.take());
                    if let Some(report) = report {
                        break Some(Waiting::Message(JobMessage::Machine(report)));
                    }
                    if let Some(waiting) = queue.waiting.pop_front() {
                        if matches!(waiting, Waiting::Message(JobMessage::Event(_))) {
                            queue.held -= 1;
                        }
                        break Some(waiting);
                    }
                    if queue.closed {
                        break None;
                    }
                    queue = match patience {
                        Patience::Forever => self
                            .shared
                            .arrived
                            .wait(queue)
                            .unwrap_or_else(PoisonError::into_inner),
                        Patience::Until(deadline) => {
                            let left = deadline.saturating_duration_since(Instant::now());
                            if left.is_zero() {
                                return None;
                            }
                            self.shared
                                .arrived
                                .wait_timeout(queue, left)
                                .unwrap_or_else(PoisonError::into_inner)
                                .0
                        }
                    };
                }
            };
            // Once events could not be read back, the caller saw a broken run: nothing
            // reaches it any more but the end, as a failure.
            let end = match next {
                Some(Waiting::Message(JobMessage::Event(_))) if reading.unread.is_some() => {
                    continue;
                }
                Some(Waiting::Message(JobMessage::Event(event))) => {
                    return Some(JobMessage::Event(event));
                }
                // A temporary file that stays is no event of the run: it is reported also
                // after events could not be read back, as the file is there either way. A
                // job that passes on an answer has no events.
                Some(Waiting::Message(
                    message @ (JobMessage::LeftOver(_)
                    | JobMessage::Output(_)
                    | JobMessage::Machine(_)),
                )) => {
                    return Some(message);
                }
                Some(Waiting::InLog(block)) => {
                    if reading.unread.is_none() {
                        open_log(&mut reading, &self.run.log, &block);
                    }
                    continue;
                }
                Some(Waiting::Message(JobMessage::Ended(end))) => end,
                // The thread of the job went away without its end.
                None => lost_end(),
            };
            // Events that could not be read back make the end a failure: the caller did not
            // see the whole run.
            let end = reading.unread.take().map_or(end, JobEnd::Failed);
            reading.ended = Some(end.clone());
            return Some(JobMessage::Ended(end));
        }
    }
}

/// Starts reading back the events `block` from the log at `path`. Every line of the block is
/// checked first, against where it has to end and the checksum of what the job wrote; only
/// then is the first event passed on.
fn open_log(reading: &mut Reading, path: &std::path::Path, block: &InLog) {
    let at_start = || {
        File::open(path)
            .and_then(|mut file| {
                file.seek(SeekFrom::Start(block.offset))?;
                Ok(FromLog::new(BufReader::new(file), block))
            })
            .map_err(|error| error.to_string())
    };
    let checked = if block.in_a_row {
        at_start().and_then(|mut whole| {
            while whole.left > 0 {
                whole.next_line()?;
            }
            Ok(())
        })
    } else {
        Err("its lines were not written one after the other".to_owned())
    };
    match checked.and_then(|()| at_start()) {
        Ok(from_log) => reading.from_log = Some(from_log),
        Err(detail) => not_read_back(reading, &detail),
    }
}

impl FromLog {
    fn new(lines: BufReader<File>, block: &InLog) -> Self {
        Self {
            lines,
            left: block.events,
            at: block.offset,
            end: block.end,
            expected: block.checksum.clone().finalize().to_vec(),
            checksum: Sha256::new(),
        }
    }

    /// The next line, checked: it ends before the end of the events, and the last one ends
    /// exactly there with the checksum the job recorded.
    fn next_line(&mut self) -> Result<Vec<u8>, String> {
        let line = match read_line_bounded(&mut self.lines, MAX_JSON_BYTES) {
            Ok(LineRead::Line(line)) => line,
            Ok(LineRead::TooLong) => return Err("a line is too long".to_owned()),
            Ok(LineRead::End { .. }) => return Err("the log ends before them".to_owned()),
            Err(error) => return Err(error.to_string()),
        };
        self.checksum.update(&line);
        self.checksum.update(b"\n");
        let length = u64::try_from(line.len()).unwrap_or(u64::MAX);
        self.at = self.at.saturating_add(length).saturating_add(1);
        self.left = self.left.saturating_sub(1);
        let changed = || "the log no longer holds them as they were written".to_owned();
        if self.left == 0 {
            let found = self.checksum.clone().finalize().to_vec();
            if self.at != self.end || found != self.expected {
                return Err(changed());
            }
        } else if self.at >= self.end {
            return Err(changed());
        }
        Ok(line)
    }
}

/// The next event being read back from the log, if one is.
fn read_back(reading: &mut Reading) -> Option<Event> {
    let from_log = reading.from_log.as_mut()?;
    let read = from_log.next_line().and_then(|line| {
        std::str::from_utf8(&line)
            .map_err(|error| error.to_string())
            .and_then(|text| Event::from_line(text).map_err(|error| error.to_string()))
    });
    match read {
        Ok(event) => {
            if from_log.left == 0 {
                reading.from_log = None;
            }
            Some(event)
        }
        Err(detail) => {
            not_read_back(reading, &detail);
            None
        }
    }
}

/// Records that the events being read back from the log could not be; they are skipped and
/// the job ends as failed for the caller.
fn not_read_back(reading: &mut Reading, detail: &str) {
    reading.from_log = None;
    if reading.unread.is_none() {
        reading.unread = Some(Failure::new(
            "EL-CORE-027",
            format!(
                "events the job kept in the event log of its run for the caller could not be \
                 read back from there ({}); the log changed while the job ran, so the caller \
                 did not see the whole run",
                clean_text(detail, false, 256)
            ),
        ));
    }
}

/// The end of a job whose thread went away without saying how it ended.
fn lost_end() -> JobEnd {
    JobEnd::Failed(Failure::new(
        "EL-CORE-023",
        "the job stopped without reporting how it ended",
    ))
}

/// What the core keeps of a job to cancel it and to wait for its thread.
#[derive(Debug)]
pub(crate) struct JobEntry {
    pub(crate) control: CancelSwitch,
    pub(crate) thread: Option<JoinHandle<()>>,
    /// The wish about a run another machine computes: such a run is let go of, not stopped,
    /// when the core ends.
    pub(crate) away: Option<WishCell>,
}

/// Starts `body` on a thread of its own as job `job` of the run `run`.
///
/// `body` gets the inbox of the job (the lines of its worker and the requests to cancel), a
/// sending end for the thread that reads the worker, and the feed; what it returns is sent
/// as the last message. A panic in `body` ends the job as failed, after the values it owned
/// were dropped (which ends its worker).
pub(crate) fn spawn_job<Body>(job: JobId, run: JobRun, body: Body) -> (JobHandle, JobEntry)
where
    Body: FnOnce(Inbox, SyncSender<Input>, &Feed) -> JobEnd + Send + 'static,
{
    let (inputs, for_readers, control) = inbox();
    let shared = Arc::new(Shared::default());
    let feed = Feed {
        shared: Arc::clone(&shared),
    };
    let thread = thread::spawn(move || {
        let end = catch_unwind(AssertUnwindSafe(|| body(inputs, for_readers, &feed)))
            .unwrap_or_else(|_| {
                JobEnd::Failed(Failure::new(
                    "EL-CORE-024",
                    "the job stopped with an internal error; its worker was ended",
                ))
            });
        feed.end(end);
    });
    (
        JobHandle {
            job,
            run,
            shared,
            reading: Mutex::new(Reading::default()),
            control: control.clone(),
        },
        JobEntry {
            control,
            thread: Some(thread),
            away: None,
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, sync::mpsc};

    /// A job whose body writes `count` step events to the log at `log` and passes each on,
    /// then waits for `go` before it ends as finished.
    fn steps_job(log: &std::path::Path, count: u64, go: mpsc::Receiver<()>) -> JobHandle {
        let run = JobRun {
            run_id: "r1".to_owned(),
            steps: count,
            recorded_device: None,
            log: log.to_owned(),
            machine: None,
        };
        let path = log.to_owned();
        let (handle, _entry) = spawn_job(JobId(1), run, move |_inputs, _readers, feed| {
            let mut writer = crate::publish::EventWriter::create(&path).unwrap();
            for step in 1..=count {
                let event = Event::Step {
                    step,
                    loss: 1.0,
                    learning_rate: 0.1,
                };
                let offset = writer.append(&event).unwrap();
                feed.event(event, offset);
            }
            let _ = go.recv();
            JobEnd::Finished
        });
        handle
    }

    /// A job whose body writes `first` step events to the log at `log` and passes each on,
    /// waits for `go`, writes `then` more the same way, and ends as finished.
    fn phased_job(
        log: &std::path::Path,
        first: u64,
        then: u64,
        go: mpsc::Receiver<()>,
    ) -> JobHandle {
        let run = JobRun {
            run_id: "r1".to_owned(),
            steps: first + then,
            recorded_device: None,
            log: log.to_owned(),
            machine: None,
        };
        let path = log.to_owned();
        let (handle, _entry) = spawn_job(JobId(1), run, move |_inputs, _readers, feed| {
            let mut writer = crate::publish::EventWriter::create(&path).unwrap();
            let mut write = |step: u64| {
                let event = Event::Step {
                    step,
                    loss: 1.0,
                    learning_rate: 0.1,
                };
                let written = writer.append(&event).unwrap();
                feed.event(event, written);
            };
            (1..=first).for_each(&mut write);
            let _ = go.recv();
            (first + 1..=first + then).for_each(&mut write);
            JobEnd::Finished
        });
        handle
    }

    /// Waits until the log at `log` holds `lines` lines.
    fn await_lines(log: &std::path::Path, lines: u64) {
        while fs::read(log).map_or(0, |bytes| bytes.iter().filter(|b| **b == b'\n').count())
            < lines as usize
        {
            thread::sleep(Duration::from_millis(5));
        }
    }

    /// Every message of `job` up to its end, read with `next`.
    fn read_to_end(job: &JobHandle) -> Vec<JobMessage> {
        let mut messages = Vec::new();
        loop {
            let message = job.next(Duration::from_secs(60)).unwrap();
            let ended = matches!(message, JobMessage::Ended(_));
            messages.push(message);
            if ended {
                return messages;
            }
        }
    }

    /// The caller saw an unbroken run of events from step 1, nothing after the break, and
    /// an end that is not a clean one.
    fn assert_broken_off(messages: &[JobMessage], what: &str) {
        let steps = step_numbers(messages);
        let broken = steps
            .iter()
            .zip(1_u64..)
            .find(|(step, expected)| **step != *expected);
        assert!(
            broken.is_none(),
            "{what}: the events have a gap or come twice: step {broken:?} (found, expected)"
        );
        assert_eq!(
            steps.len(),
            BACKLOG,
            "{what}: events of the broken part were shown"
        );
        match messages.last() {
            Some(JobMessage::Ended(JobEnd::Failed(failure))) => {
                assert_eq!(failure.code, "EL-CORE-027", "{what}: {failure}");
            }
            other => panic!("{what}: {other:?}"),
        }
    }

    #[test]
    fn nothing_follows_a_break_in_the_events_read_back_but_the_failure() {
        let folder = std::env::temp_dir().join(format!("easylabs-break-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).unwrap();
        let first = BACKLOG as u64 + 100;
        // The log loses its last 50 lines while the job waits; later lines of the job land
        // where they were. The caller takes the events that wait in the log before the job
        // writes more, which it keeps in memory then.
        let log = folder.join("cut.jsonl");
        let (go, wait) = mpsc::channel();
        let job = phased_job(&log, first, 100, wait);
        await_lines(&log, first);
        let bytes = fs::read(&log).unwrap();
        let cut = bytes
            .iter()
            .enumerate()
            .filter(|(_, byte)| **byte == b'\n')
            .nth(first as usize - 51)
            .unwrap()
            .0;
        fs::write(&log, &bytes[..=cut]).unwrap();
        let mut messages = Vec::new();
        for _ in 0..BACKLOG {
            messages.push(job.next(Duration::from_secs(60)).unwrap());
        }
        if let Some(message) = job.next(Duration::from_millis(1)) {
            messages.push(message);
        }
        go.send(()).unwrap();
        messages.extend(read_to_end(&job));
        assert_broken_off(&messages, "a log cut while the job ran");
        assert!(job.poll().is_empty());
        assert_eq!(job.next(Duration::ZERO), messages.last().cloned());
        // A line of the log changed in its place, with the same length: an event the job
        // never passed on.
        let log = folder.join("changed.jsonl");
        let (go, wait) = mpsc::channel();
        let job = phased_job(&log, first, 0, wait);
        await_lines(&log, first);
        let text = fs::read_to_string(&log).unwrap();
        let changed = text.replacen("\"step\":1050,", "\"step\":1051,", 1);
        assert_ne!(changed, text);
        fs::write(&log, changed).unwrap();
        go.send(()).unwrap();
        assert_broken_off(&read_to_end(&job), "a line changed while the job ran");
        fs::remove_dir_all(&folder).unwrap();
    }

    fn step_numbers(messages: &[JobMessage]) -> Vec<u64> {
        messages
            .iter()
            .filter_map(|message| match message {
                JobMessage::Event(event) => Some(event.step()),
                JobMessage::Ended(_) => None,
                JobMessage::LeftOver(_) | JobMessage::Output(_) | JobMessage::Machine(_) => {
                    panic!("unexpected: {message:?}")
                }
            })
            .collect()
    }

    #[test]
    fn events_beyond_the_backlog_are_read_back_from_the_log_or_the_job_fails() {
        let folder = std::env::temp_dir().join(format!("easylabs-backlog-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).unwrap();
        let count = 3 * BACKLOG as u64;
        for damaged in [false, true] {
            let log = folder.join(format!("events-{damaged}.jsonl"));
            let (go, wait) = mpsc::channel();
            let job = steps_job(&log, count, wait);
            // Wait until every event is in the log, without reading the feed.
            while fs::read(&log).map_or(0, |bytes| bytes.iter().filter(|b| **b == b'\n').count())
                < count as usize
            {
                thread::sleep(Duration::from_millis(5));
            }
            let waiting = lock(&job.shared.queue).waiting.len();
            assert!(waiting <= BACKLOG + 1, "{waiting} entries wait");
            if damaged {
                // The log loses its second half while the job runs.
                let bytes = fs::read(&log).unwrap();
                fs::write(&log, &bytes[..bytes.len() / 2]).unwrap();
            }
            go.send(()).unwrap();
            let mut messages = Vec::new();
            loop {
                let message = job.next(Duration::from_secs(60)).unwrap();
                let ended = matches!(message, JobMessage::Ended(_));
                messages.push(message);
                if ended {
                    break;
                }
            }
            let steps = step_numbers(&messages);
            match messages.last() {
                Some(JobMessage::Ended(JobEnd::Finished)) if !damaged => {
                    assert_eq!(steps, (1..=count).collect::<Vec<_>>());
                }
                Some(JobMessage::Ended(JobEnd::Failed(failure))) if damaged => {
                    assert_eq!(failure.code, "EL-CORE-027", "{failure}");
                    // What was read is in order and without a gap.
                    assert_eq!(steps, (1..=steps.len() as u64).collect::<Vec<_>>());
                    assert!(steps.len() < count as usize);
                }
                other => panic!("damaged {damaged}: {other:?}"),
            }
            // Nothing follows the end; asking again gives the end again.
            assert!(job.poll().is_empty());
            assert_eq!(job.next(Duration::ZERO), messages.last().cloned());
        }
        fs::remove_dir_all(&folder).unwrap();
    }
}
