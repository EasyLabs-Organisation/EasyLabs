//! The clock that time limits are measured with.
//!
//! A runtime reads the time for its limits (the longest silence of a command, the grace
//! period after a cancel) from a [`Clock`]. In a program that is always the
//! [`SystemClock`]. Tests can put a [`ManualClock`] in its place: it stands until the test
//! moves it on, so that no limit runs out by accident on a slow or busy computer, and a
//! limit runs out exactly where the test says so.
//!
//! The waits between two looks (how often a loop looks for new data or a cancel) and the
//! pauses before a repeated attempt stay real time: they say how often something is looked
//! at, not how long it may take at most.

use std::{
    sync::{
        Mutex, PoisonError,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

/// Where the time for time limits comes from.
pub trait Clock: std::fmt::Debug + Send + Sync {
    /// The time now. It never goes back.
    fn now(&self) -> Instant;
}

/// The clock of the system.
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> Instant {
        Instant::now()
    }
}

/// A clock that stands until it is moved on with [`ManualClock::advance`]. Meant for tests.
#[derive(Debug)]
pub struct ManualClock {
    start: Instant,
    moved: Mutex<Duration>,
    reads: AtomicU64,
}

impl ManualClock {
    /// A clock that stands at the moment it is made.
    pub fn new() -> Self {
        Self {
            start: Instant::now(),
            moved: Mutex::new(Duration::ZERO),
            reads: AtomicU64::new(0),
        }
    }

    /// Moves the clock on by `by`.
    pub fn advance(&self, by: Duration) {
        let mut moved = self.moved.lock().unwrap_or_else(PoisonError::into_inner);
        *moved = moved.saturating_add(by);
    }

    /// How far the clock was moved on since it was made.
    pub fn moved(&self) -> Duration {
        *self.moved.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// How often the time was read with [`Clock::now`]. A test can wait for a new reading
    /// to know that whoever reads the clock has come round to look at it again.
    pub fn reads(&self) -> u64 {
        self.reads.load(Ordering::SeqCst)
    }
}

impl Default for ManualClock {
    fn default() -> Self {
        Self::new()
    }
}

impl Clock for ManualClock {
    fn now(&self) -> Instant {
        let moved = self.moved();
        self.reads.fetch_add(1, Ordering::SeqCst);
        self.start + moved
    }
}

#[cfg(test)]
mod tests {
    use super::{Clock, ManualClock, SystemClock};
    use std::time::Duration;

    #[test]
    fn a_manual_clock_stands_until_it_is_moved_on_and_counts_its_readings() {
        let clock = ManualClock::new();
        let first = clock.now();
        std::thread::sleep(Duration::from_millis(5));
        assert_eq!(clock.now(), first);
        clock.advance(Duration::from_millis(400));
        assert_eq!(clock.now() - first, Duration::from_millis(400));
        assert_eq!(clock.moved(), Duration::from_millis(400));
        assert_eq!(clock.reads(), 3);
    }

    #[test]
    fn the_system_clock_goes_on() {
        let first = SystemClock.now();
        std::thread::sleep(Duration::from_millis(5));
        assert!(SystemClock.now() > first);
    }
}
