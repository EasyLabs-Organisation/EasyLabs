//! The lessons and the glossary that ship with the crate.

mod common;

use easylabs_learn::{Catalog, Condition, Language, Origin, Place, StepKind};
use std::collections::BTreeSet;

/// The blocks of the built-in block page, each of which has a glossary entry: the blocks the
/// engine registers.
const BUILT_IN_BLOCKS: [&str; 23] = [
    "std.input_ids",
    "std.embedding",
    "std.tied_embedding",
    "std.position",
    "std.linear",
    "std.attention",
    "std.grouped_attention",
    "std.rope",
    "std.ffn",
    "std.swiglu",
    "std.moe_router",
    "std.moe_scale",
    "std.layernorm",
    "std.rmsnorm",
    "std.gelu",
    "std.add",
    "std.head",
    "std.tied_head",
    "std.cross_entropy",
    "std.sgd",
    "std.adamw",
    "std.constant",
    "std.cosine",
];

/// The command names the built-in lessons may use (`new`, `check`, `run`, ...) until the
/// app hands over its registry.
const PLANNED_COMMANDS: [&str; 8] = [
    "new", "check", "run", "resume", "runs", "devices", "blocks", "import",
];

#[test]
fn the_built_in_content_loads_and_passes_every_check() {
    let catalog = Catalog::builtin().expect("the built-in content is valid");
    let ids: Vec<&str> = catalog
        .lessons()
        .iter()
        .map(|lesson| lesson.id.as_str())
        .collect();
    assert_eq!(
        ids,
        [
            "first-model",
            "loss-curve",
            "compare-runs",
            "insert-a-node",
            "own-loss",
            "your-own-block"
        ]
    );
    assert!(
        catalog
            .lessons()
            .iter()
            .all(|lesson| lesson.origin == Origin::BuiltIn)
    );
    assert_eq!(catalog.glossary().entries.len(), 84);
    assert_eq!(catalog.glossary().groups.len(), 8);
}

#[test]
fn every_lesson_has_a_question_a_task_and_a_glossary_step() {
    let catalog = common::catalog_with_upcoming();
    for lesson in catalog.lessons() {
        let kinds: BTreeSet<&str> = lesson
            .steps
            .iter()
            .map(|step| match step.kind {
                StepKind::Explain { .. } => "explain",
                StepKind::Terms { .. } => "terms",
                StepKind::Task { .. } => "task",
                StepKind::Question(_) => "question",
            })
            .collect();
        // Lesson 5 happens in the Library, in an editor and on paper: what it asks for, a
        // block that is accepted and a run with a loss of one's own, is nothing the app can
        // tell a lesson. Lesson 2 reads the finished run of lesson 1: the only thing the app
        // could count is that run, which is there before the lesson begins, and a task
        // must not be met in advance. So these two have no task. Every other lesson has
        // all four kinds.
        let expected = if ["own-loss", "loss-curve"].contains(&lesson.id.as_str()) {
            BTreeSet::from(["explain", "question", "terms"])
        } else {
            BTreeSet::from(["explain", "question", "task", "terms"])
        };
        assert_eq!(kinds, expected, "{}", lesson.id);
        assert!(!lesson.outcomes.is_empty(), "{}", lesson.id);
    }
}

#[test]
fn every_text_has_both_languages_and_they_differ_where_they_should() {
    let catalog = common::catalog_with_upcoming();
    for lesson in catalog.lessons() {
        assert_ne!(
            lesson.title.get(Language::En),
            lesson.title.get(Language::De),
            "{}",
            lesson.id
        );
        for step in &lesson.steps {
            let text = match &step.kind {
                StepKind::Explain { text } | StepKind::Task { text, .. } => Some(text),
                StepKind::Question(question) => Some(&question.text),
                StepKind::Terms { text, .. } => text.as_ref(),
            };
            if let Some(text) = text {
                assert_ne!(
                    text.get(Language::En),
                    text.get(Language::De),
                    "{} {}: the German text is a copy of the English one",
                    lesson.id,
                    step.id
                );
            }
        }
    }
}

#[test]
fn the_lessons_build_on_the_first_one() {
    let catalog = common::catalog_with_upcoming();
    for lesson in &catalog.lessons()[1..] {
        assert_eq!(lesson.requires, ["first-model"], "{}", lesson.id);
    }
    assert!(catalog.lessons()[0].requires.is_empty());
}

#[test]
fn every_built_in_block_has_a_glossary_entry() {
    let catalog = Catalog::builtin().expect("built in");
    for block in BUILT_IN_BLOCKS {
        let entry = catalog.term_for_block(block, Language::En);
        assert!(entry.is_some(), "{block} has no entry");
    }
}

#[test]
fn the_list_of_built_in_blocks_is_the_one_the_engine_registers() {
    // The engine documents the blocks it registers where it registers them; this
    // crate does not depend on the engine, so the list is compared with that text.
    let source = include_str!("../../easylabs-engine/src/blocks/mod.rs");
    let (_, after) = source
        .split_once("/// Adds the standard blocks to `registry`.")
        .expect("the engine documents its standard blocks");
    let (documented, _) = after
        .split_once("pub fn register_standard_blocks")
        .expect("the documentation precedes the function");
    let named: BTreeSet<&str> = documented
        .split('`')
        .filter(|part| part.starts_with("std."))
        .collect();
    let listed: BTreeSet<&str> = BUILT_IN_BLOCKS.into_iter().collect();
    assert_eq!(listed, named);
    assert_eq!(
        listed.len(),
        BUILT_IN_BLOCKS.len(),
        "no block is listed twice"
    );
}

#[test]
fn tasks_use_only_blocks_and_commands_that_are_known_or_planned() {
    let catalog = Catalog::builtin().expect("built in");
    for command in catalog.commands_used() {
        assert!(PLANNED_COMMANDS.contains(&command), "{command}");
    }
    assert!(
        catalog
            .check_blocks(|block| BUILT_IN_BLOCKS.contains(&block.as_str()))
            .is_empty()
    );
}

#[test]
fn the_first_lesson_follows_the_beginner_path() {
    let catalog = Catalog::builtin().expect("built in");
    let first = catalog.lesson("first-model").expect("first");
    let places: Vec<Option<Place>> = first.steps.iter().map(|step| step.place).collect();
    for place in [
        Place::Start,
        Place::Design,
        Place::Data,
        Place::Train,
        Place::TryOut,
    ] {
        assert!(places.contains(&Some(place)), "{place:?}");
    }
    let runs = first.steps.iter().any(|step| {
        matches!(
            &step.kind,
            StepKind::Task {
                condition: Condition::RunsFinished { at_least: 1 },
                ..
            }
        )
    });
    assert!(runs, "lesson 1 checks that a run finished");
}

#[test]
fn every_block_a_text_names_ships_with_easylabs() {
    let catalog = common::catalog_with_upcoming();
    let mut unknown = Vec::new();
    for lesson in catalog.lessons() {
        for step in &lesson.steps {
            let texts: Vec<&easylabs_learn::Text> = match &step.kind {
                StepKind::Explain { text } | StepKind::Task { text, .. } => vec![text],
                StepKind::Terms { text, .. } => text.iter().collect(),
                StepKind::Question(question) => std::iter::once(&question.text)
                    .chain(question.answers.iter().flat_map(|a| [&a.text, &a.reason]))
                    .collect(),
            };
            for text in texts {
                unknown.extend(unknown_blocks(text.get(Language::En), &lesson.id));
                unknown.extend(unknown_blocks(text.get(Language::De), &lesson.id));
            }
        }
    }
    for entry in &catalog.glossary().entries {
        for text in [&entry.summary, &entry.detail] {
            for language in [Language::En, Language::De] {
                unknown.extend(unknown_blocks(text.get(language), &entry.id));
            }
        }
    }
    assert!(unknown.is_empty(), "{unknown:?}");
}

/// The names `std.…` in `text` that are not blocks of EasyLabs.
fn unknown_blocks(text: &str, place: &str) -> Vec<String> {
    text.match_indices("std.")
        .map(|(index, _)| {
            text[index..]
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '.' || *c == '_')
                .collect::<String>()
        })
        .filter(|name| !BUILT_IN_BLOCKS.contains(&name.as_str()))
        .map(|name| format!("{place}: {name}"))
        .collect()
}
