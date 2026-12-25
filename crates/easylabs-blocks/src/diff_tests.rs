//! The tests of the line difference.

use super::*;

/// The old and the new text, rebuilt from a difference.
fn rebuilt(diff: &SourceDiff) -> (Vec<&str>, Vec<&str>) {
    let old = diff
        .lines
        .iter()
        .filter(|line| line.change != LineChange::Added);
    let new = diff
        .lines
        .iter()
        .filter(|line| line.change != LineChange::Removed);
    (
        old.map(|line| line.text.as_str()).collect(),
        new.map(|line| line.text.as_str()).collect(),
    )
}

#[test]
fn every_difference_rebuilds_both_texts_with_few_changes() {
    let texts = [
        "",
        "a",
        "b",
        "a\nb\nc",
        "a\nc",
        "c\nb\na",
        "a\nb\nc\nd\ne\nf",
        "x\nb\nc\ny\ne\nz",
        "a\na\na\nb",
        "b\na\na\na",
        "a\r\nb\r\n",
        "q\nw\ne\nr\nt\ny\nu\ni\no\np",
    ];
    for old in texts {
        for new in texts {
            let diff = diff_lines(old, new, u64::MAX);
            let (rebuilt_old, rebuilt_new) = rebuilt(&diff);
            assert_eq!(
                rebuilt_old,
                old.lines().collect::<Vec<_>>(),
                "{old:?} {new:?}"
            );
            assert_eq!(
                rebuilt_new,
                new.lines().collect::<Vec<_>>(),
                "{old:?} {new:?}"
            );
            assert_eq!(diff.is_unchanged(), old.lines().eq(new.lines()));
            for (index, line) in diff.lines.iter().enumerate() {
                if line.change == LineChange::Removed && index > 0 {
                    assert_ne!(diff.lines[index - 1].change, LineChange::Added);
                }
            }
        }
    }
}

#[test]
fn a_changed_line_is_one_removal_and_one_addition_with_line_numbers() {
    let diff = diff_lines("a\nb\nc\n", "a\nB\nc\nd\n", u64::MAX);
    let summary: Vec<(LineChange, Option<usize>, Option<usize>, &str)> = diff
        .lines
        .iter()
        .map(|line| {
            (
                line.change,
                line.old_line,
                line.new_line,
                line.text.as_str(),
            )
        })
        .collect();
    assert_eq!(
        summary,
        vec![
            (LineChange::Same, Some(1), Some(1), "a"),
            (LineChange::Removed, Some(2), None, "b"),
            (LineChange::Added, None, Some(2), "B"),
            (LineChange::Same, Some(3), Some(3), "c"),
            (LineChange::Added, None, Some(4), "d"),
        ]
    );
}

#[test]
fn the_difference_is_as_short_as_possible() {
    let changes = |old: &str, new: &str| {
        diff_lines(old, new, u64::MAX)
            .lines
            .iter()
            .filter(|line| line.change != LineChange::Same)
            .count()
    };
    assert_eq!(changes("a\nb\nc\nd", "a\nc\nd"), 1);
    assert_eq!(changes("a\nb\nc\na\nb\nb\na", "c\nb\na\nb\na\nc"), 5);
    assert_eq!(changes("", "a\nb"), 2);
}

/// Every limit gives a difference that rebuilds both texts: below the work the search
/// needs it is coarse, from there on it is the shortest one.
#[test]
fn a_comparison_stops_at_its_work_limit_and_still_rebuilds_both_texts() {
    let old: String = (0..40).map(|i| format!("old {i}\nsame {i}\n")).collect();
    let new: String = (0..40).map(|i| format!("new {i}\nsame {i}\n")).collect();
    let full = diff_lines(&old, &new, u64::MAX);
    assert!(!full.coarse);
    let mut coarse = 0;
    for limit in [0, 1, 10, 100, 1_000, 10_000, 100_000, 1_000_000] {
        let diff = diff_lines(&old, &new, limit);
        let (rebuilt_old, rebuilt_new) = rebuilt(&diff);
        assert_eq!(rebuilt_old, old.lines().collect::<Vec<_>>(), "{limit}");
        assert_eq!(rebuilt_new, new.lines().collect::<Vec<_>>(), "{limit}");
        if diff.coarse {
            coarse += 1;
            assert!(!diff.is_unchanged());
        } else {
            assert_eq!(diff, full, "{limit}");
        }
    }
    assert!(coarse >= 3, "{coarse}");
    assert!(
        !diff_lines(&old, &old, 0).coarse,
        "equal texts need no search"
    );
}

/// Two large texts without a common line: the shortest difference would keep about
/// (2 * 20 000) squared positions, some gigabytes. With a limit the search stops early.
#[test]
fn a_comparison_of_two_large_different_texts_stays_within_its_limit() {
    let old: String = (0..20_000).map(|i| format!("a{i}\n")).collect();
    let new: String = (0..20_000).map(|i| format!("b{i}\n")).collect();
    let limit = 1_000_000;
    assert!(
        edits(
            &old.lines().collect::<Vec<_>>(),
            &new.lines().collect::<Vec<_>>(),
            limit
        )
        .is_none()
    );
    let diff = diff_lines(&old, &new, limit);
    assert!(diff.coarse);
    assert_eq!(diff.lines.len(), 40_000);
}

#[test]
fn texts_that_differ_only_in_line_breaks_are_not_unchanged() {
    for (old, new) in [("x\n", "x\r\n"), ("x\n", "x"), ("a\nb\n", "a\r\nb\n")] {
        let diff = diff_lines(old, new, u64::MAX);
        assert!(
            diff.lines
                .iter()
                .all(|line| line.change == LineChange::Same),
            "the lines are the same: {old:?} {new:?}"
        );
        assert!(!diff.is_unchanged(), "the bytes differ: {old:?} {new:?}");
    }
    assert!(diff_lines("a\r\nb", "a\r\nb", u64::MAX).is_unchanged());
    assert_eq!(SourceDiff::default(), diff_lines("", "", u64::MAX));
}
