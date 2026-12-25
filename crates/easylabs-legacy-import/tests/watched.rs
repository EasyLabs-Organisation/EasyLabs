//! A survey and a migration that say how far they are, can be stopped, and stop by
//! themselves on a full drive; a new folder that is made only where it may be; and a folder
//! that is told from an old project.

mod common;

use common::{limits, put, sample_bytes, scratch};
use easylabs_ir::faults::{FileSystem, on_this_thread};
use easylabs_legacy_import::{
    IMPORT_FOLDER, LegacyError, LegacyLimits, MigrationOptions, MigrationState, Progress,
    REPORT_FILE, Stage, check_apart, migrate, migrate_watched, migration_state, recognize, survey,
    survey_watched,
};
use std::{
    cell::Cell,
    collections::BTreeMap,
    fs,
    io::ErrorKind,
    ops::ControlFlow,
    path::{Path, PathBuf},
};

fn options() -> MigrationOptions {
    MigrationOptions {
        name: "Demo".to_owned(),
        logical_processors: Some(4),
    }
}

/// An old folder of five files: a text job with its data and a classic graph.
fn old_folder(name: &str) -> PathBuf {
    let old = scratch(name);
    for file in ["job.json", "train.txt", "sft.jsonl", "eval.jsonl"] {
        let sample = format!("job/{file}");
        put(&old, &sample, &sample_bytes(&sample));
    }
    let graph = sample_bytes("classic/Qwen_Beispielprojekt.json");
    put(&old, "graph.json", &graph);
    old
}

/// Every file under `folder`, by path with `/`, with its content.
fn files_of(folder: &Path) -> BTreeMap<String, Vec<u8>> {
    let mut files = BTreeMap::new();
    let mut open = vec![folder.to_path_buf()];
    while let Some(next) = open.pop() {
        for entry in fs::read_dir(&next).expect("folder") {
            let path = entry.expect("entry").path();
            if path.is_dir() {
                open.push(path);
            } else {
                let inside = path.strip_prefix(folder).expect("inside");
                let name = inside.to_string_lossy().replace('\\', "/");
                files.insert(name, fs::read(&path).expect("file"));
            }
        }
    }
    files
}

/// Checks that `new` holds a migration of `old` that stopped part way and is no project, that
/// no part file stays, that the old folder still holds `before`, and that a further attempt
/// comes to what a migration without a stop comes to.
fn assert_goes_on(old: &Path, new: &Path, before: &BTreeMap<String, Vec<u8>>) {
    assert_eq!(migration_state(new), Ok(MigrationState::Incomplete));
    assert!(!new.join("easylabs.toml").exists(), "no project yet");
    assert!(!new.join(REPORT_FILE).exists(), "no report yet");
    let parts = fs::read_dir(new.join(IMPORT_FOLDER).join("temp")).expect("temp");
    assert_eq!(parts.count(), 0, "no part file stays");
    assert_eq!(&files_of(old), before, "the old folder is untouched");
    let again = migrate(old, new, &options(), &limits()).expect("a further attempt");
    let whole = scratch("whole");
    let once = migrate(old, &whole, &options(), &limits()).expect("without a stop");
    assert_eq!(again.files, once.files);
    assert_eq!(again.written, once.written);
    assert_eq!(files_of(new), files_of(&whole));
    assert_eq!(migration_state(new), Ok(MigrationState::Complete));
    assert_eq!(&files_of(old), before, "the old folder is untouched");
}

/// Migrates `old` into `new` and stops at the call of `stage` with `files` files done.
fn stopped_at(old: &Path, new: &Path, stage: Stage, files: usize) -> LegacyError {
    let mut stopped = false;
    let mut watch = |progress: Progress| {
        assert!(!stopped, "nothing is told after a stop");
        stopped = progress.stage == stage && progress.files == files;
        if stopped {
            ControlFlow::Break(())
        } else {
            ControlFlow::Continue(())
        }
    };
    migrate_watched(old, new, &options(), &limits(), &mut watch).expect_err("stopped")
}

#[test]
fn a_migration_says_how_far_it_is() {
    let (old, new) = (old_folder("told-old"), scratch("told-new"));
    let mut told = Vec::new();
    let mut watch = |progress: Progress| {
        told.push(progress);
        ControlFlow::Continue(())
    };
    let migration =
        migrate_watched(&old, &new, &options(), &limits(), &mut watch).expect("migration");
    assert_eq!(migration.files.len(), 5);
    let of = |stage: Stage| -> Vec<(usize, Option<usize>)> {
        told.iter()
            .filter(|progress| progress.stage == stage)
            .map(|progress| (progress.files, progress.all_files))
            .collect()
    };
    let each: Vec<(usize, Option<usize>)> = (0..5).map(|done| (done, Some(5))).collect();
    assert_eq!(of(Stage::Copy), each);
    assert_eq!(of(Stage::Convert), each);
    assert_eq!(of(Stage::Finish), [(5, Some(5))]);
    let survey = of(Stage::Survey);
    assert!(survey.iter().all(|(_, all)| all.is_none()), "{survey:?}");
    assert!(survey.is_sorted(), "{survey:?}");
    let stages: Vec<Stage> = told.iter().map(|progress| progress.stage).collect();
    assert!(stages.is_sorted(), "one part after the other: {stages:?}");
    assert!(new.join(REPORT_FILE).is_file());
}

#[test]
fn a_survey_can_be_stopped() {
    let old = old_folder("survey-old");
    let mut calls = 0;
    let mut watch = |_: Progress| {
        calls += 1;
        if calls == 3 {
            ControlFlow::Break(())
        } else {
            ControlFlow::Continue(())
        }
    };
    let error = survey_watched(&old, &limits(), &mut watch).expect_err("stopped");
    assert_eq!(error, LegacyError::Cancelled);
    assert_eq!(error.code(), "EL-LEGACY-016");
    assert_eq!(calls, 3, "nothing is told after a stop");
}

#[test]
fn a_migration_stopped_while_it_looks_at_the_files_wrote_nothing() {
    let (old, new) = (old_folder("early-old"), scratch("early-new"));
    let error = stopped_at(&old, &new, Stage::Survey, 0);
    assert_eq!(error, LegacyError::Cancelled);
    assert_eq!(migration_state(&new), Ok(MigrationState::Absent));
    assert_eq!(files_of(&new), BTreeMap::new());
}

#[test]
fn a_migration_stopped_anywhere_leaves_a_half_folder_that_goes_on() {
    for (stage, files) in [
        (Stage::Copy, 0),
        (Stage::Copy, 3),
        (Stage::Convert, 0),
        (Stage::Convert, 4),
        (Stage::Finish, 5),
    ] {
        let (old, new) = (old_folder("stop-old"), scratch("stop-new"));
        let before = files_of(&old);
        let error = stopped_at(&old, &new, stage, files);
        assert_eq!(error, LegacyError::Cancelled, "{stage:?} {files}");
        assert_goes_on(&old, &new, &before);
    }
}

/// A drive that has room for `room` more files and answers `kind` after that.
fn drive_with_room_for(room: usize, kind: ErrorKind) -> FileSystem {
    let left = Cell::new(room);
    FileSystem {
        link: Box::new(move |from, to| match left.get().checked_sub(1) {
            Some(rest) => {
                left.set(rest);
                fs::hard_link(from, to)
            }
            None => Err(kind.into()),
        }),
        ..FileSystem::default()
    }
}

#[test]
fn a_full_drive_stops_the_migration_instead_of_failing_every_file() {
    // The project file, some or all of the five copies, and a new file.
    for (room, kind) in [
        (0, ErrorKind::StorageFull),
        (3, ErrorKind::StorageFull),
        (7, ErrorKind::QuotaExceeded),
    ] {
        let (old, new) = (old_folder("full-old"), scratch("full-new"));
        let before = files_of(&old);
        let mut last = None;
        let mut watch = |progress: Progress| {
            last = Some(progress);
            ControlFlow::Continue(())
        };
        let error = on_this_thread(drive_with_room_for(room, kind), || {
            migrate_watched(&old, &new, &options(), &limits(), &mut watch).expect_err("full")
        });
        assert!(
            matches!(error, LegacyError::DriveFull { .. }),
            "{room}: {error}"
        );
        assert_eq!(error.code(), "EL-LEGACY-017");
        let stage = last.map(|progress| progress.stage);
        let expected = match room {
            0 => Stage::Survey,
            3 => Stage::Copy,
            _ => Stage::Convert,
        };
        assert_eq!(stage, Some(expected), "it stops at once");
        assert_goes_on(&old, &new, &before);
    }
}

#[test]
fn an_old_project_is_told_from_any_other_folder() {
    let own = |folder: &Path| recognize(folder, &limits()).expect("recognized");
    let old = old_folder("recognized");
    let found = own(&old).expect("an old project");
    assert!(["job/job.json", "graph.json"].contains(&found.as_str()));
    let seen = survey(&old, &limits()).expect("survey");
    let paths: Vec<&str> = seen.own_files().map(|entry| entry.path.as_str()).collect();
    assert_eq!(paths, ["graph.json", "job/job.json"]);

    // Names and formats that other programs use as well show nothing.
    let other = scratch("other");
    put(&other, "config.json", br#"{"model_type": "llama"}"#);
    put(&other, "train.txt", b"some text");
    put(&other, "notes.md", b"some notes");
    put(&other, "data.jsonl", b"{\"a\": 1}\n");
    put(&other, "servers.json", br#"{"mcpServers": {}}"#);
    put(&other, "schema.json", br#"{"schema": "somebody-else-v1"}"#);
    assert_eq!(own(&other), None);
    assert_eq!(own(&scratch("empty")), None);
}

#[test]
fn a_new_folder_is_allowed_only_beside_the_old_one() {
    let base = scratch("apart");
    let old = base.join("old");
    put(&old, "a.json", b"{}");
    fs::create_dir_all(base.join("new")).expect("folder");
    put(&base, "letter.txt", b"mine");
    for new in [
        "new",
        "missing",
        "missing/deeper",
        "old-2",
        "old/../new",
        "letter.txt/new",
    ] {
        assert_eq!(check_apart(&old, &base.join(new)), Ok(()), "{new}");
    }
    for new in [
        "old",
        "old/inside",
        "old/in/side",
        "new/../old/inside",
        "old/a.json/new",
        "",
    ] {
        let error = check_apart(&old, &base.join(new)).expect_err(new);
        assert_eq!(error.code(), "EL-LEGACY-010", "{new}: {error}");
    }
    let left: Vec<String> = files_of(&old).into_keys().collect();
    assert_eq!(left, ["a.json"], "nothing is made");
    assert!(!base.join("missing").exists(), "nothing is made");
}

#[test]
fn a_new_folder_behind_a_link_into_the_old_one_is_refused() {
    let base = scratch("apart-link");
    let old = base.join("old");
    put(&old, "in/a.json", b"{}");
    common::folder_link(&base.join("link"), &old.join("in")).expect("a folder link");
    for new in ["link", "link/new"] {
        let error = check_apart(&old, &base.join(new)).expect_err(new);
        // In a session over SSH, Windows itself does not follow a link a plain user made
        // (ERROR_UNTRUSTED_MOUNT_POINT); then the folder behind it is not read either.
        let not_followed = cfg!(windows) && error.to_string().contains("(os error 448)");
        let expected = if not_followed {
            "EL-LEGACY-001"
        } else {
            "EL-LEGACY-010"
        };
        assert_eq!(error.code(), expected, "{new}: {error}");
    }
}

#[test]
fn the_plan_names_the_files_that_are_not_copied() {
    let old = scratch("plan-old");
    for (name, bytes) in [("a.txt", 40), ("b.txt", 80), ("c.txt", 50), ("d.txt", 10)] {
        put(&old, name, &vec![b'x'; bytes]);
    }
    let bounds = LegacyLimits {
        max_copy_bytes: 70,
        max_output_bytes: 60,
        ..limits()
    };
    let plan = survey(&old, &bounds).expect("survey").copy_plan(&bounds);
    assert_eq!((plan.files, plan.bytes), (2, 50));
    assert_eq!(plan.too_large, ["b.txt"]);
    assert_eq!(plan.past_total, ["c.txt"]);

    // The migration does what the plan says.
    let bounds = LegacyLimits {
        max_copy_bytes: 70,
        ..limits()
    };
    let survey = survey(&old, &bounds).expect("survey");
    let plan = survey.copy_plan(&bounds);
    let new = scratch("plan-new");
    let migration = migrate(&old, &new, &options(), &bounds).expect("migration");
    let copied = migration
        .files
        .iter()
        .filter(|file| file.copied_to.is_some());
    assert_eq!(copied.count(), plan.files);
    let stays: Vec<&str> = migration
        .files
        .iter()
        .filter(|file| file.not_copied.is_some())
        .map(|file| file.path.as_str())
        .collect();
    assert_eq!(stays, plan.too_large);
}
