//! Splitting a dataset into a part to train on and a part to validate on.

mod common;

use common::{Scratch, go, limits};
use easylabs_data::{
    Content, DataError, SplitOptions, SplitReport, SplitRequest, SplitUnit, Stage, TRAIN_SPLIT,
    VALIDATION_SPLIT, check_dataset, split_dataset,
};
use easylabs_ir::{ClassName, DatasetFormat, DatasetManifest, JsonFile};
use std::{collections::BTreeSet, fs, ops::ControlFlow};

fn options(seed: u64, unit: SplitUnit) -> SplitOptions {
    SplitOptions {
        seed,
        validation_per_mille: 250,
        unit,
        deduplicate: false,
    }
}

fn split(scratch: &Scratch, source: &str, target: &str, options: SplitOptions) -> SplitReport {
    try_split(scratch, source, target, &Content::Any, options).unwrap()
}

fn try_split(
    scratch: &Scratch,
    source: &str,
    target: &str,
    content: &Content,
    options: SplitOptions,
) -> Result<SplitReport, DataError> {
    let request = SplitRequest {
        source: scratch.dataset(source),
        split: "train",
        content,
        target,
        options,
    };
    split_dataset(&request, &limits(), &mut go)
}

fn part(scratch: &Scratch, target: &str, name: &str, extension: &str) -> String {
    fs::read_to_string(
        scratch
            .project
            .join(format!("data/{target}/{name}.{extension}")),
    )
    .unwrap()
}

fn numbered_lines(count: usize) -> String {
    (0..count).map(|index| format!("line {index}\n")).collect()
}

#[test]
fn json_lines_are_split_by_entry_into_checked_files() {
    let scratch = Scratch::new("split-entries");
    let lines: String = (0..40)
        .map(|index| format!("{{\"text\":\"entry {index}\"}}\n"))
        .collect();
    scratch.import("notes", DatasetFormat::JsonLines, lines.as_bytes());
    let report = split(
        &scratch,
        "notes",
        "notes_split",
        options(1, SplitUnit::Entries),
    );

    assert_eq!(report.units, 40);
    assert_eq!(report.validation.units, 10);
    assert_eq!(report.train.units, 30);
    assert_eq!(report.validation.entries + report.train.entries, 40);
    let names: Vec<&str> = report
        .manifest
        .splits
        .iter()
        .map(|split| split.name.as_str())
        .collect();
    assert_eq!(names, [TRAIN_SPLIT, VALIDATION_SPLIT]);
    assert_eq!(
        report.manifest.splits[0].file,
        "data/notes_split/train.jsonl"
    );
    assert_eq!(
        report.manifest.splits[1].file,
        "data/notes_split/validation.jsonl"
    );
    let check = check_dataset(
        &scratch.dataset("notes_split"),
        &Content::Any,
        &limits(),
        &mut go,
    )
    .unwrap();
    assert_eq!(check.splits[0].entries, 30);
    assert_eq!(check.splits[1].entries, 10);

    let train = part(&scratch, "notes_split", "train", "jsonl");
    let validation = part(&scratch, "notes_split", "validation", "jsonl");
    let mut all: Vec<&str> = train.lines().chain(validation.lines()).collect();
    all.sort();
    let mut expected: Vec<&str> = lines.lines().collect();
    expected.sort();
    assert_eq!(all, expected);
    scratch.remove();
}

#[test]
fn the_parts_keep_the_names_of_the_tokens_and_the_answers() {
    let scratch = Scratch::new("split-names");
    let lines: String = (0..8)
        .map(|index| format!("{{\"ids\":[{index}],\"target\":[{}]}}\n", index % 2))
        .collect();
    scratch.import("signs", DatasetFormat::JsonLines, lines.as_bytes());
    let file = scratch.project.join("data/signs.json");
    let mut manifest = DatasetManifest::from_json(&fs::read(&file).unwrap()).unwrap();
    assert!(manifest.vocabulary.is_empty() && manifest.classes.is_empty());
    manifest.vocabulary = "abcdefgh".chars().map(String::from).collect();
    manifest.classes = [("even", "gerade"), ("odd", "ungerade")]
        .map(|(en, de)| ClassName {
            en: en.to_owned(),
            de: de.to_owned(),
        })
        .to_vec();
    fs::write(&file, manifest.to_json().unwrap()).unwrap();

    let report = split(&scratch, "signs", "parts", options(1, SplitUnit::Entries));
    assert_eq!(report.manifest.vocabulary, manifest.vocabulary);
    assert_eq!(report.manifest.classes, manifest.classes);
    let written = fs::read(scratch.project.join("data/parts.json")).unwrap();
    assert_eq!(
        DatasetManifest::from_json(&written).unwrap(),
        report.manifest
    );
    scratch.remove();
}

#[test]
fn the_same_seed_gives_the_same_files_and_another_seed_others() {
    let scratch = Scratch::new("split-determinism");
    scratch.import("lines", DatasetFormat::Text, numbered_lines(60).as_bytes());
    split(&scratch, "lines", "first", options(42, SplitUnit::Lines(3)));
    split(
        &scratch,
        "lines",
        "second",
        options(42, SplitUnit::Lines(3)),
    );
    split(&scratch, "lines", "third", options(43, SplitUnit::Lines(3)));
    let validation = |target: &str| part(&scratch, target, "validation", "txt");
    assert_eq!(validation("first"), validation("second"));
    assert_eq!(
        part(&scratch, "first", "train", "txt"),
        part(&scratch, "second", "train", "txt")
    );
    assert_ne!(validation("first"), validation("third"));
    scratch.remove();
}

#[test]
fn text_is_split_in_blocks_of_whole_lines() {
    let scratch = Scratch::new("split-blocks");
    scratch.import("lines", DatasetFormat::Text, numbered_lines(40).as_bytes());
    let report = split(&scratch, "lines", "blocks", options(5, SplitUnit::Lines(4)));
    assert_eq!(report.units, 10);
    assert_eq!(report.validation.units, 3);
    let validation = part(&scratch, "blocks", "validation", "txt");
    let numbers: Vec<usize> = validation
        .lines()
        .map(|line| line.trim_start_matches("line ").parse().unwrap())
        .collect();
    assert_eq!(numbers.len(), 12);
    for block in numbers.chunks(4) {
        assert_eq!(block[0] % 4, 0, "{numbers:?}");
        assert_eq!(block, [block[0], block[0] + 1, block[0] + 2, block[0] + 3]);
    }
    scratch.remove();
}

#[test]
fn paragraphs_stay_together_and_apart() {
    let scratch = Scratch::new("split-paragraphs");
    let mut text = String::new();
    for index in 0..8 {
        text.push_str(&format!(
            "paragraph {index} first\r\nparagraph {index} second\r\n\r\n"
        ));
    }
    scratch.import("prose", DatasetFormat::Text, text.as_bytes());
    let report = split(
        &scratch,
        "prose",
        "parts",
        options(9, SplitUnit::Paragraphs),
    );
    assert_eq!(report.units, 8);
    assert_eq!(report.validation.units, 2);
    let validation = part(&scratch, "parts", "validation", "txt");
    let paragraphs: Vec<&str> = validation.split("\n\n").filter(|p| !p.is_empty()).collect();
    assert_eq!(paragraphs.len(), 2, "{validation:?}");
    for paragraph in paragraphs {
        let lines: Vec<&str> = paragraph.lines().collect();
        assert_eq!(lines.len(), 2);
        assert!(lines[0].ends_with("first") && lines[1].ends_with("second"));
    }
    assert!(!validation.contains('\r'));
    scratch.remove();
}

#[test]
fn a_duplicate_never_lands_in_both_parts() {
    let scratch = Scratch::new("split-duplicates");
    let mut lines = String::new();
    for index in 0..30 {
        lines.push_str(&format!("{{\"text\":\"entry {}\"}}\n", index % 7));
        lines.push_str(&format!("{{ \"text\" : \"entry  {}\" }}\n", index % 7));
    }
    scratch.import("dups", DatasetFormat::JsonLines, lines.as_bytes());
    for seed in 0..12 {
        let target = format!("dups_{seed}");
        let report = split(&scratch, "dups", &target, options(seed, SplitUnit::Entries));
        assert_eq!(report.units, 7);
        assert_eq!(report.train.entries + report.validation.entries, 60);
        let normalize = |line: &str| {
            let value: serde_json::Value = serde_json::from_str(line).unwrap();
            value["text"]
                .as_str()
                .unwrap()
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
        };
        let train: BTreeSet<String> = part(&scratch, &target, "train", "jsonl")
            .lines()
            .map(normalize)
            .collect();
        let validation: BTreeSet<String> = part(&scratch, &target, "validation", "jsonl")
            .lines()
            .map(normalize)
            .collect();
        assert!(train.is_disjoint(&validation), "seed {seed}");
        assert!(!train.is_empty() && !validation.is_empty());
    }
    scratch.remove();
}

#[test]
fn duplicates_can_be_dropped() {
    let scratch = Scratch::new("split-dedup");
    scratch.import("dups", DatasetFormat::Text, b"a\nb\na\nc\nb\nd\n");
    let report = split(
        &scratch,
        "dups",
        "clean",
        SplitOptions {
            deduplicate: true,
            ..options(3, SplitUnit::Lines(1))
        },
    );
    assert_eq!(report.duplicates_dropped, 2);
    let train = part(&scratch, "clean", "train", "txt");
    let validation = part(&scratch, "clean", "validation", "txt");
    let mut all: Vec<&str> = train.lines().chain(validation.lines()).collect();
    all.sort();
    assert_eq!(all, ["a", "b", "c", "d"]);
    scratch.remove();
}

#[test]
fn a_field_keeps_its_entries_together() {
    let scratch = Scratch::new("split-field");
    let mut lines = String::new();
    for index in 0..24 {
        let line = serde_json::json!({
            "prompt": format!("question {}", index % 6),
            "chosen": format!("good {index}"),
            "rejected": format!("bad {index}"),
        });
        lines.push_str(&format!("{line}\n"));
    }
    scratch
        .try_import(
            "prefs",
            DatasetFormat::JsonLines,
            &Content::Preferences,
            lines.as_bytes(),
        )
        .unwrap();
    let report = try_split(
        &scratch,
        "prefs",
        "prefs_split",
        &Content::Preferences,
        options(11, SplitUnit::Field("prompt".to_owned())),
    )
    .unwrap();
    assert_eq!(report.units, 6);
    let prompts = |name: &str| -> BTreeSet<String> {
        part(&scratch, "prefs_split", name, "jsonl")
            .lines()
            .map(|line| {
                let value: serde_json::Value = serde_json::from_str(line).unwrap();
                value["prompt"].as_str().unwrap().to_owned()
            })
            .collect()
    };
    assert!(prompts("train").is_disjoint(&prompts("validation")));
    assert_eq!(report.validation.entries, 4 * report.validation.units);
    scratch.remove();
}

#[test]
fn units_that_do_not_fit_the_format_are_refused() {
    let scratch = Scratch::new("split-unit");
    scratch.import("plain", DatasetFormat::Text, b"a\nb\n");
    scratch.import("lines", DatasetFormat::JsonLines, b"{\"a\":1}\n{\"a\":2}\n");
    for (source, unit) in [
        ("plain", SplitUnit::Entries),
        ("plain", SplitUnit::Field("a".to_owned())),
        ("plain", SplitUnit::Lines(0)),
        ("lines", SplitUnit::Paragraphs),
        ("lines", SplitUnit::Lines(2)),
    ] {
        let error =
            try_split(&scratch, source, "out", &Content::Any, options(1, unit)).unwrap_err();
        assert!(
            matches!(error, DataError::InvalidRequest { .. }),
            "{error:?}"
        );
    }
    let mut share = options(1, SplitUnit::Lines(1));
    for per_mille in [0, 1000] {
        share.validation_per_mille = per_mille;
        let error = try_split(&scratch, "plain", "out", &Content::Any, share.clone()).unwrap_err();
        assert!(
            matches!(error, DataError::InvalidRequest { .. }),
            "{error:?}"
        );
    }
    assert!(!scratch.project.join("data/out").exists());
    scratch.remove();
}

#[test]
fn a_missing_field_names_its_line() {
    let scratch = Scratch::new("split-missing-field");
    scratch.import("lines", DatasetFormat::JsonLines, b"{\"a\":1}\n{\"b\":2}\n");
    let error = try_split(
        &scratch,
        "lines",
        "out",
        &Content::Any,
        options(1, SplitUnit::Field("a".to_owned())),
    )
    .unwrap_err();
    assert!(
        matches!(error, DataError::Entry { line: 2, .. }),
        "{error:?}"
    );
    assert_eq!(error.code(), "EL-DATA-106");
    assert!(!scratch.project.join("data/out").exists());
    assert!(!scratch.project.join("data/out.json").exists());
    scratch.remove();
}

#[test]
fn one_unit_cannot_be_split() {
    let scratch = Scratch::new("split-one");
    scratch.import("same", DatasetFormat::Text, b"same\nsame\n  same\n");
    let error = try_split(
        &scratch,
        "same",
        "out",
        &Content::Any,
        options(1, SplitUnit::Lines(1)),
    )
    .unwrap_err();
    assert!(
        matches!(error, DataError::TooFewUnits { units: 1, .. }),
        "{error:?}"
    );
    assert_eq!(error.code(), "EL-DATA-040");
    assert!(!scratch.project.join("data/out").exists());
    scratch.remove();
}

#[test]
fn an_existing_target_is_not_replaced() {
    let scratch = Scratch::new("split-exists");
    scratch.import("lines", DatasetFormat::Text, numbered_lines(10).as_bytes());
    scratch.import("taken", DatasetFormat::Text, b"keep\n");
    let error = try_split(
        &scratch,
        "lines",
        "taken",
        &Content::Any,
        options(1, SplitUnit::Lines(1)),
    )
    .unwrap_err();
    assert!(matches!(error, DataError::Exists { .. }), "{error:?}");
    assert_eq!(part(&scratch, "taken", "train", "txt"), "keep\n");
    scratch.remove();
}

#[test]
fn a_cancelled_split_leaves_nothing_behind() {
    let scratch = Scratch::new("split-cancel");
    scratch.import("lines", DatasetFormat::Text, numbered_lines(10).as_bytes());
    let before = scratch.project_tree();
    let request = SplitRequest {
        source: scratch.dataset("lines"),
        split: "train",
        content: &Content::Any,
        target: "out",
        options: options(1, SplitUnit::Lines(1)),
    };
    let mut stages = Vec::new();
    let error = split_dataset(&request, &limits(), &mut |progress| {
        stages.push(progress.stage);
        if progress.stage == Stage::Writing && progress.done_bytes > 0 {
            ControlFlow::Break(())
        } else {
            ControlFlow::Continue(())
        }
    })
    .unwrap_err();
    assert!(matches!(error, DataError::Cancelled), "{error:?}");
    assert_eq!(stages.first(), Some(&Stage::Grouping));
    assert_eq!(stages.last(), Some(&Stage::Writing));
    assert_eq!(scratch.project_tree(), before);
    scratch.remove();
}

#[test]
fn a_changed_source_is_not_split() {
    let scratch = Scratch::new("split-changed");
    scratch.import("lines", DatasetFormat::Text, numbered_lines(10).as_bytes());
    fs::write(
        scratch.project.join("data/lines/train.txt"),
        numbered_lines(11),
    )
    .unwrap();
    let error = try_split(
        &scratch,
        "lines",
        "out",
        &Content::Any,
        options(1, SplitUnit::Lines(1)),
    )
    .unwrap_err();
    assert_eq!(error.code(), "EL-DATA-023", "{error:?}");
    assert!(!scratch.project.join("data/out").exists());
    scratch.remove();
}

/// Long identification numbers go beyond what a JSON reader keeps to the last digit. Groups
/// that differ in that digit are still groups of their own.
#[test]
fn groups_named_by_very_large_numbers_are_not_joined() {
    let scratch = Scratch::new("split-large-numbers");
    let lines: String = (0..8)
        .flat_map(|id| [(id, "one"), (id, "two")])
        .map(|(id, text)| format!("{{\"text\":\"{text}\",\"id\":3402823669209384634{id}}}\n"))
        .collect();
    scratch.import("ids", DatasetFormat::JsonLines, lines.as_bytes());
    let report = split(
        &scratch,
        "ids",
        "ids_split",
        options(3, SplitUnit::Field("id".to_owned())),
    );
    assert_eq!(report.units, 8);
    assert_eq!(report.validation.units, 2);
    scratch.remove();
}
