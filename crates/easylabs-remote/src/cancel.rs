//! The signal that stops a running operation.

use crate::{Clock, SystemClock};
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

/// Asks a running operation to stop. Clones share the signal, so the interface keeps one
/// and gives another to the operation.
///
/// Every blocking call of this crate looks at the signal at least once per
/// [`RemoteLimits::poll_interval`](crate::RemoteLimits::poll_interval) while it waits, and
/// between requests; a single request is bounded by its own time limit.
#[derive(Debug, Clone, Default)]
pub struct Cancel {
    flag: Arc<AtomicBool>,
    /// The signal was given to let go of a run, not to stop it.
    left: Arc<AtomicBool>,
    /// The signal counts as given once any of them has passed.
    deadlines: Vec<Deadline>,
}

/// A moment after which the signal counts as given, and the clock it is read on.
#[derive(Debug, Clone)]
struct Deadline {
    at: Instant,
    clock: Arc<dyn Clock>,
}

impl Cancel {
    /// A signal that has not been given.
    pub fn new() -> Self {
        Self::default()
    }

    /// A signal that is also given once `deadline` has passed. It has its own flag.
    pub fn with_deadline(deadline: Instant) -> Self {
        Self::with_deadline_on(Arc::new(SystemClock), deadline)
    }

    /// A signal that is also given once `clock` has passed `deadline`. It has its own flag.
    /// With the [`clock`](crate::RemoteRuntime::clock) of a runtime, a deadline is
    /// measured the same way as the time limits of that runtime.
    pub fn with_deadline_on(clock: Arc<dyn Clock>, deadline: Instant) -> Self {
        Self {
            deadlines: vec![Deadline {
                at: deadline,
                clock,
            }],
            ..Self::default()
        }
    }

    /// The signal for what is still to do once this one was given: it is given after `limit`,
    /// measured on `clock` from now on, or as soon as the run is let go of
    /// ([`Cancel::leave`]).
    pub(crate) fn last_wait(&self, clock: Arc<dyn Clock>, limit: Duration) -> Self {
        Self {
            left: Arc::clone(&self.left),
            ..Self::default()
        }
        .within(clock, limit)
    }

    /// This signal for one step of an operation that may take `limit` at most, measured on
    /// `clock` from now on: it is given with this one, and also once the time is up.
    pub(crate) fn within(&self, clock: Arc<dyn Clock>, limit: Duration) -> Self {
        let mut step = self.clone();
        let now = clock.now();
        // A limit too far away for the clock is none.
        if let Some(at) = now.checked_add(limit) {
            step.deadlines.push(Deadline { at, clock });
        }
        step
    }

    /// Gives the signal.
    pub fn cancel(&self) {
        self.flag.store(true, Ordering::SeqCst);
    }

    /// Gives the signal and says that a run that was started goes on without this computer:
    /// it is not asked to stop, and the follow ends with
    /// [`RemoteError::LetGo`](crate::RemoteError::LetGo). Everything else ends as after
    /// [`Cancel::cancel`]: a run whose files are still being sent is not started. It also
    /// ends the wait for a run that was asked to stop before.
    pub fn leave(&self) {
        self.left.store(true, Ordering::SeqCst);
    }

    /// Whether a run is let go of.
    pub(crate) fn is_left(&self) -> bool {
        self.left.load(Ordering::SeqCst)
    }

    /// Whether the signal was given to stop a run, and nobody let go of the run since.
    pub(crate) fn stops(&self) -> bool {
        self.is_cancelled() && !self.is_left()
    }

    /// Whether the signal was given or the deadline has passed.
    pub fn is_cancelled(&self) -> bool {
        self.flag.load(Ordering::SeqCst)
            || self.is_left()
            || self.deadlines.iter().any(|end| end.clock.now() >= end.at)
    }

    /// An error if the signal was given.
    pub(crate) fn check(&self) -> Result<(), crate::RemoteError> {
        if self.is_cancelled() {
            Err(crate::RemoteError::Cancelled)
        } else {
            Ok(())
        }
    }

    /// The one rule for the end of an operation, at its one exit: once the signal is
    /// given, every operation ends as a cancel, whatever it did meanwhile. An answer that
    /// arrived anyway, a broken connection, a silence, a time limit and any other error
    /// all become [`RemoteError::Cancelled`](crate::RemoteError::Cancelled); only an error
    /// that tells what the cancel left behind (a run that may still be going, a machine
    /// that may exist, a sign-in kept here only) keeps its kind, with the cancel as its
    /// cause (see [`RemoteError::is_cancelled`](crate::RemoteError::is_cancelled)).
    ///
    /// So a caller never has to guess: after a cancel, [`RemoteError::is_cancelled`] holds
    /// for the result of every operation of every runtime. What an operation finished
    /// before it saw the signal stays done (a file sent, a machine released); an operation
    /// that would leave something behind undoes it before it ends.
    pub(crate) fn finish<T>(
        &self,
        result: Result<T, crate::RemoteError>,
    ) -> Result<T, crate::RemoteError> {
        self.finish_undoing(result, |result| match result {
            Ok(_) => crate::RemoteError::Cancelled,
            Err(error) => error,
        })
    }

    /// [`Cancel::finish`] for an operation that leaves something behind when it succeeds
    /// (a machine, a stored sign-in): once the signal is given, `undo` gets the result,
    /// takes back what the operation left, and says what remains; that error then ends the
    /// operation, by the rule of [`Cancel::finish`]. The signal is read once, here, so an
    /// operation either keeps its result or is undone, never neither.
    pub(crate) fn finish_undoing<T>(
        &self,
        result: Result<T, crate::RemoteError>,
        undo: impl FnOnce(Result<T, crate::RemoteError>) -> crate::RemoteError,
    ) -> Result<T, crate::RemoteError> {
        if self.is_cancelled() {
            Err(undo(result).after_cancel())
        } else {
            result
        }
    }
}

/// Sleeps for `duration` in steps of `step`, and stops early when `cancel` is given. The
/// pause is real time on every clock: it is a wait before trying again, not a time limit.
pub(crate) fn pause(
    duration: std::time::Duration,
    step: std::time::Duration,
    cancel: &Cancel,
) -> Result<(), crate::RemoteError> {
    let end = Instant::now() + duration;
    loop {
        cancel.check()?;
        let now = Instant::now();
        if now >= end {
            return Ok(());
        }
        std::thread::sleep(step.min(end - now));
    }
}

#[cfg(test)]
mod tests {
    use super::Cancel;
    use crate::{Clock, ManualClock, RemoteError};
    use std::{sync::Arc, time::Duration};

    #[test]
    fn a_step_ends_with_its_time_or_with_the_whole_operation() {
        let clock = Arc::new(ManualClock::new());
        let whole = Cancel::new();
        let step = whole.within(clock.clone(), Duration::from_secs(5));
        assert!(!step.is_cancelled());
        clock.advance(Duration::from_secs(5));
        assert!(step.is_cancelled(), "the time of the step is up");
        assert!(!whole.is_cancelled(), "the operation goes on");
        let step = whole.within(clock.clone(), Duration::from_secs(5));
        whole.cancel();
        assert!(step.is_cancelled(), "the operation was cancelled");
        let whole = Cancel::with_deadline_on(clock.clone(), clock.now() + Duration::from_secs(1));
        let step = whole.within(clock.clone(), Duration::from_secs(5));
        clock.advance(Duration::from_secs(1));
        assert!(step.is_cancelled(), "a deadline of the operation holds too");
    }

    #[test]
    fn what_is_still_to_do_has_its_own_time_and_ends_when_the_run_is_let_go_of() {
        let clock = Arc::new(ManualClock::new());
        let whole = Cancel::new();
        whole.cancel();
        assert!(!whole.is_left());
        let last = whole.last_wait(clock.clone(), Duration::from_secs(5));
        assert!(!last.is_cancelled(), "a cancel leaves time for the end");
        clock.advance(Duration::from_secs(5));
        assert!(last.is_cancelled(), "but not without a limit");
        let last = whole.last_wait(clock.clone(), Duration::from_secs(5));
        whole.leave();
        assert!(last.is_cancelled() && last.is_left());
        let open = Cancel::new();
        open.leave();
        assert!(open.is_cancelled(), "letting go ends every operation");
    }

    #[test]
    fn after_a_cancel_every_result_is_a_cancel_and_what_was_left_behind_is_named() {
        let broken = || RemoteError::Disconnected { reason: "reset" };
        let network = || RemoteError::Network {
            reason: "the request failed",
            kind: None,
        };
        let quiet = || RemoteError::TimedOut { what: "a request" };
        let checksum = || RemoteError::ChecksumMismatch;
        let given = Cancel::new();
        given.cancel();
        for error in [
            broken(),
            network(),
            quiet(),
            checksum(),
            RemoteError::NotSignedIn,
            RemoteError::Cancelled,
        ] {
            assert_eq!(given.finish::<()>(Err(error)), Err(RemoteError::Cancelled));
        }
        // An answer that came anyway is a cancel too.
        assert_eq!(given.finish(Ok(3)), Err(RemoteError::Cancelled));
        // What the cancel left behind keeps its kind, with the cancel as its cause.
        let machine = crate::PlainCode::new("easylabs-1").expect("code");
        let left = RemoteError::MachineMayExist {
            cause: Box::new(network()),
            machine: machine.clone(),
            release: Box::new(network()),
        };
        let ended = given.finish::<()>(Err(left)).expect_err("an error");
        assert_eq!(
            ended,
            RemoteError::MachineMayExist {
                cause: Box::new(RemoteError::Cancelled),
                machine,
                release: Box::new(network()),
            }
        );
        assert!(ended.is_cancelled());
        // Without the signal every result is what it is.
        let open = Cancel::new();
        assert_eq!(open.finish::<()>(Err(network())), Err(network()));
        assert_eq!(open.finish(Ok(3)), Ok(3));
    }
}
