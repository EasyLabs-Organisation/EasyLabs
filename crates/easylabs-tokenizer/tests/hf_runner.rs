//! The runner of the checks that need files from outside the repository: a skipped check
//! is never a passed one, and a run in which none ran says so in a block of its own.

mod hf_common;

use hf_common::summary;

#[test]
fn a_skipped_check_is_never_counted_as_passed() {
    let (lines, success) = summary(3, 0, 2, false);
    assert!(
        success,
        "without the switch, skipped checks do not fail the run"
    );
    assert_eq!(lines[0], "result: 3 passed; 0 failed; 2 skipped");
    assert!(lines[1].starts_with("NOT CHECKED: 2 of 5 checks did not run"));
    assert!(!lines.iter().any(|line| line.contains("NO CHECK RAN")));
    let (_, success) = summary(3, 0, 2, true);
    assert!(!success, "with the switch, a skipped check fails the run");
}

#[test]
fn a_run_in_which_no_check_ran_ends_with_a_block_of_its_own() {
    for required in [false, true] {
        let (lines, success) = summary(0, 0, 7, required);
        assert_eq!(success, !required);
        let last = lines.len() - 1;
        assert_eq!(lines[last], "=".repeat(78));
        assert_eq!(lines[last - 2], "=".repeat(78));
        assert!(
            lines[last - 1].starts_with("NO CHECK RAN: all 7 checks were skipped"),
            "{lines:?}"
        );
        assert!(lines[last - 1].contains("not a passed test"), "{lines:?}");
    }
}

#[test]
fn a_failed_check_always_fails_the_run() {
    for (passed, skipped, required) in [(0, 0, false), (5, 0, false), (5, 3, false), (0, 3, true)] {
        let (lines, success) = summary(passed, 1, skipped, required);
        assert!(!success, "{lines:?}");
    }
    let (lines, success) = summary(4, 0, 0, true);
    assert!(success);
    assert_eq!(lines, ["result: 4 passed; 0 failed; 0 skipped"]);
}
