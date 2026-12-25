//! A step that is tried again acts only on what the write made: a file another program puts
//! under a name while the write waits to try a step again is never removed, moved or named.
//!
//! Each test holds up one step once, the way a virus scanner does on Windows, and lets
//! another program save a file of its own in that moment; every later try is real.

#![cfg(feature = "faults")]

mod common;

use common::Scratch;
use easylabs_ir::{
    RetryLimits, WriteOptions,
    faults::{self, FileSystem},
    rename_file, write_atomic_retrying,
};
use std::{cell::Cell, fs, io, path::Path, rc::Rc};

const KEEP: WriteOptions = WriteOptions { overwrite: false };

/// A sharing violation: what Windows answers while a scanner holds a file, and what the
/// write path tries again.
fn held() -> io::Error {
    io::Error::from_raw_os_error(32)
}

/// Another program replaces `path` with a file of its own, the way every safe save does:
/// a file next to it, renamed over it.
fn another_program_saves(path: &Path, content: &[u8]) {
    let theirs = path.with_extension("theirs-part");
    fs::write(&theirs, content).unwrap();
    fs::rename(&theirs, path).unwrap();
}

/// What `path` holds now, as text, or `None`.
fn held_by(path: &Path) -> Option<String> {
    fs::read(path)
        .ok()
        .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
}

#[test]
fn a_file_saved_under_the_old_name_while_its_removal_waits_is_kept() {
    let scratch = Scratch::new("retry-old-name");
    let from = scratch.join("progress.json");
    let to = scratch.join("progress.damaged-1.json");
    fs::write(&from, b"the file being moved").unwrap();
    let first = Rc::new(Cell::new(true));
    let file_system = FileSystem {
        remove: Box::new({
            let (first, from) = (Rc::clone(&first), from.clone());
            move |path| {
                if path == from && first.replace(false) {
                    another_program_saves(&from, b"a new file of another program");
                    return Err(held());
                }
                fs::remove_file(path)
            }
        }),
        ..FileSystem::default()
    };
    let result = faults::on_this_thread(file_system, || {
        rename_file(&from, &to, KEEP, &RetryLimits::default())
    });
    assert_eq!(
        held_by(&from).as_deref(),
        Some("a new file of another program"),
        "the file another program saved under the old name was removed; the move answered \
         {result:?}"
    );
    assert_eq!(held_by(&to).as_deref(), Some("the file being moved"));
    result.unwrap();
}

#[test]
fn a_file_saved_under_the_old_name_while_the_link_waits_is_not_moved() {
    let scratch = Scratch::new("retry-link");
    let from = scratch.join("settings.json");
    let to = scratch.join("settings.damaged-1.json");
    fs::write(&from, b"the file being moved").unwrap();
    let first = Rc::new(Cell::new(true));
    let file_system = FileSystem {
        link: Box::new({
            let (first, from) = (Rc::clone(&first), from.clone());
            move |source, target| {
                if first.replace(false) {
                    another_program_saves(&from, b"new settings of another program");
                    return Err(io::Error::from_raw_os_error(5));
                }
                fs::hard_link(source, target)
            }
        }),
        ..FileSystem::default()
    };
    let result = faults::on_this_thread(file_system, || {
        rename_file(&from, &to, KEEP, &RetryLimits::default())
    });
    assert_eq!(
        held_by(&from).as_deref(),
        Some("new settings of another program"),
        "the file another program saved under the old name was moved away; the move \
         answered {result:?}"
    );
    assert_ne!(
        held_by(&to).as_deref(),
        Some("new settings of another program"),
        "the file of another program got the new name"
    );
    assert!(result.is_err(), "{result:?}");
}

#[test]
fn a_file_saved_under_the_target_while_the_claim_is_removed_is_kept() {
    let scratch = Scratch::new("retry-claim");
    let target = scratch.join("recipe.json");
    let first = Rc::new(Cell::new(true));
    // Without hard links and without a rename that refuses a taken name, the name is
    // claimed with an empty file first; the rename onto it is refused, so the claim is to go
    // again, and removing it is held up once.
    let file_system = FileSystem {
        rename: Box::new(|_, _| Err(io::Error::from_raw_os_error(1224))),
        remove: Box::new({
            let (first, target) = (Rc::clone(&first), target.clone());
            move |path| {
                if path == target && first.replace(false) {
                    another_program_saves(&target, b"a recipe of another program");
                    return Err(held());
                }
                fs::remove_file(path)
            }
        }),
        ..FileSystem::claiming_names()
    };
    let result = faults::on_this_thread(file_system, || {
        write_atomic_retrying(&target, b"ours", KEEP, &RetryLimits::default())
    });
    assert_eq!(
        held_by(&target).as_deref(),
        Some("a recipe of another program"),
        "the file another program saved under the target name was removed; the write \
         answered {result:?}"
    );
    let error = result.unwrap_err();
    assert_ne!(
        error.stage(),
        easylabs_ir::WriteStage::EmptyTarget,
        "{error:?}"
    );
}
