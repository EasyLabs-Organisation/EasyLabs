//! Whether a dataset suits a model, before a run starts: what the worker would refuse is
//! named, and what is not known is never called a misfit.

use easylabs_ir::{DatasetFormat, DatasetManifest, DatasetSplit, Graph, SCHEMA_VERSION};
use easylabs_workbench::{
    DatasetInfo, DatasetPreview, ExampleFacts, Misfit, SplitIntegrity, TokenInput, data_misfit,
    pairs_misfit, training_part_misfit, workbench_texts,
};

fn graph(nodes: &str) -> Graph {
    let text = format!(
        r#"{{"schema_version": 1, "name": "main", "nodes": [{nodes}],
            "outputs": [{{"node": "ids", "port": "out"}}]}}"#
    );
    Graph::from_json(text.as_bytes()).unwrap()
}

fn dataset(format: DatasetFormat, part: &str, bytes: u64, state: SplitIntegrity) -> DatasetInfo {
    DatasetInfo {
        file: "data/story.json".to_owned(),
        manifest: DatasetManifest {
            schema_version: SCHEMA_VERSION,
            name: "story".to_owned(),
            title: None,
            format,
            vocabulary: Vec::new(),
            classes: Vec::new(),
            splits: vec![DatasetSplit {
                name: part.to_owned(),
                file: format!("data/story/{part}.txt"),
                sha256: "ab".repeat(32),
                bytes,
            }],
        },
        splits: vec![(part.to_owned(), state)],
    }
}

fn text(bytes: u64) -> DatasetInfo {
    dataset(
        DatasetFormat::Text,
        "train",
        bytes,
        SplitIntegrity::Verified,
    )
}

fn examples() -> DatasetInfo {
    dataset(
        DatasetFormat::JsonLines,
        "train",
        2048,
        SplitIntegrity::Verified,
    )
}

fn facts(items: &[&str], total: Option<u64>) -> ExampleFacts {
    ExampleFacts::of(&DatasetPreview {
        dataset: "story".to_owned(),
        split: "train".to_owned(),
        items: items.iter().map(|item| (*item).to_owned()).collect(),
        total,
    })
}

const BYTES: TokenInput = TokenInput {
    vocab: 256,
    context: 16,
};
const LETTERS: TokenInput = TokenInput {
    vocab: 29,
    context: 3,
};

#[test]
fn the_token_input_is_read_from_the_one_node_that_states_it() {
    let one = r#"{"id": "ids", "block": "std.input_ids", "params": {"vocab": 256, "context": 16}}"#;
    assert_eq!(TokenInput::of(&graph(one)), Some(BYTES));
    let without = r#"{"id": "ids", "block": "std.input_ids", "params": {"vocab": 256}}"#;
    assert_eq!(TokenInput::of(&graph(without)), None);
    let two = format!("{one}, {}", one.replace("\"ids\"", "\"more\""));
    assert_eq!(TokenInput::of(&graph(&two)), None, "which one is not known");
}

#[test]
fn plain_text_needs_every_byte_and_one_sequence() {
    assert_eq!(data_misfit(&text(2048), None, Some(&BYTES)), None);
    assert_eq!(
        data_misfit(&text(2048), None, Some(&LETTERS)),
        Some(Misfit::NotForText { vocab: 29 })
    );
    assert_eq!(data_misfit(&text(17), None, Some(&BYTES)), None);
    assert_eq!(
        data_misfit(&text(16), None, Some(&BYTES)),
        Some(Misfit::TooShort {
            bytes: 16,
            needed: 17
        }),
        "the byte after the sequence is its last answer"
    );
}

#[test]
fn examples_have_to_be_short_enough_and_known() {
    let good = facts(&[r#"{"ids":[1,2,28],"target":[2,28,99]}"#], Some(1));
    assert!(good.all);
    assert_eq!(data_misfit(&examples(), Some(&good), Some(&LETTERS)), None);
    let long = facts(&[r#"{"ids":[1,2,3,4],"target":[2,3,4,5]}"#], None);
    assert!(!long.all);
    assert_eq!(
        data_misfit(&examples(), Some(&long), Some(&LETTERS)),
        Some(Misfit::TooLong {
            positions: 4,
            context: 3
        })
    );
    let unknown = facts(&[r#"{"ids":[1,29],"target":[2,3]}"#], None);
    assert_eq!(
        data_misfit(&examples(), Some(&unknown), Some(&LETTERS)),
        Some(Misfit::UnknownToken { id: 29, last: 28 })
    );
}

#[test]
fn lines_that_are_no_examples_are_named_by_their_number() {
    let good = r#"{"ids":[1],"target":[2]}"#;
    for bad in [
        r#"{"prompt":"a","chosen":"b","rejected":"c"}"#,
        r#"{"ids":[],"target":[]}"#,
        r#"{"ids":[1,2],"target":[1]}"#,
        r#"{"ids":[-1],"target":[1]}"#,
    ] {
        assert_eq!(
            data_misfit(&examples(), Some(&facts(&[good, bad], None)), None),
            Some(Misfit::NoExample { entry: 2 }),
            "{bad}"
        );
    }
    let uneven = facts(&[good, r#"{"ids":[1,2],"target":[2,3]}"#], None);
    assert_eq!(
        data_misfit(&examples(), Some(&uneven), None),
        Some(Misfit::Uneven { entry: 2 })
    );
}

#[test]
fn what_is_not_known_is_no_misfit() {
    assert_eq!(data_misfit(&text(2048), None, None), None);
    assert_eq!(data_misfit(&examples(), None, Some(&LETTERS)), None);
    // A long entry is cut for a preview; that says nothing about the file.
    let cut = facts(&[r#"{"ids":[1,2,3,4,5,..."#], Some(1));
    assert_eq!(cut.no_example, None);
    assert!(!cut.all, "not every entry was read whole");
    assert_eq!(data_misfit(&examples(), Some(&cut), Some(&LETTERS)), None);
}

#[test]
fn the_training_part_has_to_be_there_and_unchanged() {
    let state =
        |part: &str, state| training_part_misfit(&dataset(DatasetFormat::Text, part, 2048, state));
    assert_eq!(state("train", SplitIntegrity::NotChecked), None);
    assert_eq!(
        state("validation", SplitIntegrity::Verified),
        Some(Misfit::NoTrainingPart)
    );
    assert_eq!(
        state("train", SplitIntegrity::Missing),
        Some(Misfit::Missing)
    );
    let changed = SplitIntegrity::Changed {
        expected: "a".to_owned(),
        found: "b".to_owned(),
    };
    assert_eq!(state("train", changed), Some(Misfit::Changed));
}

#[test]
fn training_on_pairs_needs_a_dataset_that_holds_some() {
    // Plain text never holds pairs, whatever is known of them.
    for known in [None, Some(false)] {
        assert_eq!(pairs_misfit(&text(2048), known), Some(Misfit::NoPairs));
    }
    assert_eq!(
        pairs_misfit(&examples(), Some(false)),
        Some(Misfit::NoPairs)
    );
    assert_eq!(pairs_misfit(&examples(), Some(true)), None);
    assert_eq!(
        pairs_misfit(&examples(), None),
        None,
        "not known, no misfit"
    );
    let gone = dataset(
        DatasetFormat::JsonLines,
        "train",
        2048,
        SplitIntegrity::Missing,
    );
    assert_eq!(pairs_misfit(&gone, Some(true)), Some(Misfit::Missing));
}

#[test]
fn every_reason_has_its_text_in_both_languages() {
    let texts = workbench_texts().unwrap();
    for misfit in [
        Misfit::NoTrainingPart,
        Misfit::Missing,
        Misfit::Changed,
        Misfit::NotForText { vocab: 29 },
        Misfit::TooShort {
            bytes: 3,
            needed: 17,
        },
        Misfit::NoExample { entry: 2 },
        Misfit::Uneven { entry: 2 },
        Misfit::TooLong {
            positions: 9,
            context: 3,
        },
        Misfit::NoPairs,
        Misfit::OnlyPairs,
        Misfit::UnknownToken { id: 40, last: 28 },
    ] {
        let message = misfit.msg();
        for language in [easylabs_ir::Language::En, easylabs_ir::Language::De] {
            let text = message.render(&texts.translator(language));
            assert!(!text.contains("[missing"), "{text}");
            assert!(!text.contains('{'), "{text}");
        }
    }
}
