//! Progress: which steps are done, kept in a file of its own.

mod common;

use common::{FakeApp, TempFolder, lesson, limits};
use easylabs_learn::{Catalog, ConditionStatus, LessonStatus, Progress};

fn catalog(lessons: &[(&str, &str)]) -> Catalog {
    Catalog::from_sources(easylabs_learn::builtin_glossary_source(), lessons)
        .expect("valid test lessons")
}

fn one_lesson() -> Catalog {
    catalog(&[("a.toml", &lesson("one", "[]"))])
}

/// Finishes every step of the test lesson `id`.
fn finish(progress: &mut Progress, catalog: &Catalog, id: &str) {
    progress.confirm(catalog, id, "read").expect("read");
    progress.confirm(catalog, id, "words").expect("words");
    let app = FakeApp {
        finished: Some(1),
        ..FakeApp::default()
    };
    assert_eq!(
        progress
            .check_task(catalog, id, "train", &app)
            .expect("train"),
        ConditionStatus::Met
    );
    assert!(
        progress
            .answer(catalog, id, "quiz", &[0])
            .expect("quiz")
            .passed
    );
}

#[test]
fn steps_are_done_one_by_one_until_the_lesson_is_complete() {
    let catalog = one_lesson();
    let one = catalog.lesson("one").expect("one");
    let mut progress = Progress::new();
    assert_eq!(progress.status(one), LessonStatus::NotStarted);
    assert_eq!(
        progress.next_step(one).map(|step| step.id.as_str()),
        Some("read")
    );

    progress.confirm(&catalog, "one", "read").expect("read");
    assert!(progress.is_step_done("one", "read"));
    assert_eq!(
        progress.status(one),
        LessonStatus::InProgress { done: 1, total: 4 }
    );
    assert_eq!(
        progress.next_step(one).map(|step| step.id.as_str()),
        Some("words")
    );

    progress.confirm(&catalog, "one", "words").expect("words");
    let mut app = FakeApp::default();
    assert_eq!(
        progress
            .check_task(&catalog, "one", "train", &app)
            .expect("train"),
        ConditionStatus::Unknown
    );
    app.finished = Some(0);
    assert_eq!(
        progress
            .check_task(&catalog, "one", "train", &app)
            .expect("train"),
        ConditionStatus::NotMet
    );
    assert!(!progress.is_step_done("one", "train"));
    app.finished = Some(1);
    assert_eq!(
        progress
            .check_task(&catalog, "one", "train", &app)
            .expect("train"),
        ConditionStatus::Met
    );
    assert!(progress.is_step_done("one", "train"));

    let wrong = progress
        .answer(&catalog, "one", "quiz", &[1])
        .expect("graded");
    assert!(!wrong.passed);
    assert_eq!(wrong.chosen_wrong, [1]);
    assert_eq!(wrong.missed, [0]);
    assert!(!progress.is_step_done("one", "quiz"));
    let both = progress
        .answer(&catalog, "one", "quiz", &[0, 1])
        .expect("graded");
    assert!(
        !both.passed,
        "a wrong answer next to the right one is not enough"
    );
    let right = progress
        .answer(&catalog, "one", "quiz", &[0, 0])
        .expect("graded");
    assert!(right.passed);
    assert!(progress.is_completed(one));
    assert_eq!(progress.status(one), LessonStatus::Completed { open: 0 });
    assert!(progress.next_step(one).is_none());
}

#[test]
fn steps_are_done_in_the_way_their_kind_asks_for() {
    let catalog = one_lesson();
    let mut progress = Progress::new();
    let task = progress
        .confirm(&catalog, "one", "train")
        .expect_err("a task is checked");
    assert_eq!(task.code(), "EL-LEARN-025");
    let question = progress
        .confirm(&catalog, "one", "quiz")
        .expect_err("a question is answered");
    assert_eq!(question.code(), "EL-LEARN-025");
    let read = progress
        .answer(&catalog, "one", "read", &[0])
        .expect_err("an explanation is no question");
    assert_eq!(read.code(), "EL-LEARN-025");
    let range = progress
        .answer(&catalog, "one", "quiz", &[2])
        .expect_err("only two answers");
    assert_eq!(range.code(), "EL-LEARN-026");
    assert_eq!(
        progress
            .confirm(&catalog, "nope", "read")
            .expect_err("lesson")
            .code(),
        "EL-LEARN-023"
    );
    assert_eq!(
        progress
            .confirm(&catalog, "one", "nope")
            .expect_err("step")
            .code(),
        "EL-LEARN-024"
    );
}

#[test]
fn a_locked_lesson_takes_no_progress() {
    let catalog = catalog(&[
        ("a.toml", &lesson("one", "[]")),
        ("b.toml", &lesson("two", "[\"one\"]")),
    ]);
    let mut progress = Progress::new();
    let error = progress
        .confirm(&catalog, "two", "read")
        .expect_err("locked");
    assert_eq!(error.code(), "EL-LEARN-027");
    assert!(error.to_string().contains("one"));
    finish(&mut progress, &catalog, "one");
    progress.confirm(&catalog, "two", "read").expect("open now");
}

#[test]
fn progress_is_saved_and_read_back_without_times_or_personal_data() {
    let folder = TempFolder::new("progress-roundtrip");
    let path = folder.join("progress.toml");
    let catalog = one_lesson();
    let mut progress = Progress::new();
    finish(&mut progress, &catalog, "one");
    progress.save(&path, &limits()).expect("save");
    assert_eq!(
        folder.names(),
        ["progress.toml"],
        "no temporary file is left behind"
    );

    let text = std::fs::read_to_string(&path).expect("read");
    let table: toml::Table = toml::from_str(&text).expect("TOML");
    let mut keys: Vec<&str> = table.keys().map(String::as_str).collect();
    keys.sort_unstable();
    assert_eq!(keys, ["completed", "done", "schema_version"]);
    for value in table.values() {
        assert!(
            !matches!(value, toml::Value::Datetime(_)),
            "no time is recorded: {text}"
        );
    }

    let read = Progress::load(&path, &limits()).expect("load");
    assert_eq!(read, progress);
}

#[test]
fn a_missing_file_is_empty_progress() {
    let folder = TempFolder::new("progress-missing");
    let progress = Progress::load(&folder.join("progress.toml"), &limits()).expect("load");
    assert_eq!(progress, Progress::new());
}

/// The names in the tables multiply: a kilobyte gives more levels than the stack holds.
#[test]
fn a_file_nested_too_deeply_is_damaged_and_does_not_end_the_program() {
    let name = vec!["a"; 20].join(".");
    let text = format!(
        "schema_version = 1\nz = {}1{}",
        format!("{{{name} = ").repeat(70),
        "}".repeat(70)
    );
    let error = Progress::from_toml(&text, &limits()).expect_err("nested too deeply");
    assert_eq!(error.code(), "EL-LEARN-020");
    assert!(error.to_string().contains("line 2"), "{error}");
}

#[test]
fn a_damaged_file_is_a_clear_error_and_is_never_overwritten() {
    let folder = TempFolder::new("progress-damaged");
    let path = folder.write("progress.toml", "schema_version = 1\n[done\nbroken");
    let error = Progress::load(&path, &limits()).expect_err("damaged");
    assert_eq!(error.code(), "EL-LEARN-020");

    let fresh = Progress::new();
    let refused = fresh
        .save(&path, &limits())
        .expect_err("would destroy the old file");
    assert_eq!(refused.code(), "EL-LEARN-021");
    assert_eq!(
        std::fs::read_to_string(&path).expect("read"),
        "schema_version = 1\n[done\nbroken",
        "the damaged file is untouched"
    );

    let aside = Progress::set_aside(&path).expect("set aside");
    assert!(!path.exists());
    assert_eq!(
        std::fs::read_to_string(&aside).expect("read"),
        "schema_version = 1\n[done\nbroken",
        "the old content is kept under a new name"
    );
    fresh
        .save(&path, &limits())
        .expect("save after setting aside");
    let second = folder.write("progress.toml", "garbage = ");
    let other = Progress::set_aside(&second).expect("set aside again");
    assert_ne!(
        aside, other,
        "a second damaged file does not replace the first"
    );
}

#[test]
fn a_file_of_a_newer_version_or_with_bad_names_is_refused_and_kept() {
    let folder = TempFolder::new("progress-newer");
    let newer = folder.write(
        "progress.toml",
        "schema_version = 7\ncompleted = []\n[done]\n",
    );
    let error = Progress::load(&newer, &limits()).expect_err("newer");
    assert_eq!(error.code(), "EL-LEARN-003");
    assert_eq!(
        Progress::new()
            .save(&newer, &limits())
            .expect_err("kept")
            .code(),
        "EL-LEARN-021"
    );
    let bad = folder.write(
        "other.toml",
        "schema_version = 1\ncompleted = [\"a b\"]\n[done]\n",
    );
    assert_eq!(
        Progress::load(&bad, &limits()).expect_err("bad id").code(),
        "EL-LEARN-020"
    );
    let mut small = limits();
    small.max_file_bytes = 10;
    assert_eq!(
        Progress::load(&bad, &small).expect_err("too large").code(),
        "EL-LEARN-020"
    );
}

#[test]
fn a_new_step_in_a_newer_version_reopens_the_step_but_keeps_the_lesson_complete() {
    let old = catalog(&[
        ("a.toml", &lesson("one", "[]")),
        ("b.toml", &lesson("two", "[\"one\"]")),
    ]);
    let mut progress = Progress::new();
    finish(&mut progress, &old, "one");

    let added = lesson("one", "[]").replace(
        "[[steps]]\nid = \"quiz\"",
        "[[steps]]\nid = \"extra\"\nkind = \"explain\"\n\n[steps.text]\nen = \"New.\"\nde = \"Neu.\"\n\n[[steps]]\nid = \"quiz\"",
    );
    let newer = catalog(&[("a.toml", &added), ("b.toml", &lesson("two", "[\"one\"]"))]);
    let one = newer.lesson("one").expect("one");
    assert_eq!(one.steps.len(), 5);
    assert!(progress.is_completed(one), "completion is kept");
    assert_eq!(progress.status(one), LessonStatus::Completed { open: 1 });
    assert_eq!(
        progress.next_step(one).map(|step| step.id.as_str()),
        Some("extra")
    );
    assert!(
        newer
            .locked(&progress, easylabs_learn::Language::En)
            .is_empty()
    );
    progress
        .confirm(&newer, "one", "extra")
        .expect("the new step can be done");
    assert_eq!(progress.status(one), LessonStatus::Completed { open: 0 });
}

#[test]
fn a_new_step_in_an_unfinished_lesson_is_one_more_open_step() {
    let old = one_lesson();
    let mut progress = Progress::new();
    progress.confirm(&old, "one", "read").expect("read");
    let added = lesson("one", "[]").replace(
        "[[steps]]\nid = \"words\"",
        "[[steps]]\nid = \"extra\"\nkind = \"explain\"\n\n[steps.text]\nen = \"New.\"\nde = \"Neu.\"\n\n[[steps]]\nid = \"words\"",
    );
    let newer = catalog(&[("a.toml", &added)]);
    let one = newer.lesson("one").expect("one");
    assert_eq!(
        progress.status(one),
        LessonStatus::InProgress { done: 1, total: 5 }
    );
}

#[test]
fn a_removed_step_is_kept_in_the_file_and_ignored_in_the_lesson() {
    let folder = TempFolder::new("progress-removed");
    let path = folder.join("progress.toml");
    let old = one_lesson();
    let mut progress = Progress::new();
    progress.confirm(&old, "one", "read").expect("read");
    progress.confirm(&old, "one", "words").expect("words");

    let start = lesson("one", "[]");
    let begin = start.find("[[steps]]\nid = \"words\"").expect("words");
    let end = start.find("[[steps]]\nid = \"train\"").expect("train");
    let removed = format!("{}{}", &start[..begin], &start[end..]);
    let newer = catalog(&[("a.toml", &removed)]);
    let one = newer.lesson("one").expect("one");
    assert_eq!(one.steps.len(), 3);
    assert_eq!(
        progress.status(one),
        LessonStatus::InProgress { done: 1, total: 3 }
    );

    progress.save(&path, &limits()).expect("save");
    let read = Progress::load(&path, &limits()).expect("load");
    assert!(
        read.is_step_done("one", "words"),
        "the removed step stays recorded"
    );

    // A lesson that no longer exists keeps its record, too.
    let text = std::fs::read_to_string(&path).expect("read");
    let gone = text.replace("[done]", "[done]\nretired = [\"a\", \"b\"]");
    std::fs::write(&path, gone).expect("write");
    let read = Progress::load(&path, &limits()).expect("load");
    read.save(&path, &limits()).expect("save");
    let again = Progress::load(&path, &limits()).expect("load");
    assert!(again.is_step_done("retired", "a"));
}

#[test]
fn when_all_remaining_steps_are_done_the_lesson_counts_as_complete() {
    let old = one_lesson();
    let mut progress = Progress::new();
    progress.confirm(&old, "one", "read").expect("read");
    let start = lesson("one", "[]");
    let cut = start.find("[[steps]]\nid = \"words\"").expect("words");
    let only_first = &start[..cut];
    let newer = catalog(&[("a.toml", only_first)]);
    let one = newer.lesson("one").expect("one");
    assert!(progress.is_completed(one));
}

#[test]
fn forgetting_a_lesson_starts_it_over() {
    let catalog = one_lesson();
    let one = catalog.lesson("one").expect("one");
    let mut progress = Progress::new();
    finish(&mut progress, &catalog, "one");
    progress.forget("one");
    assert_eq!(progress.status(one), LessonStatus::NotStarted);
}

/// Setting a damaged file aside never replaces a file, also not on a file system without
/// hard links when another program takes the free name just before the move.
#[test]
fn setting_aside_never_replaces_a_file_another_program_just_made() {
    use easylabs_ir::faults::{FileSystem, on_this_thread};
    use std::{
        io,
        path::Path,
        sync::atomic::{AtomicBool, Ordering},
    };
    let folder = TempFolder::new("progress-aside-race");
    let path = folder.write("progress.toml", "garbage = ");
    let came = AtomicBool::new(false);
    let other_program = move |_: &Path, to: &Path| -> io::Result<()> {
        // Once, after every check: the other program takes the name the move wants.
        if !came.swap(true, Ordering::Relaxed) {
            std::fs::write(to, "theirs")?;
        }
        Err(io::ErrorKind::Unsupported.into())
    };
    let file_system = FileSystem {
        link: Box::new(other_program),
        ..FileSystem::without_hard_links()
    };
    let aside = on_this_thread(file_system, || Progress::set_aside(&path)).expect("set aside");
    let first = path.with_file_name("progress.toml.damaged-1");
    assert_eq!(std::fs::read_to_string(&first).expect("read"), "theirs");
    assert_eq!(aside, path.with_file_name("progress.toml.damaged-2"));
    assert_eq!(std::fs::read_to_string(&aside).expect("read"), "garbage = ");
    assert!(!path.exists());
}
