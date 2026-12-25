//! No way of a migration follows a link out of the old folder or writes out of the new one.

mod common;

use common::{file_link, folder_link, limits, put, sample_bytes, scratch};
use easylabs_legacy_import::{MigrationOptions, migrate, survey};
use std::fs;

fn options() -> MigrationOptions {
    MigrationOptions {
        name: "Demo".to_owned(),
        logical_processors: None,
    }
}

#[test]
fn an_old_folder_given_as_a_link_is_refused() {
    let real = scratch("real-old");
    put(&real, "job/job.json", &sample_bytes("job/job.json"));
    let base = scratch("link-base");
    let link = base.join("old");
    folder_link(&link, &real).expect(
        "a folder link needs no special right: a junction on Windows, a symbolic link elsewhere",
    );
    assert_eq!(
        survey(&link, &limits()).expect_err("survey").code(),
        "EL-LEGACY-010"
    );
    let new = scratch("link-new");
    let error = migrate(&link, &new, &options(), &limits()).expect_err("a linked old folder");
    assert_eq!(error.code(), "EL-LEGACY-010", "{error}");
    assert_eq!(
        fs::read_dir(&new).expect("new").count(),
        0,
        "nothing written"
    );
}

#[test]
fn a_new_folder_given_as_a_link_is_refused_like_an_old_one() {
    let old = scratch("new-link-old");
    put(&old, "job/job.json", &sample_bytes("job/job.json"));
    let real = scratch("new-link-real");
    let base = scratch("new-link-base");
    let link = base.join("new");
    folder_link(&link, &real).expect(
        "a folder link needs no special right: a junction on Windows, a symbolic link elsewhere",
    );
    let error = migrate(&old, &link, &options(), &limits()).expect_err("a linked new folder");
    assert_eq!(error.code(), "EL-LEGACY-010", "{error}");
    assert_eq!(
        fs::read_dir(&real).expect("real").count(),
        0,
        "nothing written"
    );
    easylabs_ir::test_links::remove_link(&link);
    for folder in [old, real, base] {
        let _ = fs::remove_dir_all(folder);
    }
}

#[test]
fn files_linked_beside_a_report_or_a_job_are_not_read() {
    let outside = scratch("outside-files");
    let architecture = put(
        &outside,
        "architecture.json",
        &sample_bytes("architektur/Lauf_Transformer_A01/architecture.json"),
    );
    let train = put(&outside, "train.txt", &sample_bytes("job/train.txt"));
    let old = scratch("linked-files-old");
    put(
        &old,
        "run/report.json",
        &sample_bytes("architektur/Lauf_Transformer_A01/report.json"),
    );
    put(&old, "job/job.json", &sample_bytes("job/job.json"));
    put(&old, "job/sft.jsonl", &sample_bytes("job/sft.jsonl"));
    put(&old, "job/eval.jsonl", &sample_bytes("job/eval.jsonl"));
    let linked = file_link(&old.join("run/architecture.json"), &architecture)
        .and_then(|()| file_link(&old.join("job/train.txt"), &train));
    if let Err(error) = linked {
        // Past the capture of the test harness, so that every run shows what it did not check.
        let _ = std::io::Write::write_fmt(
            &mut std::io::stderr(),
            format_args!(
                "NOT CHECKED: this account may not make file links, so \
                 files linked beside a report or a job were not tried: {error}\n"
            ),
        );
        return;
    }
    let new = scratch("linked-files-new");
    let migration = migrate(&old, &new, &options(), &limits()).expect("migration");
    for skipped in ["run/architecture.json", "job/train.txt"] {
        assert!(
            migration
                .survey
                .skipped
                .iter()
                .any(|entry| entry.path == skipped),
            "{skipped}"
        );
    }
    assert!(!new.join("legacy-import/traces").exists());
    assert!(!new.join("data/job_job-pretraining.json").exists());
    assert!(!new.join("recipes/job_job-pretraining.json").exists());
}

#[test]
fn a_folder_of_the_old_project_that_is_a_link_is_not_entered() {
    let outside = scratch("outside-folder");
    put(&outside, "job.json", &sample_bytes("job/job.json"));
    let old = scratch("linked-folder-old");
    put(&old, "notes.txt", b"notes");
    folder_link(&old.join("job"), &outside).expect(
        "a folder link needs no special right: a junction on Windows, a symbolic link elsewhere",
    );
    let new = scratch("linked-folder-new");
    let migration = migrate(&old, &new, &options(), &limits()).expect("migration");
    assert!(
        migration
            .files
            .iter()
            .all(|file| !file.path.starts_with("job"))
    );
    assert!(!new.join("legacy-import/original/job").exists());
}
