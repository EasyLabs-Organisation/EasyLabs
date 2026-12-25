//! Checks over the whole set of lessons and the glossary: unique ids, references that lead
//! somewhere, no circles, the declared number of right answers.

mod common;

use common::lesson;
use easylabs_api::{CommandLevel, CommandRegistry, CommandSpec};
use easylabs_ir::BlockId;
use easylabs_learn::{Catalog, LearnError};

/// The glossary of the built-in content, which every test lesson can refer to.
fn glossary() -> &'static str {
    easylabs_learn::builtin_glossary_source()
}

fn load(lessons: &[(&str, &str)]) -> Result<Catalog, LearnError> {
    Catalog::from_sources(glossary(), lessons)
}

fn code(result: Result<Catalog, LearnError>) -> &'static str {
    match result {
        Ok(_) => "accepted",
        Err(error) => error.code(),
    }
}

#[test]
fn two_lessons_with_the_same_id_are_refused() {
    let one = lesson("same", "[]");
    let error = load(&[("a.toml", &one), ("b.toml", &one)]).expect_err("twice");
    assert_eq!(error.code(), "EL-LEARN-007");
    assert!(error.to_string().contains("same"));
}

#[test]
fn two_steps_with_the_same_id_are_refused() {
    let text = lesson("one", "[]").replace("id = \"words\"", "id = \"read\"");
    assert_eq!(code(load(&[("a.toml", &text)])), "EL-LEARN-007");
}

#[test]
fn a_prerequisite_must_exist_and_may_not_be_the_lesson_itself() {
    let unknown = lesson("one", "[\"missing\"]");
    let error = load(&[("a.toml", &unknown)]).expect_err("unknown");
    assert_eq!(error.code(), "EL-LEARN-008");
    assert!(error.to_string().contains("missing"));
    let itself = lesson("one", "[\"one\"]");
    assert_eq!(code(load(&[("a.toml", &itself)])), "EL-LEARN-009");
}

#[test]
fn prerequisites_may_not_form_a_circle() {
    let a = lesson("a", "[\"c\"]");
    let b = lesson("b", "[\"a\"]");
    let c = lesson("c", "[\"b\"]");
    let error = load(&[("a.toml", &a), ("b.toml", &b), ("c.toml", &c)]).expect_err("circle");
    assert_eq!(error.code(), "EL-LEARN-009");
    let message = error.to_string();
    for id in ["a", "b", "c"] {
        assert!(message.contains(&format!("\"{id}\"")), "{message}");
    }
    let chain = load(&[
        ("a.toml", &lesson("a", "[]")),
        ("b.toml", &lesson("b", "[\"a\"]")),
        ("c.toml", &lesson("c", "[\"a\", \"b\"]")),
    ]);
    assert_eq!(code(chain), "accepted");
}

#[test]
fn a_glossary_term_named_by_a_step_must_exist() {
    let text =
        lesson("one", "[]").replace("terms = [\"tensor\", \"shape\"]", "terms = [\"magic\"]");
    let error = load(&[("a.toml", &text)]).expect_err("unknown term");
    assert_eq!(error.code(), "EL-LEARN-008");
    assert!(error.to_string().contains("magic"));
}

#[test]
fn a_question_has_exactly_the_declared_number_of_right_answers() {
    let two = lesson("one", "[]").replace("correct_answers = 1", "correct_answers = 2");
    let error = load(&[("a.toml", &two)]).expect_err("one right answer, two declared");
    assert_eq!(error.code(), "EL-LEARN-010");
    let none = lesson("one", "[]")
        .replace("correct_answers = 1", "correct_answers = 0")
        .replace("correct = true", "correct = false");
    assert_eq!(code(load(&[("a.toml", &none)])), "EL-LEARN-010");
    let all = lesson("one", "[]")
        .replace("correct_answers = 1", "correct_answers = 2")
        .replace("correct = false", "correct = true");
    assert_eq!(
        code(load(&[("a.toml", &all)])),
        "EL-LEARN-010",
        "a question every answer of which is right asks nothing"
    );
}

#[test]
fn a_question_needs_at_least_two_answers() {
    let text = lesson("one", "[]");
    let cut = text
        .find("[[steps.answers]]\ncorrect = false")
        .expect("the second answer");
    let one = &text[..cut];
    assert_eq!(code(load(&[("a.toml", one)])), "EL-LEARN-010");
}

#[test]
fn glossary_links_must_lead_somewhere_and_be_unambiguous() {
    let source = glossary();
    let unknown = source.replacen("see_also = [\"shape\",", "see_also = [\"nowhere\",", 1);
    assert_ne!(unknown, source);
    assert_eq!(code(Catalog::from_sources(&unknown, &[])), "EL-LEARN-008");
    let ambiguous = source.replacen(
        "blocks = [\"std.sgd\"]",
        "blocks = [\"std.sgd\", \"std.linear\"]",
        1,
    );
    assert_ne!(ambiguous, source);
    assert_eq!(code(Catalog::from_sources(&ambiguous, &[])), "EL-LEARN-015");
    let group = source.replacen("group = \"training\"", "group = \"nowhere\"", 1);
    assert_eq!(code(Catalog::from_sources(&group, &[])), "EL-LEARN-008");
}

#[test]
fn two_entries_with_the_same_term_in_one_language_are_refused() {
    let source = glossary().replacen("en = \"Shape\"", "en = \"Tensor\"", 1);
    let error = Catalog::from_sources(&source, &[]).expect_err("two entries called Tensor");
    assert_eq!(error.code(), "EL-LEARN-007");
}

#[test]
fn command_names_are_checked_against_the_registry_the_app_hands_over() {
    let text = lesson("one", "[]").replace(
        "kind = \"runs_finished\"\nat_least = 1",
        "kind = \"command_ran\"\ncommand = \"run\"",
    );
    let catalog = load(&[("a.toml", &text)]).expect("valid on its own");
    assert_eq!(catalog.commands_used(), vec!["run"]);

    let mut registry = CommandRegistry::<()>::new();
    let problems = catalog.check_commands(&registry);
    assert_eq!(problems.len(), 1);
    assert_eq!(problems[0].code(), "EL-LEARN-008");
    assert!(problems[0].to_string().contains("run"));

    registry
        .register(
            CommandSpec {
                id: "run".to_owned(),
                level: CommandLevel::Execute,
                title: "Run".to_owned(),
                summary: "Starts a run.".to_owned(),
                arguments: Vec::new(),
            },
            (),
        )
        .expect("register");
    assert!(catalog.check_commands(&registry).is_empty());
}

#[test]
fn block_ids_are_checked_against_what_the_caller_knows() {
    let text = lesson("one", "[]").replace(
        "kind = \"runs_finished\"\nat_least = 1",
        "kind = \"graph_has_block\"\nblock = \"std.linear\"\nat_least = 1",
    );
    let catalog = load(&[("a.toml", &text)]).expect("valid");
    let none = catalog.check_blocks(|_: &BlockId| false);
    let found: Vec<String> = none.iter().map(ToString::to_string).collect();
    assert!(
        found.iter().any(|message| message.contains("std.linear")),
        "{found:?}"
    );
    assert!(none.iter().all(|problem| problem.code() == "EL-LEARN-008"));
    assert!(catalog.check_blocks(|_: &BlockId| true).is_empty());
}
