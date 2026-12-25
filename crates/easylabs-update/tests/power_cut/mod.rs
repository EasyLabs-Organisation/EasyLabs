//! The power goes at a step of an update a test chooses.

use easylabs_update::crash_points;
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};

/// Runs `work` until its step number `at`, where the power goes; whether it came that far.
///
/// A test goes on from step to step until `work` comes to its end. So a `work` that fails by
/// itself before that step must not pass for one that was cut: it fails the test, with its own
/// reason.
pub fn cut_at(at: u64, work: impl FnOnce()) -> bool {
    crash_points::arm(at);
    let ended = catch_unwind(AssertUnwindSafe(work));
    let came_that_far = crash_points::passed() >= at;
    crash_points::arm(0);
    match ended {
        Ok(()) => false,
        Err(_) if came_that_far => true,
        Err(why) => resume_unwind(why),
    }
}
