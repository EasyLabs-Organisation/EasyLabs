//! The runner of the test programs that need something from outside the repository: a
//! check that could not run is counted as skipped, never as passed, and a run that is
//! required to check everything fails when one was skipped.

mod common;

use common::{
    largest_difference,
    runner::{Check, Outcome, tally},
};
use std::panic::catch_unwind;

fn passes() -> Outcome {
    Outcome::Passed
}

fn cannot_run() -> Outcome {
    Outcome::Skipped("the files are not there".to_owned())
}

fn breaks() -> Outcome {
    panic!("the check does not hold")
}

#[test]
fn a_skipped_check_is_never_counted_as_passed() {
    let cases: [(&[Check], [usize; 3]); 5] = [
        (&[("one", passes)], [1, 0, 0]),
        (&[("one", cannot_run)], [0, 0, 1]),
        (&[("one", passes), ("two", cannot_run)], [1, 0, 1]),
        (&[("one", cannot_run), ("two", breaks)], [0, 1, 1]),
        (
            &[("one", cannot_run), ("two", cannot_run), ("three", passes)],
            [1, 0, 2],
        ),
    ];
    for (checks, [passed, failed, skipped]) in cases {
        for required in [false, true] {
            let counts = tally(checks, &[], "SOME_VARIABLE", required);
            assert_eq!(
                (counts.passed, counts.failed, counts.skipped),
                (passed, failed, skipped)
            );
            // A failure always fails the run; a skipped check only when every check has
            // to run.
            assert_eq!(
                counts.succeeds(required),
                failed == 0 && !(required && skipped > 0)
            );
        }
    }
}

#[test]
fn a_required_run_that_selects_no_check_fails() {
    // A filter that matches no check, or a program without checks, runs nothing: the run
    // proves nothing, and a run that is required to check everything fails.
    let checks: &[Check] = &[("loads_the_model", passes), ("trains", passes)];
    let none = ["no_such_check".to_owned()];
    for (checks, filters) in [(checks, &none[..]), (&[][..], &[][..])] {
        let counts = tally(checks, filters, "SOME_VARIABLE", true);
        assert_eq!((counts.passed, counts.failed, counts.skipped), (0, 0, 0));
        assert_eq!(counts.filtered, checks.len());
        assert!(!counts.succeeds(true), "{counts:?}");
        // Not required, an empty selection is a visible empty run, not a failure.
        assert!(counts.succeeds(false), "{counts:?}");
    }
}

#[test]
fn a_comparison_does_not_pass_over_a_nan_or_a_missing_value() {
    // The largest of the differences lets NaN vanish: the maximum of 0 and NaN is 0.
    let plain = [f64::NAN, 0.0].into_iter().fold(0.0, f64::max);
    assert_eq!(plain, 0.0);
    assert_eq!(largest_difference(&[1.0, 2.5], &[1.0, 2.0]), 0.5);
    let broken: [(&[f32], &[f64]); 4] = [
        (&[f32::NAN, 1.0], &[0.0, 1.0]),
        (&[0.0, 1.0], &[f64::NAN, 1.0]),
        (&[0.0], &[0.0, 1.0]),
        (&[f32::INFINITY], &[f64::INFINITY]),
    ];
    for (found, expected) in broken {
        let compared = catch_unwind(|| largest_difference(found, expected));
        assert!(compared.is_err(), "{found:?} against {expected:?}");
    }
}

#[test]
fn a_filter_keeps_the_checks_whose_name_contains_it() {
    let checks: &[Check] = &[("loads_the_model", cannot_run), ("trains", passes)];
    let counts = tally(checks, &["train".to_owned()], "SOME_VARIABLE", true);
    assert_eq!((counts.passed, counts.skipped, counts.filtered), (1, 0, 1));
    assert!(counts.succeeds(true));
    let counts = tally(checks, &["model".to_owned()], "SOME_VARIABLE", true);
    assert_eq!((counts.passed, counts.skipped, counts.filtered), (0, 1, 1));
    assert!(!counts.succeeds(true));
}
