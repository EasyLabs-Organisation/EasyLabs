//! Points at which a test ends the program at once, as a crash, a kill or a power cut
//! would: before every write the core makes to the folder of a run, and in the middle of a
//! line of its event log. Only a build with the feature `crash-points` has them, which the
//! tests of the core turn on; in every other build [`reached`] does nothing.
//!
//! A test arms one point by its number ([`arm`]); the program runs as usual, counts the
//! points it passes, and ends with [`CRASHED`] at the armed one, without unwinding and
//! without running a destructor. A program that ends without reaching it passed fewer
//! points ([`passed`]).

#[cfg(feature = "crash-points")]
mod armed {
    use std::sync::atomic::{AtomicU64, Ordering};

    /// The number of the armed point; 0 for none.
    static AT: AtomicU64 = AtomicU64::new(0);
    /// The points passed since the last [`arm`].
    static PASSED: AtomicU64 = AtomicU64::new(0);

    /// The exit code of a program ended at a crash point.
    pub const CRASHED: i32 = 70;

    /// Arms the point `at`, counted from 1 from now on; 0 arms none.
    pub fn arm(at: u64) {
        PASSED.store(0, Ordering::SeqCst);
        AT.store(at, Ordering::SeqCst);
    }

    /// The points passed since the last [`arm`].
    pub fn passed() -> u64 {
        PASSED.load(Ordering::SeqCst)
    }

    /// The point `what`: if it is the armed one, `before` runs (it writes what a crash in
    /// the middle of a write leaves) and the program ends at once.
    pub(crate) fn reached(what: &str, before: impl FnOnce()) {
        let number = PASSED.fetch_add(1, Ordering::SeqCst).saturating_add(1);
        if AT.load(Ordering::SeqCst) == number {
            before();
            eprintln!("crash point {number}: {what}");
            std::process::exit(CRASHED);
        }
    }
}

#[cfg(feature = "crash-points")]
pub(crate) use armed::reached;
#[cfg(feature = "crash-points")]
pub use armed::{CRASHED, arm, passed};

/// Does nothing: a build for use has no crash points.
#[cfg(not(feature = "crash-points"))]
#[inline]
pub(crate) fn reached(_what: &str, _before: impl FnOnce()) {}
