//! The bounds of a migration: small copies by default, one budget for every byte written,
//! and a reason for every file that is not copied.

mod common;

use common::{limits, put, sample_bytes, scratch};
use easylabs_ir::{Hardware, SafetyProfile};
use easylabs_legacy_import::{
    LegacyLimits, MigrationOptions, MigrationState, migrate, migration_state,
};
use std::fs;

fn options() -> MigrationOptions {
    MigrationOptions {
        name: "Demo".to_owned(),
        logical_processors: Some(4),
    }
}

fn old_folder(name: &str) -> std::path::PathBuf {
    let old = scratch(name);
    for file in ["job.json", "train.txt", "sft.jsonl", "eval.jsonl"] {
        put(
            &old,
            &format!("job/{file}"),
            &sample_bytes(&format!("job/{file}")),
        );
    }
    put(
        &old,
        "graph.json",
        &sample_bytes("classic/Qwen_Beispielprojekt.json"),
    );
    old
}

/// Copies and weights are bounded by what is read as a whole (64 MiB in the standard
/// profile), not by what may be streamed (64 GiB): a copy of the old project is an
/// archive of its own small files, and weights are held in memory while they are
/// converted. Everything written together is bounded by what may be streamed.
#[test]
fn the_default_bounds_are_small_for_copies_and_weights() {
    let ir = SafetyProfile::Standard.limits(&Hardware { memory_mib: 16_384 });
    let legacy = LegacyLimits::from_limits(&ir);
    assert_eq!(legacy.max_copy_bytes, 64 * 1024 * 1024);
    assert_eq!(legacy.max_copy_bytes, ir.files.max_file_bytes);
    assert_eq!(legacy.max_weight_bytes, ir.files.max_file_bytes);
    assert_eq!(legacy.max_output_bytes, ir.files.max_streamed_bytes);
    // The report is held in memory, and no number of files makes it larger.
    assert_eq!(legacy.max_report_bytes, 16 * 1_000_000);
}

#[test]
fn everything_a_migration_writes_fits_into_one_budget() {
    let old = old_folder("budget-old");
    let new = scratch("budget-new");
    let budget = 6_000;
    let small = LegacyLimits {
        max_output_bytes: budget,
        ..limits()
    };
    let migration = migrate(&old, &new, &options(), &small).expect("migration");
    let total: u64 = migration
        .written
        .iter()
        .map(|path| fs::metadata(new.join(path)).expect(path).len())
        .sum();
    assert!(total <= budget, "{total} bytes written");
    assert!(
        migration
            .files
            .iter()
            .flat_map(|file| &file.problems)
            .any(|problem| problem.code == "EL-LEGACY-013"),
        "a file over the budget is reported"
    );
    assert_eq!(
        migration_state(&new).expect("state"),
        MigrationState::Complete
    );
    common::assert_references_hold(&new, &migration.written);
}

#[test]
fn a_file_that_is_not_copied_says_why() {
    let old = old_folder("not-copied-old");
    let new = scratch("not-copied-new");
    let small = LegacyLimits {
        max_copy_bytes: 200,
        ..limits()
    };
    let migration = migrate(&old, &new, &options(), &small).expect("migration");
    for file in &migration.files {
        match (&file.copied_to, &file.not_copied) {
            (Some(_), None) => {}
            (None, Some(reason)) => assert!(!reason.is_empty()),
            other => panic!("{}: {other:?}", file.path),
        }
    }
    let graph = migration
        .files
        .iter()
        .find(|file| file.path == "graph.json")
        .expect("outcome");
    assert!(
        graph
            .not_copied
            .as_deref()
            .is_some_and(|reason| reason.contains("200 bytes")),
        "{graph:?}"
    );
}
