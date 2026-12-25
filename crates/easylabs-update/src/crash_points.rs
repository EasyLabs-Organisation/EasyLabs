//! Points at which a test ends an update as a power cut would: before every step that changes
//! a file of the program or of the update. Only a build with the feature `crash-points` has
//! them, which the tests of this crate turn on; in every other build [`reached`] does nothing.
//!
//! A test arms one point by its number ([`arm`]); the update runs on the thread of the test,
//! counts the points it passes, and unwinds at the armed one. What a value does when it is
//! dropped on the way is what the system does for a program that dies: files are closed, and
//! the lock ends. A program that plays its part in a test on its own ends for real, at a point
//! with a name ([`end_program_at`]).

#[cfg(feature = "crash-points")]
mod armed {
    use std::{
        cell::{Cell, RefCell},
        panic::resume_unwind,
    };

    /// The exit code of a program that ended at a point ([`end_program_at`]).
    pub const ENDED: i32 = 86;

    thread_local! {
        /// The number of the armed point; 0 for none.
        static AT: Cell<u64> = const { Cell::new(0) };
        /// The points passed since the last [`arm`].
        static PASSED: Cell<u64> = const { Cell::new(0) };
        /// The point at which this program ends, and at which time from now on.
        static END: RefCell<Option<(String, u32)>> = const { RefCell::new(None) };
    }

    /// Arms the point `at` of this thread, counted from 1 from now on; 0 arms none.
    pub fn arm(at: u64) {
        PASSED.set(0);
        AT.set(at);
    }

    /// The points this thread passed since the last [`arm`].
    pub fn passed() -> u64 {
        PASSED.get()
    }

    /// Ends this program when this thread reaches the point `what` for the `time`-th time,
    /// counted from 1: at once, with nothing of what it would still do.
    pub fn end_program_at(what: &str, time: u32) {
        END.set(Some((what.to_owned(), time)));
    }

    /// The point `what`: if it is the armed one, the update ends here.
    pub(crate) fn reached(what: &'static str) {
        let is_end = END.with_borrow_mut(|end| {
            end.as_mut().is_some_and(|(point, left)| {
                *left -= u32::from(point.as_str() == what);
                *left == 0
            })
        });
        if is_end {
            std::process::exit(ENDED);
        }
        PASSED.set(PASSED.get() + 1);
        if AT.get() == PASSED.get() {
            // Without a message: the test expects it.
            resume_unwind(Box::new(what));
        }
    }
}

#[cfg(feature = "crash-points")]
pub(crate) use armed::reached;
#[cfg(feature = "crash-points")]
pub use armed::{ENDED, arm, end_program_at, passed};

/// Does nothing: a build for use has no crash points.
#[cfg(not(feature = "crash-points"))]
#[inline]
pub(crate) fn reached(_what: &'static str) {}
