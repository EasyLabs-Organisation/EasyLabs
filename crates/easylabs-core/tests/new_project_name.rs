//! A new project takes each of its names only if nothing has it, also when another program
//! takes the name at the last moment, and a project that fails takes only its own files with
//! it.

mod common;

use common::{Scratch, config, no_worker};
use easylabs_core::Core;
use easylabs_ir::faults::{FileSystem, on_this_thread};
use std::{fs, io, path::Path};

/// What another program writes.
const THEIRS: &[u8] = b"A FILE OF ANOTHER PROGRAM";

fn core(scratch: &Scratch) -> Core {
    Core::new(config(&scratch.path("settings"), no_worker()))
}

/// The names in `folder`, sorted.
fn names_in(folder: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

/// A file system on which giving the project file, the last file of a new project, its name
/// runs `at_the_last_moment` with the folder of the project instead.
fn at_the_project_file(
    at_the_last_moment: impl Fn(&Path) -> io::Result<()> + 'static,
) -> FileSystem {
    FileSystem {
        link: Box::new(move |from, to| {
            if to.file_name().is_some_and(|name| name == "easylabs.toml") {
                at_the_last_moment(to.parent().unwrap())?;
            }
            fs::hard_link(from, to)
        }),
        ..FileSystem::default()
    }
}

#[test]
fn a_file_made_under_a_name_of_a_new_project_at_the_last_moment_is_kept() {
    let scratch = Scratch::new("name-taken");
    let folder = scratch.path("lab");
    let taken = at_the_project_file(|folder| fs::write(folder.join("easylabs.toml"), THEIRS));
    let core = core(&scratch);
    let error =
        on_this_thread(taken, || core.create_project(&folder, "lab", "tiny-bytes")).unwrap_err();
    assert_eq!(error.code(), "EL-CORE-008", "{error}");
    assert_eq!(fs::read(folder.join("easylabs.toml")).unwrap(), THEIRS);
    // What the project had written already is gone.
    assert_eq!(names_in(&folder), ["easylabs.toml"]);
}

#[test]
fn a_file_put_in_the_place_of_one_of_a_new_project_stays_when_the_project_fails() {
    let scratch = Scratch::new("name-replaced");
    let folder = scratch.path("lab");
    let replaced = at_the_project_file(|folder| {
        let theirs = folder.join("theirs");
        fs::write(&theirs, THEIRS)?;
        fs::remove_file(folder.join("README.md"))?;
        fs::rename(&theirs, folder.join("README.md"))?;
        Err(io::Error::other("refused for the test"))
    });
    let core = core(&scratch);
    let error = on_this_thread(replaced, || {
        core.create_project(&folder, "lab", "tiny-bytes")
    })
    .unwrap_err();
    assert_eq!(error.code(), "EL-CORE-008", "{error}");
    assert_eq!(fs::read(folder.join("README.md")).unwrap(), THEIRS);
    assert_eq!(names_in(&folder), ["README.md"]);
}
