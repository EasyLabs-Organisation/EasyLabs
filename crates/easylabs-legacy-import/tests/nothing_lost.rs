//! Nothing of an old file is lost without a word: whatever no written new file and no copy
//! carries is listed as lost in a report of the file, whatever the reason: a new file that
//! cannot be written, a format that is only shown, a summary that is cut, a part of the
//! import that failed.

mod common;

use common::*;
use easylabs_legacy_import::{
    FileOutcome, Handling, Migration, MigrationOptions, Stage, facts_of, migrate,
};
use serde_json::json;
use std::fs;
use std::path::Path;

fn options() -> MigrationOptions {
    MigrationOptions {
        name: "Nothing lost".into(),
        logical_processors: Some(4),
    }
}

fn outcome<'m>(migration: &'m Migration, path: &str) -> &'m FileOutcome {
    migration
        .files
        .iter()
        .find(|file| file.path == path)
        .unwrap_or_else(|| panic!("{path} is not in the migration"))
}

fn lost(outcome: &FileOutcome) -> Vec<String> {
    outcome
        .reports
        .iter()
        .flat_map(|report| report.lost_fields())
        .map(str::to_owned)
        .collect()
}

fn elsewhere(outcome: &FileOutcome) -> Vec<String> {
    outcome
        .reports
        .iter()
        .flat_map(|report| report.elsewhere_fields())
        .map(str::to_owned)
        .collect()
}

/// A configurable text job with its three data files, as the old worker wrote it.
fn text_job(old: &Path, with_data: bool) {
    let (train, sft, eval) = (
        b"hello world\n".as_slice(),
        b"{\"prompt\":\"a\",\"completion\":\"b\"}\n".as_slice(),
        b"{\"prompt\":\"c\",\"completion\":\"d\"}\n".as_slice(),
    );
    if with_data {
        put(old, "train.txt", train);
        put(old, "sft.jsonl", sft);
        put(old, "eval.jsonl", eval);
    }
    let job = json!({
        "schema": "kb-native-text-worker-job-v2",
        "profile": {"cpu_percent": 50},
        "files": [facts_of(train).sha256, facts_of(sft).sha256, facts_of(eval).sha256],
        "recipe": {"seed": 7, "width": 12, "context_tokens": 16, "pre_updates": 10,
            "sft_updates": 20}
    });
    put(old, "job.json", &serde_json::to_vec(&job).unwrap());
}

#[test]
fn a_new_file_that_cannot_be_written_is_reported_as_lost() {
    let old = scratch("lost-write-old");
    text_job(&old, true);
    let clean = scratch("lost-write-clean");
    let migration = migrate(&old, &clean, &options(), &limits()).unwrap();
    let made: Vec<String> = outcome(&migration, "job.json").made.clone();
    assert!(made.len() >= 5, "{made:?}");
    for path in &made {
        // Another program puts something in the way of exactly this file.
        let new = scratch("lost-write-new");
        let migration = migrate_while(&old, &new, &options(), &limits(), Stage::Copy, || {
            put(&new, path, b"in the way");
        })
        .unwrap();
        let job = outcome(&migration, "job.json");
        assert!(!job.made.contains(path), "{path}");
        assert!(
            lost(job).contains(&format!("({path})")),
            "{path} is not reported: {:?}",
            lost(job)
        );
        let _ = fs::remove_dir_all(new);
    }
    // When the budget for output runs out, every file of the job that is not written is
    // reported, whatever the budget.
    for budget in [200, 600, 1_200, 2_400, 4_000] {
        let new = scratch("lost-budget-new");
        let mut tight = limits();
        tight.max_output_bytes = budget;
        let migration = migrate(&old, &new, &options(), &tight).unwrap();
        let job = outcome(&migration, "job.json");
        for path in made.iter().filter(|path| !job.made.contains(path)) {
            assert!(
                lost(job).contains(&format!("({path})")),
                "budget {budget}: {path} is not reported: {:?}",
                lost(job)
            );
        }
        let _ = fs::remove_dir_all(new);
    }
    let _ = fs::remove_dir_all(old);
    let _ = fs::remove_dir_all(clean);
}

#[test]
fn a_field_another_part_would_carry_is_lost_when_that_part_fails() {
    // The data files of the job are missing, so no dataset is made of them.
    let old = scratch("lost-dataset-old");
    text_job(&old, false);
    let new = scratch("lost-dataset-new");
    let migration = migrate(&old, &new, &options(), &limits()).unwrap();
    let job = outcome(&migration, "job.json");
    assert!(!job.problems.is_empty());
    assert!(lost(job).contains(&"files".to_owned()), "{:?}", lost(job));
    assert!(
        !elsewhere(job).contains(&"files".to_owned()),
        "{:?}",
        elsewhere(job)
    );
    let _ = fs::remove_dir_all(old);
    let _ = fs::remove_dir_all(new);
}

#[test]
fn every_file_of_a_known_format_is_carried_or_reported() {
    let old = scratch("lost-formats-old");
    put(
        &old,
        "demo.ipynb",
        &serde_json::to_vec(&json!({"cells": [], "metadata": {}, "nbformat": 4,
            "nbformat_minor": 5}))
        .unwrap(),
    );
    put(&old, "model.safetensors", &transformer_weights());
    put(
        &old,
        "media.jsonl",
        b"{\"id\":\"a\",\"source\":\"s\",\"family\":\"f\",\"split\":\"train\",\"kind\":\"image\",\"path\":\"a.png\",\"sha256\":\"00\"}\n",
    );
    put(&old, "provenance.jsonl", b"{\"source\":\"x\"}\n");
    text_job(&old, true);
    for (name, mut limits) in [
        ("plain", limits()),
        ("small summaries", {
            let mut small = limits();
            small.max_summary_bytes = 20;
            small
        }),
        ("no copies", {
            let mut none = limits();
            none.max_copy_bytes = 0;
            none
        }),
    ] {
        limits.max_summary_bytes = limits.max_summary_bytes.max(1);
        let new = scratch("lost-formats-new");
        let migration = migrate(&old, &new, &options(), &limits).unwrap();
        for (entry, file) in migration.survey.files.iter().zip(&migration.files) {
            let converted = matches!(
                entry.handling,
                Handling::Full { .. } | Handling::Partial { .. } | Handling::ViewOnly { .. }
            );
            if !converted {
                continue;
            }
            // Either the unchanged copy is there, or a report says what became of it.
            assert!(
                file.copied_to.is_some() || !file.reports.is_empty(),
                "{name}: {} is neither copied nor reported",
                file.path
            );
            // A summary that was cut says so.
            for made in file.made.iter().filter(|made| made.contains("/summaries/")) {
                let summary: serde_json::Value =
                    serde_json::from_slice(&fs::read(new.join(made)).unwrap()).unwrap();
                if summary["omitted"].as_u64().unwrap_or(0) > 0 {
                    assert!(
                        lost(file).contains(&"(summary)".to_owned()),
                        "{name}: {made}"
                    );
                }
            }
        }
        // The notebook is shown in a summary, as the catalog says.
        let notebook = outcome(&migration, "demo.ipynb");
        assert!(
            notebook
                .made
                .iter()
                .any(|made| made.starts_with("legacy-import/summaries/")),
            "{name}: {notebook:?}"
        );
        // The weights keep their texts in a summary, and say when it is cut.
        let weights = outcome(&migration, "model.safetensors");
        assert!(
            weights
                .made
                .iter()
                .any(|made| made.starts_with("legacy-import/summaries/")),
            "{name}: {weights:?}"
        );
        let _ = fs::remove_dir_all(new);
    }
    let _ = fs::remove_dir_all(old);
}

/// A field another part was to carry, whose entry the bound of the report left out, counts
/// as lost when that part fails: a text job without its data files, with a small bound.
#[test]
fn a_left_out_entry_that_was_to_be_carried_elsewhere_counts_as_lost() {
    let old = scratch("left-out-elsewhere-old");
    put(&old, "job/job.json", &sample_bytes("job/job.json"));
    let new = scratch("left-out-elsewhere-new");
    let mut limits = limits();
    limits.max_summary_bytes = 200;
    let options = MigrationOptions {
        name: "Left out".to_owned(),
        logical_processors: Some(4),
    };
    let migration = migrate(&old, &new, &options, &limits).expect("migration");
    let job = migration
        .files
        .iter()
        .find(|file| file.path == "job/job.json")
        .expect("the job");
    assert!(!job.problems.is_empty(), "the dataset cannot be made");
    for report in &job.reports {
        assert!(!report.elsewhere_fields().contains(&"files"), "{report:#?}");
        assert_eq!(report.omitted.elsewhere, 0, "{report:#?}");
    }
    let lost: u64 = job.reports.iter().map(|report| report.omitted.lost).sum();
    let listed = job
        .reports
        .iter()
        .any(|report| report.lost_fields().contains(&"files"));
    assert!(lost > 0 || listed, "{:#?}", job.reports);
}
