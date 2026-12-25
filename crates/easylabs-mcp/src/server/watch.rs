//! The deadlines of a session: a watchdog in a thread of its own that notices a step taking
//! too long, also while the step itself is blocked.

use crate::error::SessionStep;
use std::{
    sync::{Condvar, Mutex, MutexGuard, PoisonError},
    time::{Duration, Instant},
};

/// How long each step of a session may take ([`crate::Server::serve_within`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Deadlines {
    /// The longest wait until the next message is complete (or the input ends): from the
    /// start of the session, and from the end of each answer. A message that arrives a byte
    /// at a time counts from the start of the wait.
    pub waiting: Duration,
    /// The longest time handling one message may take, the command it calls included.
    pub handling: Duration,
    /// The longest time writing one answer may take.
    pub writing: Duration,
}

impl Deadlines {
    /// The deadline of `step`.
    pub fn of(&self, step: SessionStep) -> Duration {
        match step {
            SessionStep::Waiting => self.waiting,
            SessionStep::Handling => self.handling,
            SessionStep::Writing => self.writing,
        }
    }
}

/// A step of a session that took longer than its deadline.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Overdue {
    /// The step.
    pub step: SessionStep,
    /// Its deadline.
    pub limit: Duration,
}

/// What the watchdog and the session share.
#[derive(Debug)]
struct State {
    step: SessionStep,
    since: Instant,
    finished: bool,
    overdue: Option<Overdue>,
}

/// The step a session is in, and since when, for the watchdog to look at.
#[derive(Debug)]
pub(super) struct Watch {
    state: Mutex<State>,
    changed: Condvar,
}

impl Watch {
    /// A watch of a session that is about to wait for its first message.
    pub(super) fn new() -> Self {
        Self {
            state: Mutex::new(State {
                step: SessionStep::Waiting,
                since: Instant::now(),
                finished: false,
                overdue: None,
            }),
            changed: Condvar::new(),
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Notes that the session begins `step` now; refused once a step was overdue.
    pub(super) fn enter(&self, step: SessionStep) -> Result<(), Overdue> {
        let mut state = self.state();
        if let Some(overdue) = state.overdue {
            return Err(overdue);
        }
        state.step = step;
        state.since = Instant::now();
        drop(state);
        self.changed.notify_all();
        Ok(())
    }

    /// The step that was overdue, if one was.
    pub(super) fn overdue(&self) -> Option<Overdue> {
        self.state().overdue
    }

    /// Ends the watch: the watchdog returns without calling anything.
    pub(super) fn finish(&self) {
        self.state().finished = true;
        self.changed.notify_all();
    }

    /// The watchdog: waits until the session is finished, or until a step takes longer
    /// than its deadline; then it notes the step as overdue and calls `on_overdue` once.
    /// A deadline too far away to be reached is no deadline.
    pub(super) fn guard(&self, deadlines: Deadlines, on_overdue: impl FnOnce(Overdue)) {
        let mut state = self.state();
        loop {
            if state.finished {
                return;
            }
            let limit = deadlines.of(state.step);
            let Some(deadline) = state.since.checked_add(limit) else {
                state = self
                    .changed
                    .wait(state)
                    .unwrap_or_else(PoisonError::into_inner);
                continue;
            };
            let now = Instant::now();
            if now >= deadline {
                let overdue = Overdue {
                    step: state.step,
                    limit,
                };
                state.overdue = Some(overdue);
                drop(state);
                on_overdue(overdue);
                return;
            }
            state = self
                .changed
                .wait_timeout(state, deadline - now)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
    }
}
