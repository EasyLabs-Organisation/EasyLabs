//! What a migration writes about a file grows at most with that file: the report of an
//! old file with many fields that are not carried is bounded, says how many entries it
//! leaves out, and `report.json` as a whole stays within the budget for output.

mod common;

use common::*;
use easylabs_legacy_import::{ImportReport, MigrationOptions, migrate};
use serde_json::{Value, json};
use std::fs;

fn options() -> MigrationOptions {
    MigrationOptions {
        name: "Bounds".into(),
        logical_processors: Some(4),
    }
}

/// Files whose fields are all reported: unknown keys of a run report, bad keys of a
/// classic graph (one of them very long), extra files of a manifest.
fn hostile_files(old: &std::path::Path, scale: usize) -> u64 {
    let mut written = 0_u64;
    let mut write = |name: &str, value: &Value| {
        let bytes = serde_json::to_vec(value).unwrap();
        written += bytes.len() as u64;
        put(old, name, &bytes);
    };
    let mut run = serde_json::Map::new();
    run.insert("schema".into(), json!("architecture-toy-run-a01"));
    run.insert("steps".into(), json!(1));
    run.insert("train_trace".into(), json!([[1, 1.0, 0.5]]));
    for i in 0..8 * scale {
        run.insert(format!("k{i}"), json!(1));
    }
    write("run/run.json", &Value::Object(run));
    let mut config = serde_json::Map::new();
    for i in 0..scale {
        config.insert(format!("bad key {i:05} {}", "x".repeat(20)), json!(null));
    }
    config.insert(format!("huge_{}", "z".repeat(20 * scale)), json!(null));
    write(
        "classic.json",
        &json!({"name": "Amp", "nodes": [{"id": "n1", "kind": "input", "config": config}],
            "edges": []}),
    );
    written
}

#[test]
fn the_report_of_a_file_grows_at_most_with_the_file_and_counts_what_it_leaves_out() {
    for scale in [100, 1_000, 4_000] {
        let old = scratch("bounds-old");
        let input = hostile_files(&old, scale);
        let new = scratch("bounds-new");
        let mut limits = limits();
        limits.max_summary_bytes = 4_096;
        let migration = migrate(&old, &new, &options(), &limits).unwrap();
        let report = fs::metadata(new.join("legacy-import/report.json"))
            .unwrap()
            .len();
        // The report as a whole: about the input, never a multiple of it.
        assert!(
            report <= 2 * input + 64 * 1024,
            "scale {scale}: {input} bytes of input, {report} bytes of report"
        );
        for file in &migration.files {
            let entries: usize = file
                .reports
                .iter()
                .map(|r| r.lost.len() + r.assumed.len() + r.elsewhere.len())
                .sum();
            let left_out: u64 = file.reports.iter().map(|r| r.omitted.total()).sum();
            let shown = serde_json::to_vec(&file.reports).unwrap().len() as u64;
            assert!(
                shown <= 2 * limits.max_summary_bytes + 4_096,
                "scale {scale}: {} has {shown} bytes of reports ({entries} entries)",
                file.path
            );
            if scale >= 1_000 {
                assert!(
                    left_out > 0,
                    "scale {scale}: {} leaves nothing out",
                    file.path
                );
                // Losses still make the report incomplete.
                assert!(file.reports.iter().any(|r| !r.is_complete()));
            }
            for report in &file.reports {
                for item in report
                    .lost
                    .iter()
                    .chain(&report.assumed)
                    .chain(&report.elsewhere)
                {
                    assert!(item.field.chars().count() <= 200, "{}", item.field);
                }
            }
        }
        let _ = fs::remove_dir_all(old);
        let _ = fs::remove_dir_all(new);
    }
}

#[test]
fn the_report_of_the_migration_stays_within_the_budget_for_output() {
    let old = scratch("bounds-budget-old");
    for folder in 0..20 {
        let mut run = serde_json::Map::new();
        run.insert("schema".into(), json!("architecture-toy-run-a01"));
        run.insert("steps".into(), json!(1));
        run.insert("train_trace".into(), json!([[1, 1.0, 0.5]]));
        for i in 0..2_000 {
            run.insert(format!("k{i}"), json!(1));
        }
        put(
            &old,
            &format!("r{folder}/run.json"),
            &serde_json::to_vec(&run).unwrap(),
        );
    }
    let new = scratch("bounds-budget-new");
    let mut limits = limits();
    limits.max_output_bytes = 300_000;
    migrate(&old, &new, &options(), &limits).unwrap();
    let report = fs::metadata(new.join("legacy-import/report.json"))
        .unwrap()
        .len();
    assert!(
        report <= limits.max_output_bytes,
        "{report} bytes of report"
    );
    let _ = fs::remove_dir_all(old);
    let _ = fs::remove_dir_all(new);
}

/// The bytes that every entry of `report` takes, as it is written.
fn entry_bytes(report: &ImportReport) -> usize {
    let lists = [&report.lost, &report.assumed, &report.elsewhere];
    let entries = lists.into_iter().flatten().chain(&report.places);
    entries
        .map(|item| serde_json::to_vec(item).unwrap().len())
        .sum()
}

/// Each file keeps the bound for one file, but many of them together would take many times that
/// much memory. The entries of all files have a bound too, and what it leaves out is counted.
#[test]
fn the_entries_of_all_files_together_keep_a_bound_and_the_rest_is_counted() {
    const FILES: usize = 40;
    const FIELDS: usize = 200;
    let old = scratch("all-entries-old");
    for folder in 0..FILES {
        let mut run = serde_json::Map::new();
        run.insert("schema".into(), json!("architecture-toy-run-a01"));
        run.insert("steps".into(), json!(1));
        run.insert("train_trace".into(), json!([[1, 1.0, 0.5]]));
        for i in 0..FIELDS {
            run.insert(format!("k{i}"), json!(1));
        }
        let bytes = serde_json::to_vec(&run).unwrap();
        put(&old, &format!("r{folder:02}/run.json"), &bytes);
    }
    // Notebooks have one entry each, about the file as a whole.
    for index in 0..100 {
        put(
            &old,
            &format!("s/n{index:03}.ipynb"),
            br#"{"cells": [], "metadata": {}, "nbformat": 4, "nbformat_minor": 5}"#,
        );
    }
    let mut limits = limits();
    limits.max_report_bytes = 100_000;
    let new = scratch("all-entries-new");
    let migration = migrate(&old, &new, &options(), &limits).unwrap();
    let reports = || migration.files.iter().flat_map(|file| &file.reports);
    let held: usize = reports().map(entry_bytes).sum();
    assert!(held <= 100_000, "{held} bytes of entries");
    assert!(held > 40_000, "the bound is used: {held} bytes of entries");
    for file in &migration.files {
        let lost = |report: &ImportReport| report.lost.len() as u64 + report.omitted.lost;
        let named: u64 = file.reports.iter().map(lost).sum();
        let least = match file.path.starts_with('r') {
            true => FIELDS as u64,
            false => 1,
        };
        assert!(named >= least, "{}: {named} losses named", file.path);
    }
    let last = migration.files.last().unwrap();
    assert!(
        last.reports.iter().any(|report| report.omitted.lost > 0),
        "the last file is past the bound and says so: {last:?}"
    );
    let written = fs::metadata(new.join("legacy-import/report.json")).unwrap();
    assert!(written.len() <= limits.max_report_bytes);
}

/// Many small files, each with an entry about the file as a whole and a problem: the
/// report keeps to its bound whatever the number of files, and every file is either
/// listed or counted as left out.
#[test]
fn the_report_keeps_its_bound_whatever_the_number_of_files() {
    let old = scratch("many-small-old");
    for index in 0..300 {
        put(
            &old,
            &format!("notes/n{index:03}.ipynb"),
            br#"{"cells": [], "metadata": {}, "nbformat": 4, "nbformat_minor": 5}"#,
        );
    }
    let new = scratch("many-small-new");
    let mut limits = limits();
    limits.max_output_bytes = 50_000;
    let migration = migrate(&old, &new, &options(), &limits).unwrap();
    let report = fs::read(new.join("legacy-import/report.json")).unwrap();
    let bound = (limits.max_output_bytes / 2).max(16 * 1024);
    assert!(
        report.len() as u64 <= bound,
        "{} bytes of report, bound {bound}",
        report.len()
    );
    let value: Value = serde_json::from_slice(&report).unwrap();
    let count = |list: &Value| list.as_array().map_or(0, Vec::len) as u64;
    let left = |name: &str| value["left_out"][name].as_u64().unwrap_or(0);
    assert_eq!(
        count(&value["files"]) + left("files"),
        migration.files.len() as u64
    );
    assert_eq!(
        count(&value["survey"]["files"]) + left("survey.files"),
        migration.survey.files.len() as u64
    );
    assert!(
        left("files") > 0,
        "the test needs a report that does not fit whole"
    );
}
