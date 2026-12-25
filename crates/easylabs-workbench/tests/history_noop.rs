//! A change that changes nothing leaves the history as it is, the steps that can be
//! redone included.

use easylabs_workbench::SnapshotHistory;

#[test]
fn a_change_that_changes_nothing_keeps_what_can_be_redone() {
    let mut history = SnapshotHistory::new(10);
    history.commit(1, 2, None);
    assert_eq!(history.undo(), Some(1));
    assert!(history.can_redo());

    history.commit(1, 1, None);
    assert!(
        history.can_redo(),
        "nothing changed, so the redo step stays"
    );
    history.commit(1, 1, Some(7));
    assert!(history.can_redo(), "also with a merge key");
    assert_eq!(history.redo(), Some(2));
    assert!(!history.can_redo());
}

#[test]
fn a_real_change_still_drops_what_can_be_redone() {
    let mut history = SnapshotHistory::new(10);
    history.commit(1, 2, None);
    history.undo();
    history.commit(1, 3, None);
    assert!(!history.can_redo());
    assert_eq!(history.undo(), Some(1));
}
