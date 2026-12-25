//! Keeping one load of a project within its time and its work, and ending it when the
//! caller asks for it.
//!
//! The bounds of a script hold for one call of the block. The acceptance check calls a
//! block thousands of times, so the load keeps bounds of its own: a [`Watch`] over its time
//! and the signal of the caller, and one [`Meter`] per block over the work.

use std::{
    fmt,
    sync::{
        Arc, OnceLock,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

/// A signal that asks a running [`load_project`](crate::load_project) to end. Clones share
/// the same signal, so one can be given to the load and another kept by the interface. A
/// signal that was given stays given; every load needs a new one.
#[derive(Debug, Clone, Default)]
pub struct CancelSignal(Arc<AtomicBool>);

impl CancelSignal {
    /// A signal that has not been given.
    pub fn new() -> Self {
        Self::default()
    }

    /// Asks the load to end. It ends before the next run of the block it is checking.
    pub fn cancel(&self) {
        self.0.store(true, Ordering::SeqCst);
    }

    /// Whether the signal was given.
    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }
}

/// Why a load does not go on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Stop {
    /// The caller asked it to end.
    Cancelled,
    /// Its time is over.
    Time,
    /// The work the checks may do is used up.
    Work,
}

impl fmt::Display for Stop {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Cancelled => "the load was cancelled",
            Self::Time => "the time of the load is over",
            Self::Work => "the work of the checks of the load is used up",
        })
    }
}

/// The time of one load and the signal that ends it.
#[derive(Debug, Clone)]
pub(crate) struct Watch {
    cancel: CancelSignal,
    start: Instant,
    limit: Duration,
}

impl Watch {
    /// Starts the time of a load that may take `max_millis`.
    pub fn start(cancel: &CancelSignal, max_millis: u64) -> Self {
        Self {
            cancel: cancel.clone(),
            start: Instant::now(),
            limit: Duration::from_millis(max_millis),
        }
    }

    /// Whether the load may go on.
    pub fn look(&self) -> Result<(), Stop> {
        if self.cancel.is_cancelled() {
            Err(Stop::Cancelled)
        } else if self.start.elapsed() >= self.limit {
            Err(Stop::Time)
        } else {
            Ok(())
        }
    }
}

/// What the check of one block may still do. The check and the block share it; it is
/// asked before every piece of work, and once it refused, it refuses for good.
#[derive(Debug)]
pub(crate) struct Meter {
    watch: Watch,
    left: AtomicU64,
    stop: OnceLock<Stop>,
}

impl Meter {
    /// A meter that allows `work`, as long as `watch` lets the load go on.
    pub fn new(watch: Watch, work: u64) -> Self {
        Self {
            watch,
            left: AtomicU64::new(work),
            stop: OnceLock::new(),
        }
    }

    /// Takes `work` from what is left, before it is done.
    pub fn take(&self, work: u64) -> Result<(), Stop> {
        if let Some(stop) = self.stop.get() {
            return Err(*stop);
        }
        let taken = self.watch.look().and_then(|()| {
            // One check runs on one thread, so nothing else changes the number meanwhile.
            let left = self.left.load(Ordering::SeqCst);
            let left = left.checked_sub(work).ok_or(Stop::Work)?;
            self.left.store(left, Ordering::SeqCst);
            Ok(())
        });
        taken.inspect_err(|stop| {
            let _ = self.stop.set(*stop);
        })
    }

    /// The work that is left.
    pub fn left(&self) -> u64 {
        self.left.load(Ordering::SeqCst)
    }

    /// Why the meter refused, if it did.
    pub fn stopped(&self) -> Option<Stop> {
        self.stop.get().copied()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LONG: u64 = 3_600_000;

    #[test]
    fn a_meter_gives_exactly_the_work_it_has() {
        let watch = Watch::start(&CancelSignal::new(), LONG);
        let meter = Meter::new(watch, 10);
        assert_eq!(meter.take(4), Ok(()));
        assert_eq!(meter.take(6), Ok(()));
        assert_eq!((meter.left(), meter.stopped()), (0, None));
        assert_eq!(meter.take(0), Ok(()));
        assert_eq!(meter.take(1), Err(Stop::Work));
        assert_eq!(meter.stopped(), Some(Stop::Work));
    }

    #[test]
    fn a_meter_that_refused_once_refuses_for_good() {
        let meter = Meter::new(Watch::start(&CancelSignal::new(), LONG), 10);
        assert_eq!(meter.take(11), Err(Stop::Work));
        assert_eq!(meter.take(1), Err(Stop::Work), "1 would fit what is left");
        assert_eq!(meter.left(), 10);
    }

    #[test]
    fn a_signal_or_the_end_of_the_time_stops_a_meter() {
        let signal = CancelSignal::new();
        let meter = Meter::new(Watch::start(&signal, LONG), 10);
        assert_eq!(meter.take(1), Ok(()));
        signal.clone().cancel();
        assert_eq!(meter.take(1), Err(Stop::Cancelled));

        let over = Watch::start(&CancelSignal::new(), 0);
        assert_eq!(over.look(), Err(Stop::Time));
        assert_eq!(Meter::new(over, 10).take(0), Err(Stop::Time));
    }
}
