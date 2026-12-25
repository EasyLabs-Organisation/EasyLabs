//! A new project that cannot be finished, for example on a full disk, must not look like a
//! whole one, and the person has to be able to try again.

mod common;

use common::{Scratch, config, no_worker};
use easylabs_core::Core;
use easylabs_ir::faults::{FileSystem, on_this_thread};
use std::{fs, io};

/// The disk is full once the project file is written: every later file fails.
fn full_after_the_first_file() -> FileSystem {
    let made = std::cell::Cell::new(0);
    FileSystem {
        link: Box::new(move |from, to| {
            made.set(made.get() + 1);
            if made.get() > 1 {
                // ERROR_DISK_FULL
                return Err(io::Error::from_raw_os_error(112));
            }
            fs::hard_link(from, to)
        }),
        ..FileSystem::default()
    }
}

#[test]
fn a_project_that_was_not_finished_does_not_open_as_a_whole_one() {
    let scratch = Scratch::new("unfinished-half-open");
    let core = Core::new(config(&scratch.path("settings"), no_worker()));
    let folder = scratch.path("lab");
    let made = on_this_thread(full_after_the_first_file(), || {
        core.create_project(&folder, "lab", "tiny-mlp")
    });
    assert!(made.is_err());
    let opened = core.open_project(&folder);
    assert!(
        opened.is_err(),
        "a project without graph, recipe and data opens: {:?}",
        opened.map(|project| (project.graphs, project.recipes, project.datasets))
    );
}

#[test]
fn a_project_that_was_not_finished_can_be_made_again() {
    let scratch = Scratch::new("unfinished-half-again");
    let core = Core::new(config(&scratch.path("settings"), no_worker()));
    let folder = scratch.path("lab");
    let made = on_this_thread(full_after_the_first_file(), || {
        core.create_project(&folder, "lab", "tiny-mlp")
    });
    assert!(made.is_err());
    let again = core.create_project(&folder, "lab", "tiny-mlp");
    assert!(
        again.is_ok(),
        "the second attempt is refused: {}",
        again.unwrap_err()
    );
}
