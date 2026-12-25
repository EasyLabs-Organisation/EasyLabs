//! The count of steps of a run, kept by the worker itself: the engine's counter is a value
//! that can come from a checkpoint file, so it is checked at every step, never trusted.

use crate::{codes, failure::failure};
use easylabs_core::Failure;

/// The steps done after one more step, once the engine counted that step as the run does:
/// it reports the step with the number of steps before it (`reported == before`) and holds
/// one step more afterwards (`after == before + 1`).
pub(crate) fn counted_step(before: u64, reported: u64, after: u64) -> Result<u64, Failure> {
    let expected = before.checked_add(1);
    match expected {
        Some(expected) if reported == before && after == expected => Ok(expected),
        _ => Err(failure(
            codes::STEP_COUNT,
            format!(
                "the engine reported step {reported} and holds {after} steps after it, but the \
                 run had done {before} steps before it; the run is not continued with a count \
                 it cannot trust"
            ),
        )),
    }
}

/// Checks that the engine holds `held` steps where the run is at step `expected`, before
/// the first step of a segment.
pub(crate) fn check_start(expected: u64, held: u64) -> Result<(), Failure> {
    if held == expected {
        Ok(())
    } else {
        Err(failure(
            codes::STEP_COUNT,
            format!("the engine holds {held} steps where the run begins at step {expected}"),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::{check_start, counted_step};
    use crate::codes;

    #[test]
    fn a_step_counts_only_when_the_engine_counted_it_as_the_run_does() {
        assert_eq!(counted_step(0, 0, 1).unwrap(), 1);
        assert_eq!(counted_step(41, 41, 42).unwrap(), 42);
        for (before, reported, after) in [
            (3, 4, 4),
            (3, 3, 3),
            (3, 3, 5),
            (3, u64::MAX, 0),
            (u64::MAX, u64::MAX, 0),
        ] {
            let refused = counted_step(before, reported, after).unwrap_err();
            assert_eq!(
                refused.code,
                codes::STEP_COUNT,
                "{before} {reported} {after}"
            );
        }
        assert!(check_start(10, 10).is_ok());
        assert_eq!(
            check_start(0, u64::MAX).unwrap_err().code,
            codes::STEP_COUNT
        );
    }
}
