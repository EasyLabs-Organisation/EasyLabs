//! What a detection knows about its probes while they run: their answers, and the helper
//! programs they started.
//!
//! **Rule.** A detection does not return while a helper program one of its probes started
//! may still run: the end of every helper is confirmed by events (the end of the process
//! and the end of both of its output pipes, which every process that holds them must have
//! closed), not assumed after a pause. Once the detection has returned, no probe of it can
//! start a helper any more. Once its caller has given it up, every helper is stopped.
//!
//! [`crate::detect`] keeps a [`Ledger`]. A probe thread runs its probe inside
//! [`Ledger::run_as`], so that a helper started on that thread ([`Watch::current`]) is
//! entered in the ledger before it starts ([`Watch::start`]) and leaves it when it is
//! confirmed gone (the last [`Helper`] is dropped).

use crate::{Findings, ProbeError};
use std::cell::RefCell;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// How often a detection looks whether it was given up, and a helper whether its detection
/// was.
pub(crate) const LOOK: Duration = Duration::from_millis(50);

/// What a probe thread hands back: its result (`None` after a panic) and the time it took.
pub(crate) type Answer = (Option<Result<Findings, ProbeError>>, Duration);

/// The state of the probes of one detection.
#[derive(Debug)]
struct State {
    /// For each probe: its answer, once it gave one.
    answers: Vec<Option<Answer>>,
    /// For each probe: the helpers it started that are not confirmed gone yet.
    helpers: Vec<usize>,
    /// For each probe: whether it started a helper.
    used: Vec<bool>,
    /// Whether the detection has returned: then no helper may start.
    closed: bool,
    /// Whether the caller gave the detection up: then no helper may start or go on.
    given_up: bool,
    /// Whether the detection waits for helpers past its time limit (for the tests).
    waiting: bool,
}

/// The probes of one detection, their answers and their helpers.
#[derive(Debug)]
pub(crate) struct Ledger {
    state: Mutex<State>,
    changed: Condvar,
}

thread_local! {
    /// The ledger and the place of the probe this thread runs, if it runs one.
    static CURRENT: RefCell<Option<(Arc<Ledger>, usize)>> = const { RefCell::new(None) };
}

impl Ledger {
    /// A ledger for `count` probes.
    pub(crate) fn new(count: usize) -> Arc<Self> {
        Arc::new(Self {
            state: Mutex::new(State {
                answers: (0..count).map(|_| None).collect(),
                helpers: vec![0; count],
                used: vec![false; count],
                closed: false,
                given_up: false,
                waiting: false,
            }),
            changed: Condvar::new(),
        })
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        // A panic while the lock was held leaves counts that are still whole numbers.
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Runs `probe` as the probe at `index` on this thread: a helper it starts is entered
    /// in this ledger.
    pub(crate) fn run_as<R>(self: &Arc<Self>, index: usize, probe: impl FnOnce() -> R) -> R {
        CURRENT.with(|current| *current.borrow_mut() = Some((Arc::clone(self), index)));
        let result = probe();
        CURRENT.with(|current| *current.borrow_mut() = None);
        result
    }

    /// Keeps the answer of the probe at `index`.
    pub(crate) fn answer(&self, index: usize, answer: Answer) {
        let mut state = self.lock();
        if let Some(slot) = state.answers.get_mut(index) {
            *slot = Some(answer);
        }
        self.changed.notify_all();
    }

    /// Waits for the answers, then closes the ledger and gives them, and whether the
    /// detection was given up.
    ///
    /// Until `deadline`, or until `given_up` says that nobody waits for the answers any more,
    /// it waits until every probe has answered. Past it, it waits only for the probes that
    /// started a helper: until every such helper is confirmed gone and every such probe has
    /// answered, but not past `grace` (a helper the system cannot end must not hold the
    /// detection forever). A probe that has not answered then is abandoned: it stays `None`.
    /// After this, no helper can start.
    pub(crate) fn collect(
        &self,
        deadline: Instant,
        grace: Instant,
        given_up: &dyn Fn() -> bool,
    ) -> (Vec<Option<Answer>>, bool) {
        let mut state = self.lock();
        while state.answers.iter().any(Option::is_none) {
            let left = deadline.saturating_duration_since(Instant::now());
            state.given_up = given_up();
            if state.given_up || left.is_zero() {
                break;
            }
            state = self.wait(state, left.min(LOOK));
        }
        loop {
            let pending = (0..state.answers.len()).any(|index| {
                state.helpers[index] > 0 || (state.used[index] && state.answers[index].is_none())
            });
            if !pending {
                break;
            }
            state.waiting = true;
            self.changed.notify_all();
            let left = grace.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            state = self.wait(state, left);
        }
        state.closed = true;
        self.changed.notify_all();
        (std::mem::take(&mut state.answers), state.given_up)
    }

    fn wait<'a>(&self, state: MutexGuard<'a, State>, left: Duration) -> MutexGuard<'a, State> {
        self.changed
            .wait_timeout(state, left)
            .map_or_else(|poisoned| poisoned.into_inner().0, |(state, _)| state)
    }

    /// Waits until the detection waits for helpers past its time limit (`true`) or has
    /// returned without (`false`).
    #[cfg(test)]
    pub(crate) fn until_the_detection_waits(&self) -> bool {
        let mut state = self.lock();
        while !state.waiting && !state.closed {
            state = self
                .changed
                .wait(state)
                .unwrap_or_else(std::sync::PoisonError::into_inner);
        }
        state.waiting
    }
}

/// The detection the probe on this thread belongs to, and its place in it.
#[derive(Debug, Clone)]
pub(crate) struct Watch {
    ledger: Arc<Ledger>,
    index: usize,
}

impl Watch {
    /// The detection the probe running on this thread belongs to, if it runs in one.
    pub(crate) fn current() -> Option<Self> {
        CURRENT.with(|current| {
            current.borrow().as_ref().map(|(ledger, index)| Self {
                ledger: Arc::clone(ledger),
                index: *index,
            })
        })
    }

    /// The ledger this watch enters helpers in.
    #[cfg(test)]
    pub(crate) fn ledger(&self) -> &Arc<Ledger> {
        &self.ledger
    }

    /// Whether the detection was given up: then a helper of it ends.
    pub(crate) fn given_up(&self) -> bool {
        self.ledger.lock().given_up
    }

    /// Enters a helper about to start. `None` if the detection has already returned or was
    /// given up: then the helper must not start.
    pub(crate) fn start(&self) -> Option<Helper> {
        let mut state = self.ledger.lock();
        if state.closed || state.given_up {
            return None;
        }
        if let Some(count) = state.helpers.get_mut(self.index) {
            *count += 1;
        }
        if let Some(used) = state.used.get_mut(self.index) {
            *used = true;
        }
        Some(Helper {
            watch: self.clone(),
        })
    }
}

/// A helper entered in a ledger. Dropping it says that the helper is gone.
#[derive(Debug)]
pub(crate) struct Helper {
    watch: Watch,
}

impl Drop for Helper {
    fn drop(&mut self) {
        let ledger = &self.watch.ledger;
        let mut state = ledger.lock();
        if let Some(count) = state.helpers.get_mut(self.watch.index) {
            *count = count.saturating_sub(1);
        }
        ledger.changed.notify_all();
    }
}
