//! The form history knows whether undo and redo have led back to the saved value.

use easylabs_workbench::SnapshotHistory;

#[test]
fn undo_back_to_the_saved_value_is_not_a_change() {
    let mut history = SnapshotHistory::new(10);
    assert!(!history.is_modified());
    history.commit(1, 2, None);
    assert!(history.is_modified());
    history.mark_saved();
    assert!(!history.is_modified());
    history.commit(2, 3, None);
    assert!(history.is_modified());
    assert_eq!(history.undo(), Some(2));
    assert!(!history.is_modified(), "back at the saved value");
    assert_eq!(history.undo(), Some(1));
    assert!(history.is_modified(), "before the saved value");
    assert_eq!(history.redo(), Some(2));
    assert!(!history.is_modified());
}

#[test]
fn typing_on_after_the_save_is_a_change_until_taken_back() {
    let mut history = SnapshotHistory::new(10);
    history.commit("a".to_owned(), "ab".to_owned(), Some(1));
    history.mark_saved();
    history.commit("ab".to_owned(), "abc".to_owned(), Some(1));
    assert!(history.is_modified());
    assert_eq!(history.undo(), Some("ab".to_owned()));
    assert!(!history.is_modified(), "the saved step was not merged into");
}

#[test]
fn a_merge_that_leads_back_is_no_change() {
    let mut history = SnapshotHistory::new(10);
    history.commit(1, 2, Some(1));
    history.commit(2, 1, Some(1));
    assert!(!history.is_modified());
    assert!(!history.can_undo());
}

#[test]
fn a_dropped_old_step_keeps_the_saved_value_known() {
    let mut history = SnapshotHistory::new(1);
    history.commit(1, 2, None);
    history.mark_saved();
    history.commit(2, 3, None);
    assert!(history.is_modified());
    assert_eq!(history.undo(), Some(2));
    assert!(!history.is_modified());
}
