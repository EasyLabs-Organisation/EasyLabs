//! Jobs of the core and the messages they send while they run.
//!
//! Nothing between a job and the window grows without a bound, and every feed ends with
//! exactly one [`JobMessage::Ended`]. One call of [`JobFeed::poll`] returns at most
//! [`FEED_BATCH`] messages. There are three kinds of feeds:
//!
//! - [`JobFeed::pulling`] takes its messages from a source that keeps the rest itself and
//!   holds nothing: the core keeps what waits beyond its own backlog in the event log of the
//!   run, so nothing is lost and no job waits for the window.
//! - [`JobFeed::channel`] is filled through a [`JobSender`] and loses nothing either: while
//!   it is full, [`JobSender::send`] waits and [`JobSender::try_send`] hands the message back.
//! - [`JobFeed::with_capacity`] is for a sender that must never wait and can keep nothing:
//!   what does not fit is skipped and counted, the end always gets through.

use crate::{CoreFailure, JobId, MachineReport, RunId, TryOutOutput, Waker, WbError};
use easylabs_ir::Event;
use std::{
    collections::VecDeque,
    fmt,
    sync::{
        Arc, Condvar, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicU64, Ordering},
    },
};

/// The most messages one [`JobFeed::poll`] hands out; the rest wait for the next poll, and
/// the feed asks for one. A feed made with [`JobFeed::channel`] holds one less, so that a
/// poll that empties a full feed asks for no further one.
pub const FEED_BATCH: usize = 1_024;

/// How many other events of a run (start, checkpoint, file, end of the run) a full feed made with
/// [`JobFeed::with_capacity`] still takes beyond its capacity before it skips them too.
pub const JOB_FEED_EVENT_RESERVE: usize = 1_024;

/// How a job ended.
#[derive(Debug, Clone, PartialEq)]
pub enum JobEnd {
    /// It did all it was asked.
    Finished,
    /// It failed.
    Failed(CoreFailure),
    /// It was stopped on request.
    Cancelled,
}

/// One message of a running job.
#[derive(Debug, Clone, PartialEq)]
pub enum JobMessage {
    /// An event of the run, as it is written to its event log.
    Event(Event),
    /// A piece of an answer of "Try it".
    Output(TryOutOutput),
    /// What the machine that computes the run does or uses.
    Machine(MachineReport),
    /// The job ended; nothing follows.
    Ended(JobEnd),
}

/// Where a feed made with [`JobFeed::pulling`] takes its messages from. The source keeps
/// what was not pulled yet; the feed holds nothing.
pub trait JobSource: Send + Sync {
    /// The messages that arrived since the last call, in order, at most [`FEED_BATCH`];
    /// returns without waiting. The end of the job is the last message; after it the source
    /// returns nothing.
    fn pull(&self) -> Vec<JobMessage>;

    /// Asks to be woken whenever a message arrives from now on.
    fn set_waker(&self, waker: Waker);

    /// Whether the job went away without saying how it ended, so that the end the source
    /// handed out was put in for it; see [`JobFeed::ended_without_word`].
    fn ended_without_word(&self) -> bool {
        false
    }
}

/// What a sender meets when its feed is full.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WhenFull {
    /// It waits until the window reads, or gets the message back.
    Keep,
    /// The message is skipped and counted; the end of the job always gets through.
    Skip,
}

/// What a sending and a receiving end share.
struct Shared {
    queue: Mutex<Queue>,
    /// Told whenever the receiving side read something or went away.
    room: Condvar,
    waker: Mutex<Option<Waker>>,
    capacity: usize,
    when_full: WhenFull,
}

/// The messages sent and not read yet, and who is left.
struct Queue {
    waiting: VecDeque<JobMessage>,
    /// The sending ends that are left.
    senders: usize,
    /// Whether the receiving end is left.
    receiver: bool,
    /// Whether an end was sent: nothing after it is handed out, so nothing after it is
    /// queued either.
    ended: bool,
}

impl Queue {
    /// Takes `message`; an end is the last one.
    fn push(&mut self, message: JobMessage) {
        self.ended |= matches!(message, JobMessage::Ended(_));
        self.waiting.push_back(message);
    }
}

impl Shared {
    fn wake(&self) {
        wake(&self.waker);
    }

    fn queue(&self) -> MutexGuard<'_, Queue> {
        lock(&self.queue)
    }

    /// Whether the feed takes `message` while `waiting` messages wait.
    fn takes(&self, message: &JobMessage, waiting: usize) -> bool {
        match (self.when_full, message) {
            (WhenFull::Skip, JobMessage::Ended(_)) => true,
            (WhenFull::Keep, _)
            | (
                WhenFull::Skip,
                JobMessage::Event(Event::Step { .. } | Event::Measures { .. })
                | JobMessage::Output(_)
                | JobMessage::Machine(_),
            ) => waiting < self.capacity,
            (WhenFull::Skip, JobMessage::Event(_)) => {
                waiting < self.capacity.saturating_add(JOB_FEED_EVENT_RESERVE)
            }
        }
    }
}

/// Where the messages of a feed come from.
enum Inner {
    /// Sending ends that fill a queue.
    Channel(Arc<Shared>),
    /// A source the feed pulls from.
    Pulling(Arc<dyn JobSource>),
}

/// What the receiving side has handed out of the end of the job.
#[derive(Default)]
struct Seen {
    /// Whether an end was handed out (sent by the core or put in for it).
    ended: bool,
    /// Whether the end handed out was put in by the feed, because the sending side went
    /// away without one.
    vanished: bool,
}

/// The receiving end of the messages of one job. Reading never blocks.
///
/// The feed always ends with [`JobMessage::Ended`]: when the sending side goes away
/// without one (the core crashed), the feed hands out a failed end (`EL-WB-001`) itself,
/// once, and the waker is called when the last sending end goes away. The first end counts;
/// nothing after it is handed out. One [`poll`](Self::poll) hands out at most
/// [`FEED_BATCH`] messages. What waits while nobody reads is bounded for every kind of feed
/// (see the start of this module); only a feed made with
/// [`with_capacity`](Self::with_capacity) ever skips a message, and it counts what it skips
/// ([`skipped_steps`](Self::skipped_steps), [`skipped_messages`](Self::skipped_messages)).
pub struct JobFeed {
    inner: Inner,
    seen: Mutex<Seen>,
    skipped: Arc<Skipped>,
    /// The waker of the receiving side, to wake it again after a full batch.
    waker: Mutex<Option<Waker>>,
}

/// How many messages were skipped.
#[derive(Default)]
struct Skipped {
    steps: AtomicU64,
    /// Pieces of text, measures and other events, and whatever was sent after the end.
    other: AtomicU64,
}

impl Skipped {
    fn count(&self, message: &JobMessage) {
        let counter = if matches!(message, JobMessage::Event(Event::Step { .. })) {
            &self.steps
        } else {
            &self.other
        };
        counter.fetch_add(1, Ordering::SeqCst);
    }
}

/// The sending end of the messages of one job; held by the core.
pub struct JobSender {
    shared: Arc<Shared>,
    skipped: Arc<Skipped>,
}

impl JobFeed {
    /// A new pair of sending and receiving end that loses nothing. The feed holds fewer than
    /// [`FEED_BATCH`] messages; while it is full, [`JobSender::send`] waits until the
    /// receiving side polls, and [`JobSender::try_send`] hands the message back.
    pub fn channel() -> (JobSender, JobFeed) {
        Self::pair(FEED_BATCH - 1, WhenFull::Keep)
    }

    /// A new pair of sending and receiving end whose sender never waits. The feed holds up
    /// to `capacity` unread messages (at least 1); further steps, what was measured at them and
    /// pieces of text are skipped and counted. Other events of the run still get through up to
    /// [`JOB_FEED_EVENT_RESERVE`] beyond the capacity, the end of the job always. The event
    /// log of the run keeps every step.
    pub fn with_capacity(capacity: usize) -> (JobSender, JobFeed) {
        Self::pair(capacity.max(1), WhenFull::Skip)
    }

    fn pair(capacity: usize, when_full: WhenFull) -> (JobSender, JobFeed) {
        let shared = Arc::new(Shared {
            queue: Mutex::new(Queue {
                waiting: VecDeque::new(),
                senders: 1,
                receiver: true,
                ended: false,
            }),
            room: Condvar::new(),
            waker: Mutex::new(None),
            capacity,
            when_full,
        });
        let feed = Self::new(Inner::Channel(Arc::clone(&shared)));
        let sender = JobSender {
            shared,
            skipped: Arc::clone(&feed.skipped),
        };
        (sender, feed)
    }

    /// A feed that pulls the messages of a job from `source` whenever it is polled. It
    /// closes once it passed on the end of the job.
    pub fn pulling(source: Arc<dyn JobSource>) -> JobFeed {
        Self::new(Inner::Pulling(source))
    }

    fn new(inner: Inner) -> JobFeed {
        JobFeed {
            inner,
            seen: Mutex::new(Seen::default()),
            skipped: Arc::default(),
            waker: Mutex::new(None),
        }
    }

    /// The messages that arrived since the last call, in order, at most [`FEED_BATCH`].
    /// Returns at once. When it returns a full batch, the waker is called again, so that a
    /// receiver that polls only when woken comes back for the rest.
    pub fn poll(&self) -> Vec<JobMessage> {
        let mut seen = lock(&self.seen);
        let mut messages = Vec::new();
        match &self.inner {
            Inner::Channel(shared) => {
                let mut queue = shared.queue();
                while messages.len() < FEED_BATCH {
                    let Some(message) = queue.waiting.pop_front() else {
                        if queue.senders == 0 && !seen.ended {
                            seen.ended = true;
                            seen.vanished = true;
                            messages.push(vanished());
                        }
                        break;
                    };
                    messages.extend(self.admit(&mut seen, message));
                }
                drop(queue);
                shared.room.notify_all();
            }
            Inner::Pulling(source) => {
                for message in source.pull() {
                    messages.extend(self.admit(&mut seen, message));
                }
                seen.vanished = seen.ended && source.ended_without_word();
            }
        }
        drop(seen);
        if messages.len() >= FEED_BATCH {
            // The rest waits for the next poll, which the wake brings.
            wake(&self.waker);
        }
        messages
    }

    /// Whether every message has been read, the end of the job included, and nothing more
    /// can come: the sending side is gone, or the source passed on the end.
    pub fn is_closed(&self) -> bool {
        let mut seen = lock(&self.seen);
        if !seen.ended {
            // The end still has to be read, also the one the core did not send.
            return false;
        }
        match &self.inner {
            Inner::Channel(shared) => {
                let mut queue = shared.queue();
                // Nothing after the end is handed out.
                for message in std::mem::take(&mut queue.waiting) {
                    self.admit(&mut seen, message);
                }
                let closed = queue.senders == 0;
                drop(queue);
                shared.room.notify_all();
                closed
            }
            Inner::Pulling(_) => true,
        }
    }

    /// Whether the end of the job was put in for it: the sending side went away without one
    /// (the core or its worker stopped without a word). Set by the time that end is handed
    /// out.
    pub fn ended_without_word(&self) -> bool {
        lock(&self.seen).vanished
    }

    /// How many steps of the run were skipped because the feed was full or the job had
    /// ended.
    pub fn skipped_steps(&self) -> u64 {
        self.skipped.steps.load(Ordering::SeqCst)
    }

    /// How many pieces of text, measures and other events were skipped because the feed was
    /// full or the job had ended.
    pub fn skipped_messages(&self) -> u64 {
        self.skipped.other.load(Ordering::SeqCst)
    }

    /// Asks to be woken whenever a message arrives from now on. Messages that arrived
    /// before did not wake anyone: call [`poll`](Self::poll) once after setting the waker.
    pub fn set_waker(&self, waker: Waker) {
        *lock(&self.waker) = Some(Arc::clone(&waker));
        match &self.inner {
            Inner::Channel(shared) => *lock(&shared.waker) = Some(waker),
            Inner::Pulling(source) => source.set_waker(waker),
        }
    }

    /// Takes `message` into what is handed out: the one place that decides what an end is.
    /// The first end counts and is handed out, wherever it falls in a poll; nothing after it
    /// is (a second end, or whatever a confused sender sends after it), and that is counted
    /// as skipped.
    fn admit(&self, seen: &mut Seen, message: JobMessage) -> Option<JobMessage> {
        if seen.ended {
            self.skipped.count(&message);
            return None;
        }
        if matches!(message, JobMessage::Ended(_)) {
            seen.ended = true;
        }
        Some(message)
    }
}

impl Drop for JobFeed {
    fn drop(&mut self) {
        if let Inner::Channel(shared) = &self.inner {
            let mut queue = shared.queue();
            queue.receiver = false;
            queue.waiting.clear();
            drop(queue);
            // A sender that waits for room learns that nobody reads any more.
            shared.room.notify_all();
        }
    }
}

/// The end handed out for a job whose sending side went away without one.
fn vanished() -> JobMessage {
    JobMessage::Ended(JobEnd::Failed(
        WbError::TaskPanicked {
            message: "the job stopped without saying how it ended".to_owned(),
        }
        .into(),
    ))
}

/// Calls the waker in `slot`, if there is one, without holding its lock.
fn wake(slot: &Mutex<Option<Waker>>) {
    let waker = lock(slot).clone();
    if let Some(waker) = waker {
        waker();
    }
}

/// Locks `mutex`, also after a panic of another holder: the data stays usable.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl fmt::Debug for JobFeed {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("JobFeed")
            .field("ended", &lock(&self.seen).ended)
            .field("skipped_steps", &self.skipped_steps())
            .finish_non_exhaustive()
    }
}

impl JobSender {
    /// Sends `message` and wakes the receiving side. `false` if nobody receives any more.
    ///
    /// While a feed made with [`JobFeed::channel`] is full, this waits until the receiving
    /// side polls. With [`JobFeed::with_capacity`] it never waits: `false` also says that
    /// the feed was full for the message, which is then counted as skipped (a step, what was
    /// measured at it or a piece of text beyond the capacity, another event beyond the
    /// capacity and the reserve); the end of the job always gets through.
    ///
    /// Whatever is sent after the first end is skipped and counted here, as the feed would
    /// skip it, so that it never piles up unread and no sender waits for room for it.
    pub fn send(&self, message: JobMessage) -> bool {
        let mut queue = self.shared.queue();
        loop {
            if !queue.receiver {
                return false;
            }
            if queue.ended {
                drop(queue);
                self.skipped.count(&message);
                return false;
            }
            if self.shared.takes(&message, queue.waiting.len()) {
                break;
            }
            if self.shared.when_full == WhenFull::Skip {
                drop(queue);
                self.skipped.count(&message);
                return false;
            }
            queue = self
                .shared
                .room
                .wait(queue)
                .unwrap_or_else(PoisonError::into_inner);
        }
        queue.push(message);
        drop(queue);
        self.shared.wake();
        true
    }

    /// Sends `message` without waiting: `Ok(true)` if it is in the feed, `Ok(false)` if
    /// nobody receives any more, and the message back if the feed is full. A message handed
    /// back is not counted as skipped. After the first end nothing more is taken: the message
    /// is skipped and counted, and the answer is `Ok(false)`.
    pub fn try_send(&self, message: JobMessage) -> Result<bool, JobMessage> {
        let mut queue = self.shared.queue();
        if !queue.receiver {
            return Ok(false);
        }
        if queue.ended {
            drop(queue);
            self.skipped.count(&message);
            return Ok(false);
        }
        if !self.shared.takes(&message, queue.waiting.len()) {
            return Err(message);
        }
        queue.push(message);
        drop(queue);
        self.shared.wake();
        Ok(true)
    }
}

impl Clone for JobSender {
    fn clone(&self) -> Self {
        let mut queue = self.shared.queue();
        queue.senders = queue.senders.saturating_add(1);
        drop(queue);
        Self {
            shared: Arc::clone(&self.shared),
            skipped: Arc::clone(&self.skipped),
        }
    }
}

impl Drop for JobSender {
    fn drop(&mut self) {
        let mut queue = self.shared.queue();
        queue.senders = queue.senders.saturating_sub(1);
        let last = queue.senders == 0;
        drop(queue);
        if last {
            // The end of the job can be read now, also one the job did not send. Wake the
            // window for it; a job that sent its end already only costs one frame more.
            self.shared.wake();
        }
    }
}

impl fmt::Debug for JobSender {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("JobSender").finish_non_exhaustive()
    }
}

/// What starting a job returns: its number, its run and the feed of its messages.
#[derive(Debug)]
pub struct JobTicket {
    /// The job, for [`Core::cancel_job`](crate::Core::cancel_job).
    pub job: JobId,
    /// The run the job belongs to.
    pub run: RunId,
    /// The messages of the job.
    pub feed: JobFeed,
}
