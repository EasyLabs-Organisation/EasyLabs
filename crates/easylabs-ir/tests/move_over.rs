//! A file whose content is on the disk already takes the name of another one in one step, and
//! nothing of it is written on the way: a program that runs can be given back its name.

mod common;

use common::Scratch;
use easylabs_ir::{RetryLimits, fingerprint, link_verified, move_over, verify_file};
use std::{fs, path::Path};

fn text(path: &Path) -> String {
    fs::read_to_string(path).unwrap()
}

#[test]
fn a_file_takes_the_name_of_another_one_and_loses_its_own() {
    let scratch = Scratch::new("move-over");
    let (from, to) = (scratch.join("new.exe"), scratch.join("program.exe"));
    fs::write(&from, b"new").unwrap();
    fs::write(&to, b"old").unwrap();
    move_over(&from, &to, &RetryLimits::NONE).unwrap();
    assert_eq!(text(&to), "new");
    assert!(!from.exists());
    // A name nothing has is taken the same way.
    let free = scratch.join("free.exe");
    move_over(&to, &free, &RetryLimits::NONE).unwrap();
    assert_eq!(text(&free), "new");
    assert!(!to.exists());
}

#[test]
fn a_second_name_moved_over_the_first_leaves_the_file_once() {
    let scratch = Scratch::new("move-over-itself");
    let (first, second) = (scratch.join("program.exe"), scratch.join("old.exe"));
    fs::write(&first, b"one file").unwrap();
    fs::hard_link(&first, &second).unwrap();
    move_over(&second, &first, &RetryLimits::NONE).unwrap();
    assert_eq!(text(&first), "one file");
    assert!(!second.exists());
}

#[test]
fn what_cannot_be_moved_stays_where_it_is() {
    let scratch = Scratch::new("move-over-refused");
    let (from, to) = (scratch.join("new.exe"), scratch.join("program.exe"));
    fs::write(&to, b"old").unwrap();
    // Nothing has the name that is to be moved.
    assert!(move_over(&from, &to, &RetryLimits::NONE).is_err());
    assert_eq!(text(&to), "old");
    // A folder is never replaced.
    fs::write(&from, b"new").unwrap();
    let folder = scratch.join("folder");
    fs::create_dir(&folder).unwrap();
    let error = move_over(&from, &folder, &RetryLimits::NONE).unwrap_err();
    assert_eq!(error.code(), "EL-IR-221", "{error}");
    assert_eq!(text(&from), "new");
    assert!(folder.is_dir());
}

/// The old program of an update gets its name back while it runs, and the new one keeps a
/// second name: the way of `link_verified` and `move_over`, there and back.
#[test]
fn a_file_is_replaced_and_put_back_without_a_copy() {
    let scratch = Scratch::new("there-and-back");
    let (program, old, new) = (
        scratch.join("program.exe"),
        scratch.join("old.exe"),
        scratch.join("new.exe"),
    );
    fs::write(&program, b"old").unwrap();
    fs::write(&new, b"new").unwrap();
    let checked = verify_file(&program, &fingerprint(b"old"), Some(3), 3).unwrap();
    link_verified(&checked, &old).unwrap();
    drop(checked);
    move_over(&new, &program, &RetryLimits::NONE).unwrap();
    assert_eq!(
        (text(&program), text(&old)),
        ("new".to_owned(), "old".to_owned())
    );
    // Back, with a second name for the file that has the first one now.
    let checked = verify_file(&program, &fingerprint(b"new"), Some(3), 3).unwrap();
    link_verified(&checked, &new).unwrap();
    drop(checked);
    move_over(&old, &program, &RetryLimits::NONE).unwrap();
    assert_eq!(
        (text(&program), text(&new)),
        ("old".to_owned(), "new".to_owned())
    );
    assert!(!old.exists());
}

/// Windows lets nobody write to the file of a program that runs. A handle that shares reading
/// and removing, but not writing, stands for it here.
#[cfg(windows)]
#[test]
fn a_file_nobody_may_write_to_is_moved_all_the_same() {
    use easylabs_ir::{WriteOptions, rename_file};
    use std::{fs::OpenOptions, os::windows::fs::OpenOptionsExt};
    let scratch = Scratch::new("move-over-running");
    let (from, to) = (scratch.join("old.exe"), scratch.join("program.exe"));
    fs::write(&from, b"old").unwrap();
    fs::write(&to, b"new").unwrap();
    let runs = OpenOptions::new()
        .read(true)
        .share_mode(0x1 | 0x4)
        .open(&from)
        .unwrap();
    let replace = WriteOptions { overwrite: true };
    assert!(rename_file(&from, &to, replace, &RetryLimits::NONE).is_err());
    move_over(&from, &to, &RetryLimits::NONE).unwrap();
    drop(runs);
    assert_eq!(text(&to), "old");
}

#[cfg(feature = "faults")]
mod with_faults {
    use super::*;
    use easylabs_ir::faults::{FileSystem, on_this_thread};
    use std::io::{Error, ErrorKind};

    #[test]
    fn nothing_is_flushed_on_the_way() {
        let scratch = Scratch::new("move-over-unflushed");
        let (from, to) = (scratch.join("new.exe"), scratch.join("program.exe"));
        fs::write(&from, b"new").unwrap();
        fs::write(&to, b"old").unwrap();
        let no_flush = FileSystem {
            sync_file: Box::new(|_| Err(Error::from(ErrorKind::PermissionDenied))),
            ..FileSystem::default()
        };
        on_this_thread(no_flush, || move_over(&from, &to, &RetryLimits::NONE)).unwrap();
        assert_eq!(text(&to), "new");
    }

    #[test]
    fn a_drive_without_second_names_gets_no_copy_either() {
        let scratch = Scratch::new("no-second-names");
        let (program, old) = (scratch.join("program.exe"), scratch.join("old.exe"));
        fs::write(&program, b"old").unwrap();
        let checked = verify_file(&program, &fingerprint(b"old"), Some(3), 3).unwrap();
        let error = on_this_thread(FileSystem::without_hard_links(), || {
            link_verified(&checked, &old)
        })
        .unwrap_err();
        assert_eq!(error.code(), "EL-IR-223", "{error}");
        assert!(!old.exists(), "a copy was made");
    }
}
