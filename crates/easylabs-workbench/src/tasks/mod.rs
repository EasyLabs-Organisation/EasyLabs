//! Background tasks: every call of the core and every file operation runs here, never in a
//! frame of the window.
//!
//! The window starts a task with [`TaskRunner::spawn`] and keeps the [`TaskHandle`]. Each
//! frame it may [`poll`](TaskHandle::poll) the handle, which never waits. The working thread
//! wakes the window through the [`Waker`] when a task ends or reports progress, so the
//! window draws again only when something changed.

mod context;
mod handle;

pub use context::{Progress, TaskContext};
pub use handle::{TaskHandle, TaskId, TaskPoll, TaskSummary};

use crate::{Clock, CoreFailure, Msg, SystemClock, WbError};
use context::{Alarm, TaskCore};
use handle::{Outcome, Slot};
use std::{
    collections::BTreeMap,
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
        mpsc,
    },
};

/// Asks the window to draw a new frame. Called from working threads.
pub type Waker = Arc<dyn Fn() + Send + Sync>;

/// The most working threads a runner may have.
pub const MAX_TASK_THREADS: usize = 64;

/// The most tasks a runner keeps track of at a time: those that run, wait for a thread, or
/// were cancelled while they waited and still lie in the queue. A further task is refused
/// like one beyond [`MAX_WAITING_TASKS`], so that cancelling and starting again while every
/// thread is held never makes the queue grow. A save is never refused.
pub const MAX_TASKS: usize = 1024;

/// How a [`TaskRunner`] behaves.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TaskOptions {
    /// How often progress may wake the window, at most, per second. The end of a task
    /// always wakes it at once.
    pub max_wakes_per_second: u32,
}

impl Default for TaskOptions {
    /// 30 wakes per second.
    fn default() -> Self {
        Self {
            max_wakes_per_second: 30,
        }
    }
}

/// One task on a working thread. Returns whether the thread is to end after it, because
/// another thread took its place while the task held it.
type Job = Box<dyn FnOnce() -> bool + Send>;
type Active = Arc<Mutex<BTreeMap<u64, Arc<TaskCore>>>>;

/// Runs tasks on a fixed number of working threads.
///
/// A task that is cancelled while it runs may not stop at once (a call that cannot be
/// interrupted). Its thread is then covered by a new one, at most [`MAX_COVER_THREADS`]
/// at a time, so that the other tasks keep running; the held thread ends with its task.
///
/// At most [`MAX_WAITING_TASKS`] tasks wait for a thread. A task started beyond that is
/// not started: it ends at once with [`WbError::TooManyTasks`] (`EL-WB-030`), and
/// [`TaskRunner::refused`] counts it, so that the window can say so. A save
/// ([`TaskRunner::spawn_save`]) is never refused and runs on a thread of its own, so that
/// held threads never keep what the user made from being written.
///
/// Dropping the runner asks every task to stop and lets the threads end after their
/// current work; it waits for none of them. Saves already started are written.
pub struct TaskRunner {
    queue: mpsc::Sender<Job>,
    saves: mpsc::Sender<Job>,
    pool: Arc<Pool>,
    alarm: Arc<Alarm>,
    active: Active,
    next_id: AtomicU64,
    /// The tasks sent to the threads that have not started yet.
    waiting: Arc<AtomicUsize>,
    refused: AtomicU64,
}

impl TaskRunner {
    /// A runner with `threads` working threads that wakes the window through `waker`, with
    /// the real clock and the default [`TaskOptions`].
    pub fn new(waker: Waker, threads: usize) -> Result<Self, WbError> {
        Self::with_options(
            waker,
            threads,
            Arc::new(SystemClock::new()),
            TaskOptions::default(),
        )
    }

    /// A runner with its own clock and options.
    pub fn with_options(
        waker: Waker,
        threads: usize,
        clock: Arc<dyn Clock>,
        options: TaskOptions,
    ) -> Result<Self, WbError> {
        if threads == 0 {
            return Err(WbError::TaskRunner {
                reason: "it needs at least one thread".to_owned(),
            });
        }
        if threads > MAX_TASK_THREADS {
            return Err(WbError::TaskRunner {
                reason: format!("it has at most {MAX_TASK_THREADS} threads, not {threads}"),
            });
        }
        if options.max_wakes_per_second == 0 {
            return Err(WbError::TaskRunner {
                reason: "progress must be allowed to wake the window at least once a second"
                    .to_owned(),
            });
        }
        let (queue, jobs) = mpsc::channel::<Job>();
        let pool = Arc::new(Pool {
            jobs: Mutex::new(jobs),
            base: threads,
            threads: AtomicUsize::new(0),
            next_number: AtomicUsize::new(0),
            closing: AtomicBool::new(false),
        });
        let not_started = |error: std::io::Error| WbError::TaskRunner {
            reason: format!("a thread could not be started: {error}"),
        };
        for _ in 0..threads {
            pool.start_thread().map_err(not_started)?;
        }
        let (saves, save_jobs) = mpsc::channel::<Job>();
        std::thread::Builder::new()
            .name("easylabs-save".to_owned())
            .spawn(move || {
                // Ends when the runner is gone and every save sent has run.
                while let Ok(job) = save_jobs.recv() {
                    job();
                }
            })
            .map_err(not_started)?;
        Ok(Self {
            queue,
            saves,
            pool,
            alarm: Arc::new(Alarm::new(waker, clock, options.max_wakes_per_second)),
            active: Arc::new(Mutex::new(BTreeMap::new())),
            next_id: AtomicU64::new(1),
            waiting: Arc::new(AtomicUsize::new(0)),
            refused: AtomicU64::new(0),
        })
    }

    /// Starts `work` in the background and returns at once.
    ///
    /// `label` says what the task does, for the status bar. A task with `cancellable` set
    /// can be asked to stop. A panic in `work` ends the task with a failure `EL-WB-001`.
    /// When [`MAX_WAITING_TASKS`] tasks wait for a thread already, or [`MAX_TASKS`] tasks
    /// have not left the runner, the task is not started:
    /// its handle ends at once with [`WbError::TooManyTasks`], and [`TaskRunner::refused`]
    /// counts it.
    pub fn spawn<T, F>(&self, label: Msg, cancellable: bool, work: F) -> TaskHandle<T>
    where
        T: Send + 'static,
        F: FnOnce(&TaskContext) -> Result<T, CoreFailure> + Send + 'static,
    {
        // The place in the line is taken before the task is made, in one step, so that
        // tasks started at the same moment never pass the limit together.
        let has_room = self
            .waiting
            .try_update(Ordering::SeqCst, Ordering::SeqCst, |waiting| {
                (waiting < MAX_WAITING_TASKS).then_some(waiting + 1)
            })
            .is_ok();
        if !has_room {
            self.refused.fetch_add(1, Ordering::SeqCst);
            let id = self.next_id.fetch_add(1, Ordering::Relaxed);
            return ended(id, label, cancellable, &self.alarm, WbError::TooManyTasks);
        }
        // The task holds the place until it starts on a thread or is cancelled before.
        let place = Arc::clone(&self.waiting);
        self.start(
            label,
            cancellable,
            Some(&self.pool),
            Some(place),
            &self.queue,
            work,
        )
        .unwrap_or_else(|handle| {
            handle.core.free_place();
            handle
        })
    }

    /// Starts `work`, which writes what the user made (a document, the settings), on the
    /// thread for saves. It is never refused, cannot be cancelled and never waits behind
    /// other tasks, only behind earlier saves.
    pub fn spawn_save<T, F>(&self, label: Msg, work: F) -> TaskHandle<T>
    where
        T: Send + 'static,
        F: FnOnce(&TaskContext) -> Result<T, CoreFailure> + Send + 'static,
    {
        self.start(label, false, None, None, &self.saves, work)
            .unwrap_or_else(|handle| handle)
    }

    /// The number of tasks that were not started because too many waited, since the runner
    /// was made.
    pub fn refused(&self) -> u64 {
        self.refused.load(Ordering::SeqCst)
    }

    /// Whether a task started now would find a place in the line: fewer than
    /// [`MAX_WAITING_TASKS`] tasks wait for a thread, and fewer than [`MAX_TASKS`] have not
    /// left the runner. Another caller may take the place
    /// first, so a task started afterwards can still be refused.
    pub fn has_room(&self) -> bool {
        self.waiting.load(Ordering::SeqCst) < MAX_WAITING_TASKS
            && lock(&self.active).len() < MAX_TASKS
    }

    /// The number of working threads that run now (without the thread for saves): the
    /// threads the runner was made with and the cover threads.
    pub fn working_threads(&self) -> usize {
        self.pool.threads.load(Ordering::SeqCst)
    }

    /// Makes the task and sends it to `queue`; the task holds `place` among the tasks that
    /// wait for a thread, if it is given. `Err` with the ended handle if no thread is left
    /// to take it, or if it holds a place and [`MAX_TASKS`] tasks have not left the runner.
    fn start<T, F>(
        &self,
        label: Msg,
        cancellable: bool,
        pool: Option<&Arc<Pool>>,
        place: Option<Arc<AtomicUsize>>,
        queue: &mpsc::Sender<Job>,
        work: F,
    ) -> Result<TaskHandle<T>, TaskHandle<T>>
    where
        T: Send + 'static,
        F: FnOnce(&TaskContext) -> Result<T, CoreFailure> + Send + 'static,
    {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let core = Arc::new(TaskCore::new(
            id,
            label,
            cancellable,
            Some(Arc::clone(&self.alarm)),
            pool.map(Arc::clone),
        ));
        // A save holds no place among the waiting tasks and is never refused.
        let limited = place.is_some();
        if let Some(waiting) = place {
            core.hold_place(waiting);
        }
        let slot: Slot<T> = Arc::new(Mutex::new(Outcome::Running));
        {
            let mut active = lock(&self.active);
            if limited && active.len() >= MAX_TASKS {
                drop(active);
                self.refused.fetch_add(1, Ordering::SeqCst);
                core.update(|status| status.ended = true);
                *lock(&slot) = Outcome::Finished(Err(WbError::TooManyTasks.into()));
                core.wake_now();
                return Err(TaskHandle { core, slot });
            }
            active.insert(id, Arc::clone(&core));
        }

        let job: Job = {
            let core = Arc::clone(&core);
            let slot = Arc::clone(&slot);
            let active = Arc::clone(&self.active);
            Box::new(move || run(&core, &slot, &active, work))
        };
        if queue.send(job).is_err() {
            lock(&self.active).remove(&id);
            core.update(|status| status.ended = true);
            *lock(&slot) = Outcome::Finished(Err(WbError::TaskRunner {
                reason: "no working thread is left".to_owned(),
            }
            .into()));
            return Err(TaskHandle { core, slot });
        }
        Ok(TaskHandle { core, slot })
    }

    /// The tasks that have not ended, oldest first.
    pub fn active(&self) -> Vec<TaskSummary> {
        lock(&self.active)
            .values()
            .filter(|core| !core.status().ended)
            .map(|core| TaskSummary::of(core))
            .collect()
    }

    /// Whether the runner is done with every task: none runs or waits for a thread, and the
    /// window was woken for the end of each.
    ///
    /// The result of a task can be taken a moment before that wake goes out. Until it has,
    /// the runner is not idle, so that an idle runner never wakes the window afterwards.
    pub fn is_idle(&self) -> bool {
        lock(&self.active).is_empty()
    }
}

impl Drop for TaskRunner {
    fn drop(&mut self) {
        // The threads end after their work; none is started in place of one.
        self.pool.closing.store(true, Ordering::SeqCst);
        for core in lock(&self.active).values() {
            if core.cancellable {
                core.request_cancel();
            }
        }
    }
}

impl std::fmt::Debug for TaskRunner {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("TaskRunner")
            .field("active", &lock(&self.active).len())
            .finish_non_exhaustive()
    }
}

/// The most threads a runner starts in place of threads held by cancelled tasks, at a time.
pub const MAX_COVER_THREADS: usize = 16;

/// The working threads of a runner and the queue they take tasks from.
pub(crate) struct Pool {
    jobs: Mutex<mpsc::Receiver<Job>>,
    /// The number of threads the runner was made with.
    base: usize,
    /// The number of threads that are running.
    threads: AtomicUsize,
    next_number: AtomicUsize,
    /// Set when the runner is dropped.
    closing: AtomicBool,
}

impl Pool {
    fn start_thread(self: &Arc<Self>) -> std::io::Result<()> {
        self.threads.fetch_add(1, Ordering::SeqCst);
        self.start_counted_thread()
    }

    /// Starts a thread that was counted in `threads` already; uncounts it if it does not
    /// start.
    fn start_counted_thread(self: &Arc<Self>) -> std::io::Result<()> {
        let number = self.next_number.fetch_add(1, Ordering::Relaxed);
        let pool = Arc::clone(self);
        let started = std::thread::Builder::new()
            .name(format!("easylabs-task-{number}"))
            .spawn(move || pool.work_loop());
        if started.is_err() {
            self.threads.fetch_sub(1, Ordering::SeqCst);
        }
        started.map(|_| ())
    }

    /// Starts a thread in place of one held by a cancelled task. Returns whether it did:
    /// not after the runner was dropped, not beyond [`MAX_COVER_THREADS`].
    pub(crate) fn cover(self: &Arc<Self>) -> bool {
        if self.closing.load(Ordering::SeqCst) {
            return false;
        }
        // The place is taken in one step, so that cancels at the same moment never pass
        // the limit together.
        let limit = self.base + MAX_COVER_THREADS;
        let reserved = self
            .threads
            .try_update(Ordering::SeqCst, Ordering::SeqCst, |threads| {
                (threads < limit).then_some(threads + 1)
            })
            .is_ok();
        reserved && self.start_counted_thread().is_ok()
    }

    /// The loop of one working thread: run jobs until the runner is gone, or until a job
    /// says that another thread took the place of this one.
    fn work_loop(&self) {
        loop {
            let next = lock(&self.jobs).recv();
            let Ok(job) = next else { break };
            if job() {
                break;
            }
        }
        self.threads.fetch_sub(1, Ordering::SeqCst);
    }
}

/// The most tasks that wait for a thread at a time; see [`TaskRunner::spawn`].
pub const MAX_WAITING_TASKS: usize = 128;

/// A task that ended before it started, with `error`; it wakes the window, so that the
/// frame that looks at it comes.
fn ended<T>(
    id: u64,
    label: Msg,
    cancellable: bool,
    alarm: &Arc<Alarm>,
    error: WbError,
) -> TaskHandle<T> {
    let core = Arc::new(TaskCore::new(
        id,
        label,
        cancellable,
        Some(Arc::clone(alarm)),
        None,
    ));
    core.update(|status| status.ended = true);
    let slot: Slot<T> = Arc::new(Mutex::new(Outcome::Finished(Err(error.into()))));
    core.wake_now();
    TaskHandle { core, slot }
}

/// Locks `mutex`, also after a panic of another holder: the data stays usable.
fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Runs one task on a working thread and hands its outcome to the window. Returns whether
/// another thread took the place of this one while the task ran.
fn run<T, F>(core: &Arc<TaskCore>, slot: &Slot<T>, active: &Active, work: F) -> bool
where
    F: FnOnce(&TaskContext) -> Result<T, CoreFailure>,
{
    // Marked as started before the cancel flag is read: a cancel that comes in between sees
    // the start (and covers the thread), or this sees the cancel.
    core.update(|status| status.started = true);
    core.free_place();
    let outcome = if core.is_cancelled() {
        Outcome::Cancelled
    } else {
        let context = TaskContext::new(Arc::clone(core));
        match catch_unwind(AssertUnwindSafe(|| work(&context))) {
            Ok(Ok(value)) => Outcome::Finished(Ok(value)),
            Ok(Err(_)) if core.is_cancelled() => Outcome::Cancelled,
            Ok(Err(failure)) => Outcome::Finished(Err(failure)),
            Err(payload) => Outcome::Finished(Err(WbError::TaskPanicked {
                message: panic_message(payload.as_ref()),
            }
            .into())),
        }
    };
    // The task counts as ended before its result can be taken, so that the list of running
    // tasks never shows a task whose result the window already has. The result is there
    // before the wake, so that the frame the wake brings finds it. The task leaves the list
    // only after the wake, so that an idle runner owes the window nothing. Whether a thread
    // took the place of this one is read under the same lock that ends the task, so that a
    // cancel decides it either before (and is seen here) or not at all.
    let mut covered = false;
    core.update(|status| {
        status.ended = true;
        covered = status.covered;
    });
    *lock(slot) = outcome;
    core.wake_now();
    lock(active).remove(&core.id);
    covered
}

/// The text of a panic, where it has one.
fn panic_message(payload: &(dyn std::any::Any + Send)) -> String {
    if let Some(text) = payload.downcast_ref::<&str>() {
        (*text).to_owned()
    } else if let Some(text) = payload.downcast_ref::<String>() {
        text.clone()
    } else {
        "the panic carried no message".to_owned()
    }
}
