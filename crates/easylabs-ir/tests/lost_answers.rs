//! What servers of network drives answer although a step took effect, or although another
//! step would do: the write goes by what the names hold.

#![cfg(feature = "faults")]

mod common;

use common::Scratch;
use easylabs_ir::{
    RetryLimits, WriteOptions, WriteStage,
    faults::{FileSystem, on_this_thread},
    rename_file, write_atomic,
};
use std::{fs, io, path::Path};

const KEEP: WriteOptions = WriteOptions { overwrite: false };
const REPLACE: WriteOptions = WriteOptions { overwrite: true };

fn names(folder: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

/// The answer to a link got lost, and the client asked a second time by itself: the name is
/// taken by the very file.
#[test]
fn a_link_made_twice_is_made_and_not_taken() {
    let scratch = Scratch::new("lost-link-twice");
    let target = scratch.join("recipe.json");
    let twice = || FileSystem {
        link: Box::new(|from, to| {
            fs::hard_link(from, to)?;
            fs::hard_link(from, to)
        }),
        ..FileSystem::default()
    };
    let written = on_this_thread(twice(), || write_atomic(&target, b"ours", KEEP)).unwrap();
    assert_eq!(written.left_over, None);
    assert_eq!(fs::read(&target).unwrap(), b"ours");
    assert_eq!(names(&scratch.0), ["recipe.json"]);
    // A name another program has is taken all the same.
    let error = on_this_thread(twice(), || write_atomic(&target, b"second", KEEP)).unwrap_err();
    assert_eq!(error.code(), "EL-IR-221", "{error}");
    assert_eq!(fs::read(&target).unwrap(), b"ours");
}

/// The same for a rename: the second time the old name is gone.
#[test]
fn a_rename_made_twice_is_made_and_not_missing() {
    let scratch = Scratch::new("lost-rename-twice");
    let target = scratch.join("recipe.json");
    fs::write(&target, b"old").unwrap();
    let twice = || FileSystem {
        rename: Box::new(|from, to| {
            fs::rename(from, to)?;
            fs::rename(from, to)
        }),
        ..FileSystem::default()
    };
    on_this_thread(twice(), || write_atomic(&target, b"new", REPLACE)).unwrap();
    assert_eq!(fs::read(&target).unwrap(), b"new");
    let from = scratch.join("moved.json");
    fs::write(&from, b"moved").unwrap();
    on_this_thread(twice(), || {
        rename_file(&from, &target, REPLACE, &RetryLimits::NONE)
    })
    .unwrap();
    assert_eq!(fs::read(&target).unwrap(), b"moved");
    assert_eq!(names(&scratch.0), ["recipe.json"]);
}

/// The rename took effect, the answer got lost, and another program replaced the target at
/// once: nobody can say what happened, and the error must not say that nothing did.
#[test]
fn a_target_replaced_after_a_lost_answer_is_not_reported_as_unchanged() {
    let scratch = Scratch::new("lost-then-replaced");
    let target = scratch.join("settings.json");
    fs::write(&target, b"old").unwrap();
    let theirs = scratch.join("theirs");
    let file_system = FileSystem {
        rename: Box::new(move |from, to| {
            fs::rename(from, to)?;
            fs::write(&theirs, b"theirs")?;
            fs::rename(&theirs, to)?;
            Err(io::Error::other("the answer was lost"))
        }),
        ..FileSystem::default()
    };
    let error = on_this_thread(file_system, || write_atomic(&target, b"new", REPLACE)).unwrap_err();
    assert_eq!(error.stage(), WriteStage::Unclear, "{error}");
    assert!(error.left_over().is_none(), "{error}");
    assert_eq!(fs::read(&target).unwrap(), b"theirs");
}

/// A server that answers "access denied" to every hard link: a new file gets its name by the
/// rename that refuses a taken one.
#[cfg(windows)]
#[test]
fn where_every_link_is_denied_a_new_file_is_renamed_and_nothing_replaced() {
    let scratch = Scratch::new("denied-links");
    let target = scratch.join("recipe.json");
    let denied = || FileSystem {
        link: Box::new(|_, _| Err(io::Error::from_raw_os_error(5))),
        ..FileSystem::default()
    };
    let write = |bytes: &[u8]| {
        on_this_thread(denied(), || {
            easylabs_ir::write_atomic_retrying(&target, bytes, KEEP, &RetryLimits::NONE)
        })
    };
    write(b"ours").unwrap();
    assert_eq!(fs::read(&target).unwrap(), b"ours");
    assert_eq!(write(b"second").unwrap_err().code(), "EL-IR-221");
    // Also a name another program takes with the link.
    let late = scratch.join("late.json");
    let file_system = FileSystem {
        link: Box::new(|_, to| {
            fs::write(to, b"theirs")?;
            Err(io::Error::from_raw_os_error(5))
        }),
        ..FileSystem::default()
    };
    let error = on_this_thread(file_system, || {
        easylabs_ir::write_atomic_retrying(&late, b"ours", KEEP, &RetryLimits::NONE)
    })
    .unwrap_err();
    assert_eq!(error.code(), "EL-IR-221", "{error}");
    assert_eq!(fs::read(&late).unwrap(), b"theirs");
    assert_eq!(names(&scratch.0), ["late.json", "recipe.json"]);
}
