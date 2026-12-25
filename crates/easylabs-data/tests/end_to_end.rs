//! The whole way through the data area: import, check, describe, split, list, read.

mod common;

use common::{Scratch, go, limits};
use easylabs_data::{
    Content, DescribeOptions, EntryContent, FieldKind, FieldRule, FieldRules, ImportRequest,
    OtherFields, SplitOptions, SplitRequest, SplitUnit, TrainingReader, check_dataset, describe,
    import_dataset, list_datasets, preview, split_dataset,
};
use easylabs_ir::DatasetFormat;
use std::{collections::BTreeSet, fs};

#[test]
fn import_check_describe_split_list_and_read() {
    let scratch = Scratch::new("end-to-end");
    let rules = Content::Fields(FieldRules {
        fields: vec![FieldRule {
            name: "text".to_owned(),
            kind: FieldKind::Text,
            required: true,
        }],
        others: OtherFields::Allow,
    });
    let mut source = String::new();
    for index in 0..100 {
        source.push_str(&format!(
            "{{\"text\":\"story number {}\",\"id\":{index}}}\r\n",
            index % 80
        ));
    }
    let path = scratch.source("stories.jsonl", source.as_bytes());

    let imported = import_dataset(
        &ImportRequest {
            source: &path,
            project: &scratch.project,
            name: "stories",
            split: "all",
            format: DatasetFormat::JsonLines,
            content: &rules,
        },
        &limits(),
        &mut go,
    )
    .unwrap();
    assert_eq!(imported.entries, 100);

    let checked = check_dataset(&scratch.dataset("stories"), &rules, &limits(), &mut go).unwrap();
    assert_eq!(checked.splits[0].entries, 100);

    let description = describe(
        &scratch.dataset("stories"),
        "all",
        &rules,
        &DescribeOptions {
            long_entry_characters: 1_000,
        },
        &limits(),
        &mut go,
    )
    .unwrap();
    assert_eq!(description.entries, 100);
    // Entries differ in "id", so none of them is a duplicate as a whole.
    assert_eq!(description.duplicate_entries, 0);

    let report = split_dataset(
        &SplitRequest {
            source: scratch.dataset("stories"),
            split: "all",
            content: &rules,
            target: "stories_split",
            options: SplitOptions {
                seed: 2026,
                validation_per_mille: 100,
                unit: SplitUnit::Field("text".to_owned()),
                deduplicate: false,
            },
        },
        &limits(),
        &mut go,
    )
    .unwrap();
    assert_eq!(report.units, 80);
    assert_eq!(report.validation.units, 8);

    let list = list_datasets(&scratch.project, &limits()).unwrap();
    let names: Vec<&str> = list.datasets.iter().map(|d| d.name.as_str()).collect();
    assert_eq!(names, ["stories", "stories_split"]);
    assert!(list.datasets.iter().all(|d| d.manifest.is_ok()));
    assert!(!list.more);

    let first = preview(
        &scratch.dataset("stories_split"),
        "validation",
        &rules,
        3,
        &limits(),
        &mut go,
    )
    .unwrap();
    assert_eq!(first.entries.len(), 3);
    assert!(!first.complete);

    let texts = |split: &str| -> BTreeSet<String> {
        let mut reader = TrainingReader::open(
            &scratch.dataset("stories_split"),
            split,
            &rules,
            1,
            &limits(),
            &mut go,
        )
        .unwrap();
        (0..reader.entries())
            .map(|_| match reader.next_entry().unwrap().content {
                EntryContent::Json(object) => object["text"].as_str().unwrap().to_owned(),
                EntryContent::Text(text) => text,
            })
            .collect()
    };
    let train = texts("train");
    let validation = texts("validation");
    assert_eq!(train.len() + validation.len(), 80);
    assert!(train.is_disjoint(&validation));

    let all_files: Vec<String> = scratch.project_tree();
    assert_eq!(
        all_files,
        [
            "data/",
            "data/stories.json",
            "data/stories/",
            "data/stories/all.jsonl",
            "data/stories_split.json",
            "data/stories_split/",
            "data/stories_split/train.jsonl",
            "data/stories_split/validation.jsonl",
        ]
    );
    scratch.remove();
}

#[test]
fn a_broken_manifest_is_listed_with_its_error() {
    let scratch = Scratch::new("list-broken");
    scratch.import("good", DatasetFormat::Text, b"text\n");
    fs::write(scratch.project.join("data/bad.json"), b"{ not json").unwrap();
    fs::write(scratch.project.join("data/notes.md"), b"not a manifest").unwrap();
    let list = list_datasets(&scratch.project, &limits()).unwrap();
    let names: Vec<&str> = list.datasets.iter().map(|d| d.name.as_str()).collect();
    // A file of the user takes its name like a folder would: no dataset can be created under
    // it, and the listing says so.
    assert_eq!(names, ["bad", "good", "notes.md"]);
    assert_eq!(
        list.datasets[0].manifest.as_ref().unwrap_err().code(),
        "EL-IR-003"
    );
    assert!(list.datasets[1].manifest.is_ok());
    assert_eq!(
        list.datasets[2].manifest.as_ref().unwrap_err().code(),
        "EL-DATA-026"
    );
    scratch.remove();
}

#[test]
fn a_project_without_data_has_an_empty_list() {
    let scratch = Scratch::new("list-empty");
    let list = list_datasets(&scratch.project, &limits()).unwrap();
    assert!(list.datasets.is_empty());
    assert!(!list.more);
    scratch.remove();
}

#[test]
fn a_preview_of_a_short_file_is_complete() {
    let scratch = Scratch::new("preview-short");
    scratch.import("two", DatasetFormat::Text, b"one\n\ntwo");
    let shown = preview(
        &scratch.dataset("two"),
        "train",
        &Content::Any,
        10,
        &limits(),
        &mut go,
    )
    .unwrap();
    assert!(shown.complete);
    let lines: Vec<u64> = shown.entries.iter().map(|entry| entry.line).collect();
    assert_eq!(lines, [1, 2, 3]);
    scratch.remove();
}
