//! A temporary file that a write of a project cannot remove is named with its place inside
//! the project, also when the write itself succeeded: nothing stays without a word.

mod common;

use common::{Scratch, config, no_worker};
use easylabs_core::{Core, GraphWrite, Project};
use easylabs_ir::{
    BlockId, LeftOver,
    faults::{FileSystem, on_this_thread},
};
use std::{fs, ops::ControlFlow, path::Path};

/// Runs `run` on a file system where another program holds every temporary file open.
fn held<R>(run: impl FnOnce() -> R) -> R {
    on_this_thread(FileSystem::keeping_temporary_files("held open"), run)
}

fn lab(scratch: &Scratch) -> (Core, Project) {
    let core = Core::new(config(&scratch.path("settings"), no_worker()));
    let project = core
        .create_project(&scratch.path("lab"), "lab", "tiny-bytes")
        .unwrap();
    assert!(project.left_over.is_empty());
    (core, project)
}

/// The temporary files under `folder`, written with `/` from there, sorted.
fn temporary_files(folder: &Path) -> Vec<String> {
    fn collect(root: &Path, folder: &Path, found: &mut Vec<String>) {
        for entry in fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                collect(root, &path, found);
            } else if path.extension().is_some_and(|end| end == "tmp") {
                let inside = path.strip_prefix(root).unwrap().to_string_lossy();
                found.push(inside.replace('\\', "/"));
            }
        }
    }
    let mut found = Vec::new();
    collect(folder, folder, &mut found);
    found.sort();
    found
}

/// Requires `named` to be exactly the temporary files that stay under `folder`, each with
/// its reason and without a folder of the machine.
fn names_all(named: &[LeftOver], folder: &Path) {
    let mut shown: Vec<String> = named.iter().map(|left| left.shown.clone()).collect();
    shown.sort();
    assert!(!shown.is_empty(), "the test keeps temporary files");
    assert_eq!(shown, temporary_files(folder));
    for left in named {
        assert!(left.reason.contains("held open"), "{left}");
    }
}

#[test]
fn a_new_project_names_the_temporary_files_that_stay() {
    let scratch = Scratch::new("left-project");
    let core = Core::new(config(&scratch.path("settings"), no_worker()));
    let folder = scratch.path("lab");
    let project = held(|| core.create_project(&folder, "lab", "tiny-bytes")).unwrap();
    names_all(&project.left_over, &folder);
}

#[test]
fn a_new_graph_names_the_temporary_file_that_stays() {
    let scratch = Scratch::new("left-graph");
    let (core, project) = lab(&scratch);
    let graph = core.load_graph(&project, "graphs/main.json").unwrap();
    let left = held(|| core.save_graph(&project, "graphs/copy.json", &graph, GraphWrite::New));
    let left: Vec<LeftOver> = left.unwrap().into_iter().collect();
    names_all(&left, &project.folder);
}

#[test]
fn a_new_variant_names_the_temporary_files_that_stay() {
    let scratch = Scratch::new("left-variant");
    let (core, project) = lab(&scratch);
    fs::create_dir_all(project.folder.join("blocks")).unwrap();
    fs::write(
        project.folder.join("blocks/double.toml"),
        "schema_version = 1\nid = \"double\"\nkind = \"layer\"\ntitle = \"Double\"\n\
         summary = \"Doubles its input.\"\nsource = \"x * 2\"\n",
    )
    .unwrap();
    let project = core.open_project(&scratch.path("lab")).unwrap();
    let made = held(|| core.create_variant(&project, &BlockId::new("double"))).unwrap();
    // The block file and the file that names its origin.
    assert_eq!(made.left_over.len(), 2, "{:?}", made.left_over);
    names_all(&made.left_over, &project.folder);
}

#[test]
fn a_new_dataset_names_the_temporary_files_that_stay() {
    let scratch = Scratch::new("left-dataset");
    let (core, project) = lab(&scratch);
    let source = scratch.path("words.txt");
    fs::write(&source, "one\ntwo\nthree\n").unwrap();
    let made = held(|| {
        core.import_dataset(&project, &source, "words", None, &mut |_| {
            ControlFlow::Continue(())
        })
    })
    .unwrap();
    names_all(&made.left_over, &project.folder);
}
