//! The side of a background task the window holds.

use super::context::{Progress, TaskCore};
use crate::{CoreFailure, Msg};
use std::sync::{Arc, Mutex, PoisonError};

/// The number of a background task, unique within its runner.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TaskId(pub u64);

/// What [`TaskHandle::poll`] says about a task.
#[derive(Debug, PartialEq)]
pub enum TaskPoll<T> {
    /// The task has not ended; its latest progress, if it reported any.
    Running(Option<Progress>),
    /// The task ended with this result. Handed out once; later polls say
    /// [`Collected`](Self::Collected).
    Done(Result<T, CoreFailure>),
    /// The task was cancelled before it started, or its work gave up after the cancel.
    Cancelled,
    /// The result was handed out by an earlier poll.
    Collected,
}

/// Where the result of a task waits for the window.
pub(crate) enum Outcome<T> {
    Running,
    Finished(Result<T, CoreFailure>),
    Cancelled,
    Collected,
}

pub(crate) type Slot<T> = Arc<Mutex<Outcome<T>>>;

/// The window's hold on a background task. Every method returns at once.
pub struct TaskHandle<T> {
    pub(crate) core: Arc<TaskCore>,
    pub(crate) slot: Slot<T>,
}

impl<T> TaskHandle<T> {
    /// The number of the task.
    pub fn id(&self) -> TaskId {
        TaskId(self.core.id)
    }

    /// The state of the task now.
    pub fn poll(&self) -> TaskPoll<T> {
        let mut outcome = self.slot.lock().unwrap_or_else(PoisonError::into_inner);
        match std::mem::replace(&mut *outcome, Outcome::Collected) {
            Outcome::Running => {
                *outcome = Outcome::Running;
                drop(outcome);
                TaskPoll::Running(self.core.status().progress)
            }
            Outcome::Finished(result) => TaskPoll::Done(result),
            Outcome::Cancelled => {
                *outcome = Outcome::Cancelled;
                TaskPoll::Cancelled
            }
            Outcome::Collected => TaskPoll::Collected,
        }
    }

    /// Asks the task to stop. `false` if it may not be cancelled or has already ended.
    ///
    /// A task that has not started yet never starts. Running work sees the request through
    /// [`TaskContext::is_cancelled`](crate::TaskContext::is_cancelled); if it gives up, the
    /// task ends as [`TaskPoll::Cancelled`], and if it finishes anyway, its result is handed
    /// out as usual, because what it did has happened.
    pub fn cancel(&self) -> bool {
        if !self.core.cancellable || self.core.status().ended {
            return false;
        }
        self.core.request_cancel();
        true
    }

    /// Whether a cancel was asked for and the task has not ended yet.
    pub fn is_cancelling(&self) -> bool {
        self.core.is_cancelled() && !self.core.status().ended
    }

    /// The label the task was started with.
    pub fn label(&self) -> &Msg {
        &self.core.label
    }
}

impl<T> std::fmt::Debug for TaskHandle<T> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("TaskHandle")
            .field("id", &self.core.id)
            .field("label", &self.core.label)
            .finish_non_exhaustive()
    }
}

/// One line of the list of running tasks, for the status bar.
#[derive(Debug, Clone, PartialEq)]
pub struct TaskSummary {
    /// The task.
    pub id: TaskId,
    /// What it does.
    pub label: Msg,
    /// Its latest progress.
    pub progress: Option<Progress>,
    /// Whether it may be cancelled.
    pub cancellable: bool,
    /// Whether a cancel was asked for.
    pub cancelling: bool,
    /// Whether its work has started; a task may wait for a free thread.
    pub started: bool,
}

impl TaskSummary {
    pub(crate) fn of(core: &TaskCore) -> Self {
        let status = core.status();
        Self {
            id: TaskId(core.id),
            label: core.label.clone(),
            progress: status.progress,
            cancellable: core.cancellable,
            cancelling: core.is_cancelled(),
            started: status.started,
        }
    }
}
