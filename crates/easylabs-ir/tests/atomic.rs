//! Writing a file in one step.

mod common;

use common::scratch_folder;
use easylabs_ir::{
    AnnouncedError, TEMPORARY_SUFFIX, WriteError, WriteOptions, create_temporary_file,
    create_temporary_file_announced, publish_temporary_file, write_atomic,
};
use std::{fs, io::Write};

const KEEP: WriteOptions = WriteOptions { overwrite: false };
const REPLACE: WriteOptions = WriteOptions { overwrite: true };

fn names(folder: &std::path::Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

#[test]
fn a_new_file_is_written_and_nothing_else_is_left_behind() {
    let folder = scratch_folder("atomic-new");
    let target = folder.join("recipe.json");
    write_atomic(&target, b"{}\n", KEEP).unwrap();
    assert_eq!(fs::read(&target).unwrap(), b"{}\n");
    assert_eq!(names(&folder), ["recipe.json"]);
    fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn an_existing_file_is_not_replaced_without_the_switch() {
    let folder = scratch_folder("atomic-keep");
    let target = folder.join("recipe.json");
    fs::write(&target, b"first").unwrap();
    let error = write_atomic(&target, b"second", KEEP).unwrap_err();
    assert!(matches!(error, WriteError::Exists { .. }), "{error:?}");
    assert_eq!(error.code(), "EL-IR-221");
    assert!(error.to_string().contains("recipe.json"), "{error}");
    assert_eq!(fs::read(&target).unwrap(), b"first");
    assert_eq!(names(&folder), ["recipe.json"]);
    fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn an_existing_file_is_replaced_with_the_switch() {
    let folder = scratch_folder("atomic-replace");
    let target = folder.join("recipe.json");
    fs::write(&target, b"first, and longer than the second").unwrap();
    write_atomic(&target, b"second", REPLACE).unwrap();
    assert_eq!(fs::read(&target).unwrap(), b"second");
    assert_eq!(names(&folder), ["recipe.json"]);
    fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn an_existing_folder_is_never_replaced() {
    let folder = scratch_folder("atomic-folder");
    let target = folder.join("runs");
    fs::create_dir(&target).unwrap();
    for options in [KEEP, REPLACE] {
        let error = write_atomic(&target, b"data", options).unwrap_err();
        assert!(matches!(error, WriteError::Exists { .. }), "{error:?}");
        assert!(target.is_dir());
    }
    assert_eq!(names(&folder), ["runs"]);
    fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn a_missing_folder_is_an_error_and_is_not_created() {
    let folder = scratch_folder("atomic-missing");
    let target = folder.join("absent").join("recipe.json");
    let error = write_atomic(&target, b"data", KEEP).unwrap_err();
    assert!(matches!(error, WriteError::Io { .. }), "{error:?}");
    assert_eq!(error.code(), "EL-IR-223");
    assert!(!folder.join("absent").exists());
    fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn a_path_without_a_file_name_is_refused() {
    let folder = scratch_folder("atomic-name");
    let error = write_atomic(&folder.join(".."), b"data", REPLACE).unwrap_err();
    assert!(matches!(error, WriteError::NoFileName { .. }), "{error:?}");
    assert_eq!(error.code(), "EL-IR-222");
    fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn leftovers_of_interrupted_writes_do_not_stand_in_the_way() {
    let folder = scratch_folder("atomic-leftover");
    let target = folder.join("events.jsonl");
    let leftover = |number: u32| {
        folder.join(format!(
            ".events.jsonl.{}.{number}{TEMPORARY_SUFFIX}",
            std::process::id()
        ))
    };
    for number in 0..40 {
        fs::write(leftover(number), b"half a li").unwrap();
    }
    write_atomic(&target, b"whole\n", KEEP).unwrap();
    assert_eq!(fs::read(&target).unwrap(), b"whole\n");
    for number in 0..40 {
        assert_eq!(fs::read(leftover(number)).unwrap(), b"half a li");
    }
    assert_eq!(names(&folder).len(), 41);
    fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn many_writers_of_one_new_file_leave_exactly_one_whole_file() {
    let folder = scratch_folder("atomic-race");
    let target = folder.join("lock.toml");
    let writers: Vec<_> = (0..8_u8)
        .map(|writer| {
            let target = target.clone();
            std::thread::spawn(move || write_atomic(&target, &[b'a' + writer; 4096], KEEP))
        })
        .collect();
    let results: Vec<_> = writers
        .into_iter()
        .map(|writer| writer.join().unwrap())
        .collect();
    assert_eq!(results.iter().filter(|result| result.is_ok()).count(), 1);
    for result in &results {
        if let Err(error) = result {
            assert!(matches!(error, WriteError::Exists { .. }), "{error:?}");
        }
    }
    let content = fs::read(&target).unwrap();
    assert_eq!(content.len(), 4096);
    assert!(content.iter().all(|byte| *byte == content[0]));
    assert_eq!(names(&folder), ["lock.toml"]);
    fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn a_large_new_file_goes_through_a_temporary_file_and_keeps_only_its_name() {
    let folder = scratch_folder("atomic-temporary");
    let target = folder.join("train.txt");
    let (temporary, mut file) = create_temporary_file(&target).unwrap();
    let name = temporary
        .file_name()
        .unwrap()
        .to_string_lossy()
        .into_owned();
    assert!(name.starts_with(".train.txt."), "{name}");
    assert!(name.ends_with(TEMPORARY_SUFFIX), "{name}");
    assert_eq!(temporary.parent(), target.parent());
    file.write_all(b"line\n").unwrap();
    file.sync_all().unwrap();
    drop(file);
    assert!(!target.exists());
    publish_temporary_file(&temporary, &target).unwrap();
    assert_eq!(fs::read(&target).unwrap(), b"line\n");
    assert_eq!(names(&folder), ["train.txt"]);
    fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn a_temporary_file_never_replaces_a_taken_name() {
    let folder = scratch_folder("atomic-temporary-keep");
    let target = folder.join("train.txt");
    fs::write(&target, b"first").unwrap();
    let (temporary, mut file) = create_temporary_file(&target).unwrap();
    file.write_all(b"second").unwrap();
    drop(file);
    let error = publish_temporary_file(&temporary, &target).unwrap_err();
    assert!(matches!(error, WriteError::Exists { .. }), "{error:?}");
    assert_eq!(error.code(), "EL-IR-221");
    assert_eq!(fs::read(&target).unwrap(), b"first");
    // The temporary file is left to the caller.
    assert_eq!(fs::read(&temporary).unwrap(), b"second");
    fs::remove_file(&temporary).unwrap();
    assert_eq!(names(&folder), ["train.txt"]);
    fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn a_temporary_file_needs_a_file_name_and_an_existing_folder() {
    let folder = scratch_folder("atomic-temporary-missing");
    let error = create_temporary_file(&folder.join("..")).unwrap_err();
    assert!(matches!(error, WriteError::NoFileName { .. }), "{error:?}");
    assert_eq!(error.code(), "EL-IR-222");
    let error = create_temporary_file(&folder.join("absent").join("train.txt")).unwrap_err();
    assert!(matches!(error, WriteError::Io { .. }), "{error:?}");
    assert_eq!(error.code(), "EL-IR-223");
    assert!(!folder.join("absent").exists());
    fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn an_announced_temporary_file_is_named_before_it_exists() {
    let folder = scratch_folder("atomic-temporary-announced");
    let target = folder.join("train.txt");
    // Every name the write tries is announced while nothing has it; a taken one is passed
    // over for the next.
    let mut announced = Vec::new();
    let mut taken = None;
    let (temporary, file) = create_temporary_file_announced(&target, |name| {
        assert!(
            !name.exists(),
            "{} exists before it is announced",
            name.display()
        );
        announced.push(name.to_path_buf());
        if taken.is_none() {
            fs::write(name, b"someone else").unwrap();
            taken = Some(name.to_path_buf());
        }
        Ok::<(), ()>(())
    })
    .unwrap();
    drop(file);
    assert_eq!(announced.len(), 2, "{announced:?}");
    assert_eq!(announced.last(), Some(&temporary));
    let taken = taken.unwrap();
    assert_ne!(taken, temporary);
    assert_eq!(fs::read(&taken).unwrap(), b"someone else");
    assert_eq!(fs::read(&temporary).unwrap(), b"");
    // A name the caller refuses is never created, and the call ends with its error.
    let refused = create_temporary_file_announced(&folder.join("valid.txt"), |_| Err("no"));
    assert!(
        matches!(refused, Err(AnnouncedError::Announce("no"))),
        "{refused:?}"
    );
    let other = create_temporary_file_announced(&folder.join(".."), |_| Ok::<(), ()>(()));
    assert!(
        matches!(
            other,
            Err(AnnouncedError::Write(WriteError::NoFileName { .. }))
        ),
        "{other:?}"
    );
    let mut left = names(&folder);
    left.sort();
    let mut expected = vec![
        taken.file_name().unwrap().to_string_lossy().into_owned(),
        temporary
            .file_name()
            .unwrap()
            .to_string_lossy()
            .into_owned(),
    ];
    expected.sort();
    assert_eq!(left, expected);
    fs::remove_dir_all(&folder).unwrap();
}

/// Opens `path` the way a virus scanner or an indexer may: others may read it, but nobody
/// may delete or replace it while it is open (only `FILE_SHARE_READ`).
#[cfg(windows)]
fn hold_open(path: &std::path::Path) -> fs::File {
    use std::os::windows::fs::OpenOptionsExt;
    const FILE_SHARE_READ: u32 = 0x1;
    fs::OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ)
        .open(path)
        .unwrap()
}

#[cfg(windows)]
#[test]
fn a_file_another_program_holds_open_for_a_moment_is_still_replaced() {
    let folder = scratch_folder("atomic-held-for-a-moment");
    let target = folder.join("source.rhai");
    write_atomic(&target, b"first", KEEP).unwrap();
    let held = hold_open(&target);
    let release = std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(100));
        drop(held);
    });
    let written = write_atomic(&target, b"second", REPLACE);
    release.join().unwrap();
    written.expect("the file is replaced once the other program lets it go");
    assert_eq!(fs::read(&target).unwrap(), b"second");
    assert_eq!(names(&folder), ["source.rhai"]);
    fs::remove_dir_all(&folder).unwrap();
}

#[cfg(windows)]
#[test]
fn a_file_another_program_keeps_open_is_not_replaced_and_nothing_is_left_behind() {
    let folder = scratch_folder("atomic-held-all-the-time");
    let target = folder.join("source.rhai");
    write_atomic(&target, b"first", KEEP).unwrap();
    let held = hold_open(&target);
    let error = write_atomic(&target, b"second", REPLACE).unwrap_err();
    drop(held);
    assert!(matches!(error, WriteError::Io { .. }), "{error:?}");
    assert_eq!(error.code(), "EL-IR-223");
    assert_eq!(fs::read(&target).unwrap(), b"first");
    assert_eq!(names(&folder), ["source.rhai"]);
    fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn a_failed_write_says_how_far_it_had_come() {
    use easylabs_ir::WriteStage;
    let folder = scratch_folder("atomic-stage");
    let missing = folder.join("absent").join("recipe.json");
    let error = write_atomic(&missing, b"data", KEEP).unwrap_err();
    assert_eq!(error.stage(), WriteStage::NothingWritten, "{error:?}");
    let WriteError::Io { kind, attempts, .. } = &error else {
        panic!("{error:?}");
    };
    assert_eq!(*kind, std::io::ErrorKind::NotFound);
    // A missing folder does not pass by waiting, so it is tried once.
    assert_eq!(*attempts, 1);

    let runs = folder.join("runs");
    fs::create_dir(&runs).unwrap();
    let error = write_atomic(&runs, b"data", REPLACE).unwrap_err();
    assert_eq!(error.stage(), WriteStage::NothingWritten, "{error:?}");

    let target = folder.join("recipe.json");
    fs::write(&target, b"first").unwrap();
    let error = write_atomic(&target, b"second", KEEP).unwrap_err();
    assert!(matches!(error, WriteError::Exists { .. }), "{error:?}");
    assert_eq!(error.stage(), WriteStage::TargetUnchanged);
    assert_eq!(fs::read(&target).unwrap(), b"first");

    let error = write_atomic(&folder.join(".."), b"data", KEEP).unwrap_err();
    assert_eq!(error.stage(), WriteStage::NothingWritten);
    fs::remove_dir_all(&folder).unwrap();
}
