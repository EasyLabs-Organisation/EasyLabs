//! A task counts as done only once the person has done what its step asks, after the step
//! began. Its condition must therefore not hold already in the state that the lesson's
//! starting point and its earlier steps leave behind.
//!
//! The app can count finished runs, check the open graph and see some commands, but it does
//! not know when a step began. So the lessons are built such that the work of a step is what
//! makes its condition true:
//!
//! - A count of finished runs starts from the number the lesson states in what it needs,
//!   and every step that asks for a run adds one. A task that counts runs has to ask for the
//!   run that reaches its count; a step that asks for a run and lets it finish is a task that
//!   counts it, so that a later count stays right and a run that breaks off does not count.
//! - A command that a task waits for must not be asked for by an earlier step.
//! - A task that waits for a failing check of the graph is followed by a task that waits
//!   for a passing one only if the failing step does not ask to take the fault back: the
//!   later task is for that.

mod common;

use common::{FakeApp, graph_of};
use easylabs_learn::{
    AskedChecks, Catalog, Condition, ConditionStatus, Language, Lesson, StepKind,
};

fn catalog() -> Catalog {
    common::catalog_with_upcoming()
}

/// The English text of a step, in lower case, or nothing for a step without text.
fn text_of(step: &easylabs_learn::Step) -> String {
    match &step.kind {
        StepKind::Explain { text } | StepKind::Task { text, .. } => {
            text.get(Language::En).to_lowercase()
        }
        _ => String::new(),
    }
}

/// Whether `condition` asks for a fact that only a finished run makes true: then the task counts
/// the run it asks for, though not by the number of runs of the project.
fn waits_for_a_finished_run(condition: &Condition) -> bool {
    matches!(condition, Condition::CommandRan { command }
        if common::UPCOMING_FACTS.contains(&(command.as_str(), true)))
}

/// Whether a step asks the person to start a run of the recipe.
fn asks_for_a_run(text: &str) -> bool {
    [
        "start a run",
        "start the run",
        "start a second run",
        "start a third run",
        "train a run",
        "train a short run",
    ]
    .iter()
    .any(|words| text.contains(words))
}

/// Whether a step asks the person to let a run finish.
fn asks_to_finish_a_run(text: &str) -> bool {
    ["let it finish", "let the run finish"]
        .iter()
        .any(|words| text.contains(words))
}

/// The finished runs a lesson starts with: none for the first lesson, whose first task makes
/// a new project, the stated number for a lesson that states one.
fn runs_at_start(lesson: &Lesson) -> Option<u64> {
    if lesson.id == "first-model" {
        return Some(0);
    }
    lesson
        .needs
        .get(Language::En)
        .contains("exactly one finished run")
        .then_some(1)
}

#[test]
fn a_count_of_runs_is_reached_by_the_run_its_step_asks_for() {
    let catalog = catalog();
    let mut found = Vec::new();
    for lesson in catalog.lessons() {
        let mut runs = runs_at_start(lesson);
        for step in &lesson.steps {
            let text = text_of(step);
            let place = format!("{} {}", lesson.id, step.id);
            if asks_for_a_run(&text) {
                runs = runs.map(|count| count + 1);
            }
            let counts = match &step.kind {
                StepKind::Task {
                    condition: Condition::RunsFinished { at_least },
                    ..
                } => Some(*at_least),
                _ => None,
            };
            let waits = matches!(
                &step.kind,
                StepKind::Task { condition, .. } if waits_for_a_finished_run(condition)
            );
            if asks_to_finish_a_run(&text) && counts.is_none() && !waits {
                found.push(format!(
                    "{place}: asks to let a run finish but does not count it"
                ));
            }
            if let Some(at_least) = counts {
                if !asks_for_a_run(&text) {
                    found.push(format!("{place}: counts runs but asks for none"));
                }
                match runs {
                    None => found.push(format!(
                        "{place}: counts runs, but the lesson does not say how many it starts with"
                    )),
                    Some(count) if count != at_least => found.push(format!(
                        "{place}: waits for {at_least} runs, the lesson has {count} by then"
                    )),
                    Some(_) => {}
                }
            }
        }
    }
    assert!(found.is_empty(), "{}", found.join("\n"));
}

#[test]
fn a_command_a_task_waits_for_is_not_asked_for_before() {
    let catalog = catalog();
    let mut found = Vec::new();
    for lesson in catalog.lessons() {
        let mut runs_asked = false;
        for step in &lesson.steps {
            let text = text_of(step);
            if let StepKind::Task {
                condition: Condition::CommandRan { command },
                ..
            } = &step.kind
            {
                // A run is started by the command `run`; a task that waits for it would be
                // met by the run of an earlier step, and it would not see whether the run
                // finished. Runs are counted instead.
                if command == "run" || (command == "resume" && runs_asked) {
                    found.push(format!("{} {}: waits for `{command}`", lesson.id, step.id));
                }
            }
            runs_asked |= asks_for_a_run(&text);
        }
    }
    assert!(found.is_empty(), "{}", found.join("\n"));
}

#[test]
fn a_fault_made_on_purpose_stays_until_the_task_that_fixes_it() {
    let catalog = catalog();
    let mut found = Vec::new();
    for lesson in catalog.lessons() {
        let checks: Vec<(usize, bool)> = lesson
            .steps
            .iter()
            .enumerate()
            .filter_map(|(index, step)| match &step.kind {
                StepKind::Task {
                    condition: Condition::GraphCheck { passes },
                    ..
                } => Some((index, *passes)),
                _ => None,
            })
            .collect();
        for pair in checks.windows(2) {
            let [(failing, false), (passing, true)] = pair else {
                continue;
            };
            for language in [Language::En, Language::De] {
                let broken = match &lesson.steps[*failing].kind {
                    StepKind::Task { text, .. } => text.get(language).to_lowercase(),
                    _ => unreachable!("a task"),
                };
                for words in ["undo", "rückgängig", "take the wrong number back"] {
                    if broken.contains(words) {
                        found.push(format!(
                            "{} {} {language:?}: asks to take the fault back ({words})",
                            lesson.id, lesson.steps[*failing].id
                        ));
                    }
                }
                let fixed = match &lesson.steps[*passing].kind {
                    StepKind::Task { text, .. } => text.get(language).to_lowercase(),
                    _ => unreachable!("a task"),
                };
                for words in ["works at once", "sofort klappt"] {
                    if fixed.contains(words) {
                        found.push(format!(
                            "{} {} {language:?}: expects the fault to be gone already",
                            lesson.id, lesson.steps[*passing].id
                        ));
                    }
                }
            }
        }
    }
    assert!(found.is_empty(), "{}", found.join("\n"));

    // In the lesson on shapes, the graph that the fault leaves behind cannot pass a check:
    // a check after the bend was added only passes once the width is fixed. The condition
    // of the last task does not hold for the graph as the earlier steps leave it, which is
    // not checked since its last change.
    let lesson = catalog.lesson("insert-a-node").expect("lesson 4");
    let condition = match &lesson.step("try-it-yourself").expect("a step").kind {
        StepKind::Task { condition, .. } => condition.clone(),
        other => panic!("try-it-yourself is a {}", other.name()),
    };
    let after_the_bend = FakeApp {
        graph: Some(graph_of(&[
            "std.input_ids",
            "std.embedding",
            "std.linear",
            "std.gelu",
            "std.linear",
            "std.add",
            "std.gelu",
            "std.linear",
            "std.head",
        ])),
        check: None,
        ..FakeApp::default()
    };
    assert_ne!(condition.evaluate(&after_the_bend), ConditionStatus::Met);
    let still_broken = FakeApp {
        check: Some(false),
        asked: Some(AskedChecks {
            ended: 1,
            last: Some(false),
        }),
        ..after_the_bend
    };
    assert_eq!(condition.evaluate(&still_broken), ConditionStatus::NotMet);
}

#[test]
fn every_task_is_listed_with_how_it_is_kept_from_being_met_in_advance() {
    // Every task of the built-in lessons, and why the state before its step does not meet
    // its condition. A new task has to be added here with its reason.
    const TASKS: [(&str, &str, &str); 17] = [
        (
            "first-model",
            "start",
            "no earlier step makes a project; whether `new` ran before the step was opened is up to the app",
        ),
        (
            "first-model",
            "train",
            "the project of the step before is new and has no run",
        ),
        (
            "compare-runs",
            "ten-times",
            "the lesson starts with exactly one finished run",
        ),
        (
            "compare-runs",
            "new-seed",
            "two runs after the step before, three asked",
        ),
        (
            "compare-runs",
            "several-seeds",
            "no earlier step makes a group",
        ),
        (
            "compare-runs",
            "evaluate",
            "no earlier step evaluates a run",
        ),
        (
            "insert-a-node",
            "insert",
            "the template has two linear blocks, three asked",
        ),
        (
            "insert-a-node",
            "check-graph",
            "inserting changed the graph, which is unchecked since",
        ),
        (
            "insert-a-node",
            "short-run",
            "the lesson starts with exactly one finished run",
        ),
        (
            "insert-a-node",
            "break-it",
            "the check before passed; a failing one is asked",
        ),
        (
            "insert-a-node",
            "activation",
            "the template has one `std.gelu`, two asked",
        ),
        (
            "insert-a-node",
            "try-it-yourself",
            "the fault of break-it stays until this step fixes it",
        ),
        (
            "your-own-block",
            "baseline",
            "the lesson starts with exactly one finished run",
        ),
        (
            "your-own-block",
            "run",
            "two runs after the baseline, three asked",
        ),
        (
            "adapt-a-model",
            "whole-model",
            "the run of lesson 1 began with random numbers",
        ),
        (
            "adapt-a-model",
            "with-lora",
            "the run of the step before trained the whole model",
        ),
        ("adapt-a-model", "export", "no earlier step exports a run"),
    ];
    let catalog = catalog();
    let mut tasks = Vec::new();
    for lesson in catalog.lessons() {
        for step in &lesson.steps {
            if matches!(step.kind, StepKind::Task { .. }) {
                tasks.push((lesson.id.as_str(), step.id.as_str()));
            }
        }
    }
    let listed: Vec<(&str, &str)> = TASKS
        .iter()
        .map(|(lesson, step, _)| (*lesson, *step))
        .collect();
    assert_eq!(tasks, listed);
}
