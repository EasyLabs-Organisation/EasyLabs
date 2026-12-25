//! Writing while another program holds a file for a moment, as a virus scanner does on
//! Windows right after a file was closed.
//!
//! The other program is played by a second handle that does not share the right to delete
//! or rename the file. Windows refuses to replace or rename a file while such a handle is
//! open, with "access denied" (os error 5) or a sharing violation (os error 32).

#![cfg(windows)]

mod common;

use common::scratch_folder;
use easylabs_ir::{
    RetryLimits, WriteError, WriteOptions, WriteStage, create_temporary_file,
    publish_temporary_file, write_atomic, write_atomic_retrying,
};
use std::{
    fs::{self, File, OpenOptions},
    io::{ErrorKind, Write},
    os::windows::fs::OpenOptionsExt,
    path::{Path, PathBuf},
    sync::mpsc,
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

const REPLACE: WriteOptions = WriteOptions { overwrite: true };

/// `FILE_SHARE_READ` alone: others may read the file, but not write, rename or delete it.
const FILE_SHARE_READ: u32 = 0x1;

/// `FILE_SHARE_WRITE`: others may write the file.
const FILE_SHARE_WRITE: u32 = 0x2;

/// Opens `path` the way a scanner does that does not share the right to delete it.
fn hold(path: &Path) -> File {
    OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ)
        .open(path)
        .unwrap()
}

/// Holds `path` from another thread for `duration`, and returns once the handle is open.
fn hold_for(path: &Path, duration: Duration) -> JoinHandle<()> {
    let (opened, wait) = mpsc::channel();
    let path: PathBuf = path.to_owned();
    let holder = thread::spawn(move || {
        let handle = hold(&path);
        opened.send(()).unwrap();
        thread::sleep(duration);
        drop(handle);
    });
    wait.recv().unwrap();
    holder
}

#[test]
fn a_file_held_for_a_moment_is_still_replaced() {
    let folder = scratch_folder("held-moment");
    let target = folder.join("my.block.json");
    fs::write(&target, b"old").unwrap();
    let holder = hold_for(&target, Duration::from_millis(300));
    let written = write_atomic(&target, b"new", REPLACE);
    holder.join().unwrap();
    written.unwrap();
    assert_eq!(fs::read(&target).unwrap(), b"new");
    fs::remove_dir_all(&folder).unwrap();
}

fn names(folder: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

#[test]
fn without_retrying_a_held_file_is_refused_and_stays_as_it_was() {
    let folder = scratch_folder("held-no-retry");
    let target = folder.join("my.block.json");
    fs::write(&target, b"old").unwrap();
    let holder = hold(&target);
    let error = write_atomic_retrying(&target, b"new", REPLACE, &RetryLimits::NONE).unwrap_err();
    drop(holder);
    let WriteError::Io {
        operation,
        kind,
        os_code,
        stage,
        attempts,
        ..
    } = &error
    else {
        panic!("{error:?}");
    };
    assert_eq!(*operation, "renaming the temporary file");
    // ERROR_ACCESS_DENIED or ERROR_SHARING_VIOLATION, depending on the version of Windows.
    assert!(matches!(os_code, Some(5 | 32)), "{error:?}");
    assert_ne!(*kind, ErrorKind::Other, "{error:?}");
    assert_eq!(*stage, WriteStage::TargetUnchanged);
    assert_eq!(error.stage(), WriteStage::TargetUnchanged);
    assert_eq!(*attempts, 1);
    assert_eq!(error.code(), "EL-IR-223");
    assert_eq!(fs::read(&target).unwrap(), b"old");
    assert_eq!(names(&folder), ["my.block.json"]);
    fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn with_retrying_a_file_held_for_a_moment_is_replaced() {
    let folder = scratch_folder("held-retry");
    let target = folder.join("my.block.json");
    fs::write(&target, b"old").unwrap();
    let limits = RetryLimits {
        total: Duration::from_secs(10),
        first_pause: Duration::from_millis(5),
        longest_pause: Duration::from_millis(50),
    };
    let holder = hold_for(&target, Duration::from_millis(300));
    let written = write_atomic_retrying(&target, b"new", REPLACE, &limits);
    holder.join().unwrap();
    written.unwrap();
    assert_eq!(fs::read(&target).unwrap(), b"new");
    assert_eq!(names(&folder), ["my.block.json"]);
    fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn a_file_held_for_good_is_reported_after_the_retry_time_and_stays_as_it_was() {
    let folder = scratch_folder("held-for-good");
    let target = folder.join("my.block.json");
    fs::write(&target, b"old").unwrap();
    let limits = RetryLimits {
        total: Duration::from_millis(400),
        first_pause: Duration::from_millis(5),
        longest_pause: Duration::from_millis(50),
    };
    let holder = hold(&target);
    let started = Instant::now();
    let error = write_atomic_retrying(&target, b"new", REPLACE, &limits).unwrap_err();
    let took = started.elapsed();
    drop(holder);
    let WriteError::Io {
        os_code,
        stage,
        attempts,
        ..
    } = &error
    else {
        panic!("{error:?}");
    };
    assert!(matches!(os_code, Some(5 | 32)), "{error:?}");
    assert_eq!(*stage, WriteStage::TargetUnchanged);
    assert!(*attempts > 1, "{error:?}");
    assert!(took >= limits.total, "{took:?}");
    let message = error.to_string();
    assert!(
        message.contains(&format!("({attempts} tries)")),
        "{message}"
    );
    assert_eq!(fs::read(&target).unwrap(), b"old");
    assert_eq!(names(&folder), ["my.block.json"]);
    fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn a_held_temporary_file_still_gets_its_name_and_loses_its_temporary_name() {
    let folder = scratch_folder("held-temporary");
    let target = folder.join("train.txt");
    let (temporary, mut file) = create_temporary_file(&target).unwrap();
    file.write_all(b"line\n").unwrap();
    file.sync_all().unwrap();
    drop(file);
    let holder = hold_for(&temporary, Duration::from_millis(300));
    let published = publish_temporary_file(&temporary, &target);
    holder.join().unwrap();
    published.unwrap();
    assert_eq!(fs::read(&target).unwrap(), b"line\n");
    assert_eq!(names(&folder), ["train.txt"]);
    fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn without_retrying_a_held_temporary_name_is_left_behind() {
    use easylabs_ir::publish_temporary_file_retrying;
    let folder = scratch_folder("held-temporary-no-retry");
    let target = folder.join("train.txt");
    let (temporary, mut file) = create_temporary_file(&target).unwrap();
    file.write_all(b"line\n").unwrap();
    drop(file);
    // A scanner that lets others read and write the file, but not delete it: the file can
    // be flushed and linked, only its temporary name cannot go.
    let holder = OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
        .open(&temporary)
        .unwrap();
    // The hard link is made while the temporary file is held; only its removal waits.
    let written = publish_temporary_file_retrying(&temporary, &target, &RetryLimits::NONE).unwrap();
    drop(holder);
    assert_eq!(fs::read(&target).unwrap(), b"line\n");
    assert!(temporary.exists(), "{:?}", names(&folder));
    let left = written.left_over.expect("the temporary name is reported");
    assert!(matches!(left.os_code, Some(5 | 32)), "{left:?}");
    fs::remove_file(&temporary).unwrap();
    fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn without_retrying_a_temporary_file_that_cannot_be_flushed_is_not_published() {
    use easylabs_ir::publish_temporary_file_retrying;
    let folder = scratch_folder("held-unflushable");
    let target = folder.join("train.txt");
    let (temporary, mut file) = create_temporary_file(&target).unwrap();
    file.write_all(b"line\n").unwrap();
    drop(file);
    // A scanner that lets others only read: nobody can open the file to flush it, so it
    // does not get its name before its content is known to be on the disk.
    let holder = hold(&temporary);
    let error =
        publish_temporary_file_retrying(&temporary, &target, &RetryLimits::NONE).unwrap_err();
    drop(holder);
    let WriteError::Io {
        operation,
        os_code,
        stage,
        ..
    } = &error
    else {
        panic!("{error:?}");
    };
    assert_eq!(*operation, "flushing the temporary file", "{error:?}");
    assert!(matches!(os_code, Some(5 | 32)), "{error:?}");
    assert_eq!(*stage, WriteStage::NothingWritten);
    assert!(!target.exists());
    // The temporary file is left to the caller, whole, and can be published afterwards.
    assert_eq!(fs::read(&temporary).unwrap(), b"line\n");
    publish_temporary_file_retrying(&temporary, &target, &RetryLimits::NONE).unwrap();
    assert_eq!(names(&folder), ["train.txt"]);
    fs::remove_dir_all(&folder).unwrap();
}
