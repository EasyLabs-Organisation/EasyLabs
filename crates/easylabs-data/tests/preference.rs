//! Preference pairs for DPO: one prompt, a chosen and a rejected answer.

mod common;

use common::{Scratch, go, limits};
use easylabs_data::{
    Content, DataError, EntryProblem, HintKey, PreferenceDescription, PreferencePair,
    TrainingReader, describe_preferences,
};
use easylabs_ir::DatasetFormat;

fn pair(prompt: &str, chosen: &str, rejected: &str) -> String {
    serde_json::json!({ "prompt": prompt, "chosen": chosen, "rejected": rejected }).to_string()
        + "\n"
}

fn refused(lines: &[String]) -> DataError {
    let scratch = Scratch::new("preference-refused");
    let error = scratch
        .try_import(
            "prefs",
            DatasetFormat::JsonLines,
            &Content::Preferences,
            lines.concat().as_bytes(),
        )
        .unwrap_err();
    assert!(scratch.project_tree().is_empty());
    scratch.remove();
    error
}

fn problem(error: &DataError) -> (u64, EntryProblem) {
    match error {
        DataError::Entry { line, problem, .. } => (*line, problem.clone()),
        other => panic!("{other:?}"),
    }
}

#[test]
fn valid_pairs_are_taken_and_described() {
    let scratch = Scratch::new("preference-valid");
    let lines = [
        pair(
            "Capital of France?",
            "Paris.",
            "Lyon, I think, but I am not sure.",
        ),
        pair("Capital of France?", "It is Paris.", "Lyon."),
        pair("2 + 2?", "4", "5"),
        pair("2  + 2?", "4", "5"),
    ];
    scratch
        .try_import(
            "prefs",
            DatasetFormat::JsonLines,
            &Content::Preferences,
            lines.concat().as_bytes(),
        )
        .unwrap();
    let description: PreferenceDescription =
        describe_preferences(&scratch.dataset("prefs"), "train", &limits(), &mut go).unwrap();
    assert_eq!(description.pairs, 4);
    assert_eq!(description.distinct_prompts, 2);
    assert_eq!(description.duplicate_pairs, 1);
    assert_eq!(description.chosen_longer, 1);
    assert_eq!(description.rejected_longer, 1);
    assert_eq!(description.prompt.min, 6);
    assert_eq!(description.prompt.max, 18);
    assert_eq!(description.chosen.total, 6 + 12 + 1 + 1);
    let duplicates = description
        .hints
        .iter()
        .find(|hint| hint.key == HintKey::DuplicatePairs)
        .map(|hint| hint.count);
    assert_eq!(duplicates, Some(1));
    let json = description.to_json().unwrap();
    assert_eq!(
        PreferenceDescription::from_json(&json).unwrap(),
        description
    );
    scratch.remove();
}

#[test]
fn an_empty_field_is_refused() {
    let error = refused(&[pair("q", "a", "b"), pair("q", " \t", "b")]);
    assert_eq!(
        problem(&error),
        (
            2,
            EntryProblem::EmptyField {
                field: "chosen".to_owned()
            }
        )
    );
    assert_eq!(error.code(), "EL-DATA-109");
}

#[test]
fn equal_answers_are_refused_also_when_spaced_differently() {
    let error = refused(&[pair("q", "the same", " the  same ")]);
    assert_eq!(problem(&error), (1, EntryProblem::SameAnswers));
    assert_eq!(error.code(), "EL-DATA-110");
}

#[test]
fn a_contradicting_pair_names_both_lines() {
    let error = refused(&[
        pair("q", "good", "bad"),
        pair("other", "x", "y"),
        pair(" q ", "bad", "good"),
    ]);
    assert_eq!(
        problem(&error),
        (3, EntryProblem::Contradiction { earlier_line: 1 })
    );
    assert_eq!(error.code(), "EL-DATA-111");
    assert!(error.to_string().contains("line 1"), "{error}");
}

#[test]
fn missing_unknown_and_mistyped_fields_are_refused() {
    let missing = refused(&["{\"prompt\":\"q\",\"chosen\":\"a\"}\n".to_owned()]);
    assert_eq!(
        problem(&missing),
        (
            1,
            EntryProblem::MissingField {
                field: "rejected".to_owned()
            }
        )
    );
    let unknown =
        refused(&["{\"prompt\":\"q\",\"chosen\":\"a\",\"rejected\":\"b\",\"id\":1}\n".to_owned()]);
    assert_eq!(
        problem(&unknown),
        (
            1,
            EntryProblem::UnknownField {
                field: "id".to_owned()
            }
        )
    );
    let typed = refused(&["{\"prompt\":\"q\",\"chosen\":\"a\",\"rejected\":2}\n".to_owned()]);
    assert_eq!(typed.code(), "EL-DATA-108");
}

#[test]
fn the_reader_hands_out_pairs() {
    let scratch = Scratch::new("preference-reader");
    let lines = [pair("q1", "a", "b"), pair("q2", "c", "d")];
    scratch
        .try_import(
            "prefs",
            DatasetFormat::JsonLines,
            &Content::Preferences,
            lines.concat().as_bytes(),
        )
        .unwrap();
    let mut reader = TrainingReader::open(
        &scratch.dataset("prefs"),
        "train",
        &Content::Preferences,
        7,
        &limits(),
        &mut go,
    )
    .unwrap();
    let mut prompts = Vec::new();
    for _ in 0..2 {
        let entry = reader.next_entry().unwrap();
        let pair = PreferencePair::from_entry(&entry).unwrap();
        prompts.push(pair.prompt);
    }
    drop(reader);
    prompts.sort();
    assert_eq!(prompts, ["q1", "q2"]);
    scratch.remove();
}

#[test]
fn preferences_need_json_lines() {
    let scratch = Scratch::new("preference-text");
    scratch.import("plain", DatasetFormat::Text, b"text\n");
    let error =
        describe_preferences(&scratch.dataset("plain"), "train", &limits(), &mut go).unwrap_err();
    assert!(
        matches!(error, DataError::InvalidRequest { .. }),
        "{error:?}"
    );
    scratch.remove();
}
