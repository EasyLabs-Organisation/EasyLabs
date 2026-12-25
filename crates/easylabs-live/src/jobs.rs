//! The jobs of the core as the window sees them: the feed of a job pulls the messages of the
//! core when the window polls it, and a board lists the jobs that still run.
//!
//! Nothing here holds messages: what the window has not read waits in the core, at most
//! its backlog in memory and the rest in the event log of the run. A window that never
//! polls makes nothing grow, and the board still learns when a job ends.

use crate::{
    convert::{end_of, shown_event},
    left::LeftBoard,
    machines::report,
    shown::Shown,
    try_out::output,
};
use easylabs_core::{JobEnd as CoreEnd, JobHandle, JobMessage as CoreMessage};
use easylabs_workbench::{
    ActiveJob, FEED_BATCH, JobFeed, JobId, JobKind, JobMessage, JobSource, JobTicket, RunId, Waker,
};
use std::{
    collections::BTreeMap,
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    task::Wake,
    thread,
    time::{Duration, Instant},
};

/// The code of the core for the end of a job whose thread went away without one.
const NO_WORD: &str = "EL-CORE-023";

/// How long [`JobBoard::wait_until_idle`] waits before it looks at the jobs again.
const LOOK_AGAIN: Duration = Duration::from_millis(20);

/// A job on the board.
#[derive(Debug)]
struct Entry {
    run: RunId,
    kind: JobKind,
    handle: Arc<JobHandle>,
}

/// The jobs the window started that may still run, by number. A job that ended leaves the
/// list the next time it is looked at.
#[derive(Debug, Default)]
pub(crate) struct JobBoard {
    jobs: Mutex<BTreeMap<JobId, Entry>>,
}

impl JobBoard {
    /// The jobs that run now, oldest first.
    pub(crate) fn active(&self) -> Vec<ActiveJob> {
        self.lock()
            .iter()
            .map(|(job, entry)| ActiveJob {
                job: *job,
                run: entry.run.clone(),
                kind: entry.kind,
                machine: entry.handle.machine().map(str::to_owned),
            })
            .collect()
    }

    /// Whether `job` runs now.
    pub(crate) fn runs(&self, job: JobId) -> bool {
        self.lock().contains_key(&job)
    }

    /// Waits until no job runs, at most `limit` (and never longer than the longest wait of
    /// the core); `true` if none runs.
    pub(crate) fn wait_until_idle(&self, limit: Duration) -> bool {
        let deadline = easylabs_core::deadline_after(limit);
        loop {
            if self.lock().is_empty() {
                return true;
            }
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return false;
            }
            thread::sleep(left.min(LOOK_AGAIN));
        }
    }

    fn start(&self, job: JobId, entry: Entry) {
        self.lock().insert(job, entry);
    }

    /// The list, without the jobs that ended.
    fn lock(&self) -> MutexGuard<'_, BTreeMap<JobId, Entry>> {
        let mut jobs = self.jobs.lock().unwrap_or_else(PoisonError::into_inner);
        jobs.retain(|_, entry| !entry.handle.has_ended());
        jobs
    }
}

/// Hands the job `handle` of the core, which does `kind`, to the window: a ticket whose
/// feed pulls the messages of the job from the core. A failure is shown as `shown` shows it;
/// a temporary file the job could not remove goes to `left`.
pub(crate) fn follow(
    handle: JobHandle,
    kind: JobKind,
    board: &Arc<JobBoard>,
    left: &Arc<LeftBoard>,
    shown: Shown,
) -> JobTicket {
    let job = JobId(handle.job().0);
    let run = RunId::new(handle.run_id());
    let handle = Arc::new(handle);
    let entry = Entry {
        run: run.clone(),
        kind,
        handle: Arc::clone(&handle),
    };
    board.start(job, entry);
    let source = CoreSource {
        handle,
        shown,
        left: Arc::clone(left),
        ended: AtomicBool::new(false),
        without_word: AtomicBool::new(false),
    };
    JobTicket {
        job,
        run,
        feed: JobFeed::pulling(Arc::new(source)),
    }
}

/// The messages of a job of the core, as the window shows them.
struct CoreSource {
    handle: Arc<JobHandle>,
    shown: Shown,
    /// Where the temporary files the job could not remove are noted.
    left: Arc<LeftBoard>,
    /// Whether the end was passed on; nothing follows it.
    ended: AtomicBool,
    /// Whether that end was put in by the core for a job that went away without one.
    without_word: AtomicBool,
}

impl JobSource for CoreSource {
    fn pull(&self) -> Vec<JobMessage> {
        let mut messages = Vec::new();
        if self.ended.load(Ordering::SeqCst) {
            return messages;
        }
        while messages.len() < FEED_BATCH {
            match self.handle.next(Duration::ZERO) {
                None => break,
                Some(CoreMessage::Event(event)) => {
                    messages.push(JobMessage::Event(shown_event(&event, &self.shown)));
                }
                Some(CoreMessage::LeftOver(left)) => self.left.note([&left], &self.shown),
                Some(CoreMessage::Output(piece)) => {
                    messages.push(JobMessage::Output(output(piece)));
                }
                Some(CoreMessage::Machine(told)) => {
                    messages.push(JobMessage::Machine(report(told)));
                }
                Some(CoreMessage::Ended(end)) => {
                    let lost = matches!(&end, CoreEnd::Failed(failure) if failure.code == NO_WORD);
                    self.without_word.store(lost, Ordering::SeqCst);
                    self.ended.store(true, Ordering::SeqCst);
                    messages.push(JobMessage::Ended(end_of(end, &self.shown)));
                    break;
                }
            }
        }
        messages
    }

    fn set_waker(&self, waker: Waker) {
        self.handle
            .set_waker(std::task::Waker::from(Arc::new(CallOnWake(waker))));
    }

    fn ended_without_word(&self) -> bool {
        self.without_word.load(Ordering::SeqCst)
    }
}

/// A waker of the window, as the core calls it.
struct CallOnWake(Waker);

impl Wake for CallOnWake {
    fn wake(self: Arc<Self>) {
        (self.0)();
    }

    fn wake_by_ref(self: &Arc<Self>) {
        (self.0)();
    }
}
