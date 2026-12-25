//! When the graph is checked, and whether an answer is still wanted.

use easylabs_workbench::{DEFAULT_QUIET_MS, DiagnosisScheduler};

#[test]
fn a_check_is_due_only_after_the_quiet_time() {
    let mut scheduler = DiagnosisScheduler::new(200);
    scheduler.on_edit(1, 1_000);
    assert_eq!(scheduler.due(1_000), None);
    assert_eq!(scheduler.due(1_199), None);
    assert_eq!(scheduler.due(1_200), Some(1));
}

#[test]
fn each_edit_moves_the_check_back() {
    let mut scheduler = DiagnosisScheduler::new(200);
    scheduler.on_edit(1, 0);
    scheduler.on_edit(2, 150);
    scheduler.on_edit(3, 300);
    assert_eq!(scheduler.due(450), None);
    assert_eq!(scheduler.due(500), Some(3));
}

#[test]
fn a_check_is_given_out_once_per_edit() {
    let mut scheduler = DiagnosisScheduler::new(10);
    scheduler.on_edit(4, 0);
    assert_eq!(scheduler.due(10), Some(4));
    assert_eq!(scheduler.due(20), None);
    scheduler.on_edit(5, 30);
    assert_eq!(scheduler.due(40), Some(5));
}

#[test]
fn nothing_is_due_before_the_first_edit() {
    let mut scheduler = DiagnosisScheduler::default();
    assert_eq!(scheduler.quiet_ms(), DEFAULT_QUIET_MS);
    assert_eq!(DEFAULT_QUIET_MS, 200);
    assert_eq!(scheduler.due(10_000), None);
    assert_eq!(scheduler.wait_ms(10_000), None);
}

#[test]
fn only_the_answer_for_the_newest_revision_is_taken() {
    let mut scheduler = DiagnosisScheduler::new(10);
    assert!(!scheduler.accept(1));
    scheduler.on_edit(1, 0);
    assert!(scheduler.accept(1));
    assert_eq!(scheduler.due(10), Some(1));
    scheduler.on_edit(2, 20);
    assert!(!scheduler.accept(1), "an edit came after the check began");
    assert!(scheduler.accept(2));
}

#[test]
fn the_window_can_ask_how_long_to_wait() {
    let mut scheduler = DiagnosisScheduler::new(200);
    scheduler.on_edit(1, 100);
    assert_eq!(scheduler.wait_ms(100), Some(200));
    assert_eq!(scheduler.wait_ms(250), Some(50));
    assert_eq!(scheduler.wait_ms(300), Some(0));
    assert_eq!(scheduler.due(300), Some(1));
    assert_eq!(scheduler.wait_ms(300), None, "after the check nobody waits");
}

#[test]
fn a_clock_that_goes_back_does_not_make_a_check_early() {
    let mut scheduler = DiagnosisScheduler::new(200);
    scheduler.on_edit(1, 1_000);
    assert_eq!(scheduler.due(500), None);
    assert_eq!(scheduler.wait_ms(500), Some(200));
}

#[test]
fn no_quiet_time_means_a_check_at_once() {
    let mut scheduler = DiagnosisScheduler::new(0);
    scheduler.on_edit(1, 5);
    assert_eq!(scheduler.due(5), Some(1));
}
