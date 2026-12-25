//! The content that waits in `content/upcoming`: it is complete and its tasks can be done in
//! their order, and nothing of it is in the program yet.

mod common;

use common::{FakeApp, UPCOMING_FACTS, catalog_with_upcoming, content};
use easylabs_learn::{
    Catalog, Condition, ConditionStatus, Language, Opened, Origin, StepKind,
    builtin_glossary_source,
};

const LESSON_7: &str = "upcoming/07-adapt-a-model.toml";
const STEPS_3: &str = "upcoming/03-compare-runs.steps.toml";

/// The ids of the steps in the text of a lesson file or of a part of one.
fn step_ids(text: &str) -> Vec<&str> {
    text.split("[[steps]]\nid = \"")
        .skip(1)
        .map(|rest| rest.split_once('"').expect("an id").0)
        .collect()
}

#[test]
fn nothing_that_waits_is_in_the_program() {
    let ships = Catalog::builtin().expect("built in");
    assert!(ships.lesson("adapt-a-model").is_none());
    let lesson = ships.lesson("compare-runs").expect("lesson 3");
    let waiting = content(STEPS_3);
    let ids = step_ids(&waiting);
    assert_eq!(ids.len(), 5);
    for id in ids {
        assert!(lesson.step(id).is_none(), "{id}");
    }
}

/// A run can train with LoRA and on pairs, and the glossary says what it needs for that.
#[test]
fn the_glossary_says_what_the_kinds_of_training_need() {
    let ships = Catalog::builtin().expect("built in");
    for (entry, english, german) in [
        ("lora", "needs start weights", "braucht Startgewichte"),
        (
            "dpo",
            "needs start weights and a dataset of pairs",
            "braucht Startgewichte und einen Datensatz mit Paaren",
        ),
    ] {
        let detail = &ships.glossary().entry(entry).expect("an entry").detail;
        let (in_english, in_german) = (detail.get(Language::En), detail.get(Language::De));
        assert!(!in_english.contains("not available"), "{entry}");
        assert!(in_english.contains(english), "{entry}");
        assert!(!in_german.contains("noch nicht"), "{entry}");
        assert!(in_german.contains(german), "{entry}");
    }
}

/// The program cannot take a waiting lesson by mistake: its conditions ask for facts the
/// app cannot tell, and a lesson with a condition of an unknown kind is refused.
#[test]
fn a_waiting_lesson_is_refused_as_long_as_its_conditions_are_unknown() {
    let text = content(LESSON_7);
    let error = Catalog::from_sources(builtin_glossary_source(), &[(LESSON_7, &text)])
        .expect_err("the conditions are not known yet");
    assert_eq!(error.code(), "EL-LEARN-002");
}

#[test]
fn every_fact_a_waiting_task_asks_for_is_listed_and_every_listed_one_is_used() {
    let mut asked: Vec<String> = [LESSON_7, STEPS_3]
        .iter()
        .flat_map(|name| {
            content(name)
                .split("[steps.condition]\nkind = \"")
                .skip(1)
                .map(|rest| rest.split_once('"').expect("a kind").0.to_owned())
                .collect::<Vec<_>>()
        })
        .collect();
    asked.sort();
    let mut listed: Vec<&str> = UPCOMING_FACTS.iter().map(|(fact, _)| *fact).collect();
    listed.sort_unstable();
    assert_eq!(asked, listed);
}

#[test]
fn the_waiting_steps_of_lesson_3_come_after_its_counts_of_runs() {
    let catalog = catalog_with_upcoming();
    let lesson = catalog.lesson("compare-runs").expect("lesson 3");
    assert_eq!(lesson.origin, Origin::BuiltIn);
    let at = |id: &str| {
        lesson
            .steps
            .iter()
            .position(|step| step.id == id)
            .unwrap_or_else(|| panic!("no step {id}"))
    };
    let waiting = content(STEPS_3);
    let ids = step_ids(&waiting);
    assert_eq!(at(ids[0]), at("noise") + 1);
    assert_eq!(at("what-happened"), at(ids[ids.len() - 1]) + 1);
    // A group adds finished runs of its own: a later count of runs would be met by them.
    let last_count = lesson.steps.iter().rposition(|step| {
        matches!(
            step.kind,
            StepKind::Task {
                condition: Condition::RunsFinished { .. },
                ..
            }
        )
    });
    assert!(last_count.expect("counts of runs") < at("several-seeds"));
}

/// Plays the tasks of the waiting content in their order, each from the state the one before
/// left: none is met when its step opens, and doing what it asks meets it.
#[test]
fn the_waiting_tasks_can_be_done_one_after_another() {
    let catalog = catalog_with_upcoming();
    for (lesson, facts) in [
        (
            "compare-runs",
            &[&["ran_a_seed_group"][..], &["evaluated_a_run"]][..],
        ),
        (
            "adapt-a-model",
            &[
                &["started_from_a_run"][..],
                // A run with LoRA starts from a run as well.
                &["started_from_a_run", "trained_with_adapter"],
                &["exported_a_run"],
            ][..],
        ),
    ] {
        let mut app = FakeApp::default();
        let lesson = catalog.lesson(lesson).expect("a lesson");
        let conditions: Vec<&Condition> = lesson
            .steps
            .iter()
            .filter_map(|step| match &step.kind {
                StepKind::Task { condition, .. } => Some(condition),
                _ => None,
            })
            .filter(|condition| matches!(condition, Condition::CommandRan { .. }))
            .collect();
        assert_eq!(conditions.len(), facts.len(), "{}", lesson.id);
        for (condition, facts) in conditions.into_iter().zip(facts) {
            let opened = Opened::take(&app);
            // Also without the rule that only later work counts.
            assert_eq!(condition.evaluate(&app), ConditionStatus::NotMet);
            assert_eq!(
                condition.evaluate_since(&app, &opened),
                ConditionStatus::NotMet
            );
            app.commands
                .extend(facts.iter().map(|fact| (*fact).to_owned()));
            assert_eq!(
                condition.evaluate_since(&app, &opened),
                ConditionStatus::Met,
                "{condition:?}"
            );
        }
    }
}
