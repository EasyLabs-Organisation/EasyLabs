//! Tasks ticked off by hand: for a task whose condition the app cannot check yet, the person
//! says they did it.

mod common;

use common::lesson;
use easylabs_learn::{Catalog, LearnError, LessonStatus, Progress};

fn catalog() -> Catalog {
    Catalog::from_sources(
        easylabs_learn::builtin_glossary_source(),
        &[
            ("a.toml", &lesson("one", "[]")),
            ("b.toml", &lesson("two", "[\"one\"]")),
        ],
    )
    .expect("valid test lessons")
}

#[test]
fn a_task_ticked_off_by_hand_is_done_without_its_condition() {
    let catalog = catalog();
    let mut progress = Progress::new();
    progress
        .confirm_by_hand(&catalog, "one", "train")
        .expect("a task");
    assert!(progress.is_step_done("one", "train"));
    let one = catalog.lesson("one").expect("one");
    assert_eq!(
        progress.status(one),
        LessonStatus::InProgress { done: 1, total: 4 }
    );
}

#[test]
fn ticking_off_the_last_step_by_hand_completes_the_lesson() {
    let catalog = catalog();
    let mut progress = Progress::new();
    progress.confirm(&catalog, "one", "read").expect("read");
    progress.confirm(&catalog, "one", "words").expect("words");
    assert!(
        progress
            .answer(&catalog, "one", "quiz", &[0])
            .expect("quiz")
            .passed
    );
    progress
        .confirm_by_hand(&catalog, "one", "train")
        .expect("train");
    let one = catalog.lesson("one").expect("one");
    assert!(progress.is_completed(one));
    assert!(!catalog.is_locked("two", &progress));
}

#[test]
fn only_tasks_can_be_ticked_off_by_hand() {
    let catalog = catalog();
    let mut progress = Progress::new();
    for step in ["read", "words", "quiz"] {
        let error = progress
            .confirm_by_hand(&catalog, "one", step)
            .expect_err("not a task");
        assert!(
            matches!(error, LearnError::WrongStepKind { .. }),
            "{step}: {error}"
        );
        assert!(!progress.is_step_done("one", step));
    }
}

#[test]
fn a_locked_lesson_cannot_be_ticked_off_by_hand() {
    let catalog = catalog();
    let mut progress = Progress::new();
    let error = progress
        .confirm_by_hand(&catalog, "two", "train")
        .expect_err("locked");
    assert_eq!(error.code(), "EL-LEARN-027");
    let unknown = progress
        .confirm_by_hand(&catalog, "one", "nowhere")
        .expect_err("no such step");
    assert_eq!(unknown.code(), "EL-LEARN-024");
}
