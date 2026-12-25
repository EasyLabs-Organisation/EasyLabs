//! Saving a source while another program holds a file of the block open: the block stays
//! whole, as it was or as it was meant to be. The faults at every single step are forced in
//! the unit tests of `src/save_tests.rs`.

mod common;

use common::*;
use easylabs_api::BlockKind;
use easylabs_blocks::{SourceLanguage, Trust, write_source};
use easylabs_ir::BlockId;

/// The source and usability of the block `id`, and the file it was read from.
fn loaded(project: &TempProject, id: &str) -> (String, bool, String) {
    let blocks = project.load(&Trust::Own);
    let block = blocks.get(&BlockId::new(id)).expect("the block is listed");
    (
        block.source.clone().unwrap_or_default(),
        block.state.is_usable(),
        block.source_file.clone().unwrap_or_default(),
    )
}

/// Opens a file of the project so that it can be read but neither replaced nor removed.
#[cfg(windows)]
fn hold(project: &TempProject, relative: &str) -> std::fs::File {
    use std::{fs::OpenOptions, os::windows::fs::OpenOptionsExt};
    OpenOptions::new()
        .read(true)
        .share_mode(1)
        .open(project.path(relative))
        .expect("the file is opened")
}

/// Outside Windows a file that is open can be replaced: the save is made at once, and the
/// program that has the file open still reads what it opened.
#[cfg(not(windows))]
#[test]
fn a_file_held_open_does_not_hinder_a_save() {
    for held in ["blocks/a.block.json", "blocks/a.formula"] {
        let project = TempProject::new("held-open");
        create(
            &project,
            &new_block("a", BlockKind::Layer, SourceLanguage::Formula, "x"),
        );
        let before = project.read(held);
        let handle = std::fs::File::open(project.path(held)).expect("the file is opened");
        write_source(
            &project.root,
            &BlockId::new("a"),
            "x + 1",
            &version_in(&project.root, &BlockId::new("a"), &limits()),
            &limits(),
        )
        .expect("an open file is replaced");
        assert_eq!(
            loaded(&project, "a"),
            ("x + 1".to_owned(), true, "blocks/a.formula".to_owned()),
            "{held}"
        );
        assert!(!project.exists("blocks/a.formula.next"), "{held}");
        assert_eq!(
            std::io::read_to_string(handle).expect("the file is read"),
            before,
            "{held}"
        );
    }
}

/// The description could not be replaced, and `x + 1` once stood in the source all the same.
#[cfg(windows)]
#[test]
fn a_description_held_open_keeps_the_old_source() {
    let project = TempProject::new("held-description");
    create(
        &project,
        &new_block("a", BlockKind::Layer, SourceLanguage::Formula, "x"),
    );
    let before = project.read("blocks/a.block.json");
    let handle = hold(&project, "blocks/a.block.json");
    let result = write_source(
        &project.root,
        &BlockId::new("a"),
        "x + 1",
        &version_in(&project.root, &BlockId::new("a"), &limits()),
        &limits(),
    );
    drop(handle);
    assert!(result.is_err(), "the description could not be replaced");
    assert_eq!(project.read("blocks/a.formula"), "x");
    assert_eq!(project.read("blocks/a.block.json"), before);
    assert_eq!(
        loaded(&project, "a"),
        ("x".to_owned(), true, "blocks/a.formula".to_owned())
    );
    write_source(
        &project.root,
        &BlockId::new("a"),
        "x + 1",
        &version_in(&project.root, &BlockId::new("a"), &limits()),
        &limits(),
    )
    .expect("the save works once the file is free");
    assert_eq!(
        loaded(&project, "a"),
        ("x + 1".to_owned(), true, "blocks/a.formula".to_owned())
    );
    assert!(!project.exists("blocks/a.formula.next"));
}

/// The source cannot be replaced: the save counts, the new source stays next to it until
/// the next save, and a run names the file that holds it.
#[cfg(windows)]
#[test]
fn a_source_held_open_is_replaced_by_the_next_save() {
    let project = TempProject::new("held-source");
    create(
        &project,
        &new_block("a", BlockKind::Layer, SourceLanguage::Formula, "x"),
    );
    let handle = hold(&project, "blocks/a.formula");
    write_source(
        &project.root,
        &BlockId::new("a"),
        "x + 1",
        &version_in(&project.root, &BlockId::new("a"), &limits()),
        &limits(),
    )
    .expect("the description was written, so the save counts");
    drop(handle);
    assert_eq!(project.read("blocks/a.formula"), "x");
    assert_eq!(
        loaded(&project, "a"),
        ("x + 1".to_owned(), true, "blocks/a.formula.next".to_owned())
    );
    let blocks = project.load(&Trust::Own);
    let mut registry = easylabs_api::Registry::new();
    blocks.register_into(&mut registry);
    let sources = blocks.run_sources(&registry, &[BlockId::new("a")]).unwrap();
    assert_eq!(sources[0].file, "blocks/a.formula.next");
    assert_eq!(sources[0].sha256, easylabs_ir::fingerprint(b"x + 1"));

    write_source(
        &project.root,
        &BlockId::new("a"),
        "x + 2",
        &version_in(&project.root, &BlockId::new("a"), &limits()),
        &limits(),
    )
    .expect("saved");
    assert_eq!(
        loaded(&project, "a"),
        ("x + 2".to_owned(), true, "blocks/a.formula".to_owned())
    );
    assert!(!project.exists("blocks/a.formula.next"));
}

/// A save without any fault leaves nothing but the description and the source.
#[test]
fn a_save_leaves_only_the_files_of_the_block() {
    let project = TempProject::new("clean-save");
    create(
        &project,
        &new_block("a", BlockKind::Layer, SourceLanguage::Formula, "x"),
    );
    write_source(
        &project.root,
        &BlockId::new("a"),
        "x + 1",
        &version_in(&project.root, &BlockId::new("a"), &limits()),
        &limits(),
    )
    .expect("saved");
    let mut files: Vec<String> = std::fs::read_dir(project.path("blocks"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    files.sort();
    assert_eq!(files, vec!["a.block.json", "a.formula"]);
    assert_eq!(project.read("blocks/a.formula"), "x + 1");
}
