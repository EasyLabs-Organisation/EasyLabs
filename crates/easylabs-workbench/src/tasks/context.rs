//! What a background task sees of itself: its cancel flag and its progress.

use super::Pool;
use crate::{Clock, Msg, Waker};
use std::sync::{
    Arc, Mutex, PoisonError,
    atomic::{AtomicBool, AtomicUsize, Ordering},
};

/// How far a task is.
#[derive(Debug, Clone, PartialEq)]
pub struct Progress {
    /// Units done.
    pub done: u64,
    /// Units in all, if known.
    pub total: Option<u64>,
    /// What the task is doing now, if it says.
    pub note: Option<Msg>,
}

impl Progress {
    /// The share done, from 0 to 1, if the total is known and not zero.
    pub fn fraction(&self) -> Option<f32> {
        let total = self.total.filter(|total| *total > 0)?;
        let share = self.done.min(total) as f64 / total as f64;
        Some(share as f32)
    }
}

/// Wakes the window: at once for the end of a task, at most a set number of times per
/// second for progress.
pub(crate) struct Alarm {
    waker: Waker,
    clock: Arc<dyn Clock>,
    min_gap_ms: u64,
    last_progress_wake: Mutex<Option<u64>>,
}

impl Alarm {
    pub(crate) fn new(waker: Waker, clock: Arc<dyn Clock>, max_wakes_per_second: u32) -> Self {
        Self {
            waker,
            clock,
            min_gap_ms: 1_000_u64.div_ceil(u64::from(max_wakes_per_second.max(1))),
            last_progress_wake: Mutex::new(None),
        }
    }

    pub(crate) fn wake_now(&self) {
        (self.waker)();
    }

    fn wake_for_progress(&self) {
        let now = self.clock.now_ms();
        let mut last = self
            .last_progress_wake
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let due = last.is_none_or(|before| now.saturating_sub(before) >= self.min_gap_ms);
        if due {
            *last = Some(now);
            drop(last);
            (self.waker)();
        }
    }
}

/// The state of one task that does not depend on the type of its result.
pub(crate) struct TaskCore {
    pub(crate) id: u64,
    pub(crate) label: Msg,
    pub(crate) cancellable: bool,
    cancel: AtomicBool,
    pub(crate) status: Mutex<Status>,
    alarm: Option<Arc<Alarm>>,
    /// The threads of the runner, to start one in place of a thread held by a task that was
    /// cancelled while it ran.
    pool: Option<Arc<Pool>>,
    /// The count of tasks that wait for a thread, while this task holds a place in it: the
    /// place is given back once, when the task starts or when it is cancelled before.
    place: Mutex<Option<Arc<AtomicUsize>>>,
}

/// What can change while a task runs.
#[derive(Debug, Clone, Default)]
pub(crate) struct Status {
    pub(crate) started: bool,
    pub(crate) ended: bool,
    pub(crate) progress: Option<Progress>,
    /// Whether a thread was started in place of the one this task holds; that thread then
    /// ends with the task.
    pub(crate) covered: bool,
}

impl TaskCore {
    pub(crate) fn new(
        id: u64,
        label: Msg,
        cancellable: bool,
        alarm: Option<Arc<Alarm>>,
        pool: Option<Arc<Pool>>,
    ) -> Self {
        Self {
            id,
            label,
            cancellable,
            cancel: AtomicBool::new(false),
            status: Mutex::new(Status::default()),
            alarm,
            pool,
            place: Mutex::new(None),
        }
    }

    /// Lets the task hold a place among the tasks that wait for a thread, which was
    /// counted in `waiting` already.
    pub(crate) fn hold_place(&self, waiting: Arc<AtomicUsize>) {
        *self.place.lock().unwrap_or_else(PoisonError::into_inner) = Some(waiting);
    }

    /// Gives back the place the task holds among the tasks that wait for a thread, if it
    /// still holds one.
    pub(crate) fn free_place(&self) {
        let place = self
            .place
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        if let Some(waiting) = place {
            waiting.fetch_sub(1, Ordering::SeqCst);
        }
    }

    pub(crate) fn status(&self) -> Status {
        self.status
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    pub(crate) fn update(&self, change: impl FnOnce(&mut Status)) {
        change(&mut self.status.lock().unwrap_or_else(PoisonError::into_inner));
    }

    pub(crate) fn is_cancelled(&self) -> bool {
        self.cancel.load(Ordering::SeqCst)
    }

    /// Sets the cancel flag. A task that already runs may not look at it (a call that cannot
    /// be interrupted): its thread is then covered by a new one, so that the other tasks
    /// still run.
    pub(crate) fn request_cancel(&self) {
        let first = !self.cancel.swap(true, Ordering::SeqCst);
        if !first {
            return;
        }
        // Decided under the lock of the status, so that the start and the end of the task
        // see it: a task that has not started never starts, so it waits no more, and its
        // place goes to the next task.
        self.update(|status| {
            if !status.started {
                self.free_place();
                return;
            }
            let Some(pool) = &self.pool else {
                return;
            };
            if !status.ended && pool.cover() {
                status.covered = true;
            }
        });
    }

    pub(crate) fn wake_now(&self) {
        if let Some(alarm) = &self.alarm {
            alarm.wake_now();
        }
    }
}

/// Handed to the work of a background task: to see a cancel and to report progress.
#[derive(Clone)]
pub struct TaskContext {
    core: Arc<TaskCore>,
}

impl TaskContext {
    pub(crate) fn new(core: Arc<TaskCore>) -> Self {
        Self { core }
    }

    /// A context that belongs to no runner: nothing listens to its progress, and only
    /// [`cancel`](Self::cancel) cancels it. For calling the core outside the window, for
    /// example from the command line or a test.
    pub fn detached() -> Self {
        Self {
            core: Arc::new(TaskCore::new(0, Msg::new(""), true, None, None)),
        }
    }

    /// Whether the task was asked to stop. Work that can stop should look often, stop
    /// early, leave nothing half made, and return an error (for example
    /// [`WbError::Cancelled`](crate::WbError::Cancelled)).
    pub fn is_cancelled(&self) -> bool {
        self.core.is_cancelled()
    }

    /// Asks the task to stop, as [`TaskHandle::cancel`](crate::TaskHandle::cancel) does
    /// for a task that may be cancelled.
    pub fn cancel(&self) {
        self.core.request_cancel();
    }

    /// Reports that `done` of `total` units are done. Wakes the window, but not more often
    /// than the runner allows; the latest report is always what a poll shows.
    pub fn report(&self, done: u64, total: Option<u64>, note: Option<Msg>) {
        self.core.update(|status| {
            status.progress = Some(Progress { done, total, note });
        });
        if let Some(alarm) = &self.core.alarm {
            alarm.wake_for_progress();
        }
    }
}

impl std::fmt::Debug for TaskContext {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("TaskContext")
            .field("task", &self.core.id)
            .field("cancelled", &self.is_cancelled())
            .finish()
    }
}
