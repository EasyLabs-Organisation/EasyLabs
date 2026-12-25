//! A count of the units of work the inner loops do, kept only in the unit tests of this
//! crate.
//!
//! The tests check that encoding and training grow at most about linearly with their
//! input by counting the steps of the inner loops, not by measuring time, so that the check
//! does not depend on the machine. Outside the unit tests nothing is counted.

#[cfg(test)]
use std::cell::Cell;

#[cfg(test)]
thread_local! {
    static STEPS: Cell<u64> = const { Cell::new(0) };
}

/// Counts `units` steps of work.
#[inline]
pub(crate) fn add(units: usize) {
    #[cfg(test)]
    STEPS.with(|steps| steps.set(steps.get().saturating_add(units as u64)));
    #[cfg(not(test))]
    let _ = units;
}

/// The steps counted on this thread since the last call; the count starts again from zero.
#[cfg(test)]
pub(crate) fn take() -> u64 {
    STEPS.with(|steps| steps.replace(0))
}

#[cfg(test)]
mod tests;
