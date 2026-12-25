//! Every file of the folder `blocks` belongs to exactly one block, which its name says:
//! a description cannot name the source or the starting point of another block, and
//! discarding a variant cannot remove a file of another block.

mod common;

use common::*;
use easylabs_api::{BlockKind, Registry};
use easylabs_blocks::{
    BlockManifest, BlockState, Original, SourceLanguage, Trust, create_variant, discard_remains,
    discard_variant,
};
use easylabs_ir::{BlockId, fingerprint};

const LEAKY: &str =
    "param slope = 0.2  # The slope for negative inputs.\nrelu(x) - slope * relu(-x)\n";

/// The state of the block `id` after loading.
fn state(project: &TempProject, id: &str) -> BlockState {
    project
        .load(&Trust::Own)
        .get(&BlockId::new(id))
        .unwrap_or_else(|| panic!("the block {id} is listed"))
        .state
        .clone()
}

/// The rejection code of the block `id`, or a panic.
fn rejected(project: &TempProject, id: &str) -> String {
    match state(project, id) {
        BlockState::Rejected { rejection } => rejection.code,
        other => panic!("{id} is not rejected: {other:?}"),
    }
}

/// Rewrites the description of `id` with `change`.
fn edit(project: &TempProject, id: &str, change: impl FnOnce(&mut BlockManifest)) {
    let file = format!("blocks/{id}.block.json");
    let mut manifest =
        BlockManifest::from_json(project.read(&file).as_bytes(), &file).expect("it reads");
    change(&mut manifest);
    project.write(
        &file,
        &String::from_utf8(manifest.to_json().unwrap()).unwrap(),
    );
}

/// A project with the formula `my.leaky` and its variant `my.leaky2`.
fn with_variant(name: &str) -> TempProject {
    let project = TempProject::new(name);
    create(
        &project,
        &new_block("my.leaky", BlockKind::Layer, SourceLanguage::Formula, LEAKY),
    );
    let original = Original::from_project(&project.root, &BlockId::new("my.leaky"), &limits())
        .expect("the formula can be copied");
    create_variant(
        &project.root,
        &original,
        &BlockId::new("my.leaky2"),
        &limits(),
        &Registry::new(),
    )
    .expect("the variant is created");
    project
}

#[test]
fn a_description_cannot_name_the_source_of_another_block() {
    let project = with_variant("borrowed-source");
    edit(&project, "my.leaky2", |manifest| {
        manifest.source.file = "my.leaky.formula".to_owned();
        manifest.source.sha256 = fingerprint(LEAKY.as_bytes());
    });
    assert_eq!(rejected(&project, "my.leaky2"), "EL-BLOCKS-004");
    assert!(state(&project, "my.leaky").is_usable());
}

#[test]
fn a_description_cannot_name_another_block_as_its_starting_point() {
    let project = with_variant("borrowed-start");
    edit(&project, "my.leaky2", |manifest| {
        if let Some(origin) = &mut manifest.origin {
            origin.start_file = "my.leaky.formula".to_owned();
        }
    });
    assert_eq!(rejected(&project, "my.leaky2"), "EL-BLOCKS-004");
}

#[test]
fn discarding_a_variant_never_removes_a_file_of_another_block() {
    for borrowed in ["source", "start"] {
        let project = with_variant(&format!("discard-{borrowed}"));
        edit(&project, "my.leaky2", |manifest| {
            if borrowed == "source" {
                manifest.source.file = "my.leaky.formula".to_owned();
            } else if let Some(origin) = &mut manifest.origin {
                origin.start_file = "my.leaky.formula".to_owned();
            }
        });
        let error = discard_variant(
            &project.root,
            &BlockId::new("my.leaky2"),
            &version_in(&project.root, &BlockId::new("my.leaky2"), &limits()),
            &limits(),
        )
        .expect_err("a description that names another file is not followed");
        assert_eq!(error.code(), "EL-BLOCKS-004", "{borrowed}: {error}");
        assert_eq!(project.read("blocks/my.leaky.formula"), LEAKY, "{borrowed}");
        assert!(state(&project, "my.leaky").is_usable(), "{borrowed}");
    }
}

/// With the old names, the starting point of the variant `w` was `w.origin.formula`, the
/// source of a block `w.origin`.
#[test]
fn the_files_of_two_blocks_never_share_a_name() {
    let project = TempProject::new("names");
    create(
        &project,
        &new_block("w.origin", BlockKind::Layer, SourceLanguage::Formula, LEAKY),
    );
    let original = Original::from_project(&project.root, &BlockId::new("w.origin"), &limits())
        .expect("the formula can be copied");
    create_variant(
        &project.root,
        &original,
        &BlockId::new("w"),
        &limits(),
        &Registry::new(),
    )
    .unwrap_or_else(|error| panic!("{} {error}", error.code()));
    assert!(state(&project, "w").is_usable());
    assert!(state(&project, "w.origin").is_usable());
    discard_variant(
        &project.root,
        &BlockId::new("w"),
        &version_in(&project.root, &BlockId::new("w"), &limits()),
        &limits(),
    )
    .expect("discarded");
    assert_eq!(project.read("blocks/w.origin.formula"), LEAKY);
    assert!(state(&project, "w.origin").is_usable());
    for left in [
        "blocks/w.block.json",
        "blocks/w.formula",
        "blocks/w.formula.origin",
    ] {
        assert!(!project.exists(left), "{left}");
    }
}

/// A file with the name of a file of a new block, which no description names, could be
/// someone's work: creating the block is refused and the file stays as it was.
#[test]
fn a_file_no_description_names_is_never_replaced() {
    for file in ["n.formula", "n.formula.origin", "n.rhai", "n.rhai.origin"] {
        let project = TempProject::new("in-the-way");
        project.write(&format!("blocks/{file}"), "work in progress");
        let error = easylabs_blocks::create_block(
            &project.root,
            &new_block("n", BlockKind::Layer, SourceLanguage::Formula, "relu(x)"),
            &limits(),
            &Registry::new(),
        )
        .expect_err("the file is in the way");
        assert_eq!(error.code(), "EL-BLOCKS-024", "{file}: {error}");
        assert_eq!(error.file(), Some(format!("blocks/{file}").as_str()));
        assert_eq!(project.read(&format!("blocks/{file}")), "work in progress");
        assert!(!project.exists("blocks/n.block.json"), "{file}");
    }
}

/// A file `<name>.next` belongs to the writing of `<name>`: one left from an interrupted
/// write is replaced by the next one.
#[test]
fn a_file_left_from_an_interrupted_write_is_replaced() {
    for file in ["n.formula.next", "n.formula.origin.next"] {
        let project = TempProject::new("left-from-write");
        project.write(&format!("blocks/{file}"), "half");
        create(
            &project,
            &new_block("n", BlockKind::Layer, SourceLanguage::Formula, "relu(x)"),
        );
        assert!(state(&project, "n").is_usable(), "{file}");
        assert_eq!(project.read("blocks/n.formula"), "relu(x)", "{file}");
    }
}

/// A file of a discarded variant that cannot be removed is named, and the variant is gone
/// all the same: never half a block.
#[cfg(windows)]
#[test]
fn a_file_that_cannot_be_removed_is_named_and_the_variant_is_gone() {
    use std::{fs::OpenOptions, os::windows::fs::OpenOptionsExt};
    let project = with_variant("left-over");
    // Shared for reading only: the file cannot be deleted while this is open.
    let handle = OpenOptions::new()
        .read(true)
        .share_mode(1)
        .open(project.path("blocks/my.leaky2.formula.origin"))
        .expect("the copy of the starting point is opened");
    let error = discard_variant(
        &project.root,
        &BlockId::new("my.leaky2"),
        &version_in(&project.root, &BlockId::new("my.leaky2"), &limits()),
        &limits(),
    )
    .expect_err("one file stays");
    drop(handle);
    assert_eq!(error.code(), "EL-BLOCKS-025", "{error}");
    assert!(
        error
            .to_string()
            .contains("blocks/my.leaky2.formula.origin"),
        "{error}"
    );
    assert!(!project.exists("blocks/my.leaky2.block.json"));
    assert!(!project.exists("blocks/my.leaky2.formula"));
    let blocks = project.load(&Trust::Own);
    assert_eq!(blocks.blocks().len(), 1);
    assert!(state(&project, "my.leaky").is_usable());
}

/// A discarding that was broken off, by a held file or the end of the program, is ended by a
/// later one. A block that is there, and files of no variant, stay.
#[test]
fn what_a_broken_off_discarding_left_is_removed_later() {
    let id = BlockId::new("my.leaky2");
    for gone in [
        &["my.leaky2.block.json"][..],
        &["my.leaky2.block.json", "my.leaky2.formula"][..],
    ] {
        let project = with_variant("broken-off");
        assert_eq!(discard_remains(&project.root, &id), Ok(false));
        assert!(state(&project, "my.leaky2").is_usable());
        for file in gone {
            std::fs::remove_file(project.path(&format!("blocks/{file}"))).unwrap();
        }
        assert_eq!(discard_remains(&project.root, &id), Ok(true), "{gone:?}");
        assert_eq!(
            names_in_blocks(&project),
            ["my.leaky.block.json", "my.leaky.formula"],
            "{gone:?}"
        );
        assert_eq!(discard_remains(&project.root, &id), Ok(false), "{gone:?}");
    }
    let project = TempProject::new("no-variant");
    project.write("blocks/my.leaky2.formula", "work in progress");
    assert_eq!(discard_remains(&project.root, &id), Ok(false));
    assert!(project.exists("blocks/my.leaky2.formula"));
}

/// A source that cannot be removed keeps the copy of the starting point, which says that the
/// source belonged to a variant.
#[cfg(windows)]
#[test]
fn a_discarding_that_could_not_remove_the_source_can_be_ended_later() {
    use std::{fs::OpenOptions, os::windows::fs::OpenOptionsExt};
    let project = with_variant("held-source");
    let id = BlockId::new("my.leaky2");
    let version = version_in(&project.root, &id, &limits());
    // Shared for reading only: the file cannot be deleted while this is open.
    let handle = OpenOptions::new()
        .read(true)
        .share_mode(1)
        .open(project.path("blocks/my.leaky2.formula"))
        .unwrap();
    let error = discard_variant(&project.root, &id, &version, &limits()).unwrap_err();
    assert_eq!(error.code(), "EL-BLOCKS-025", "{error}");
    drop(handle);
    assert_eq!(discard_remains(&project.root, &id), Ok(true));
    assert_eq!(
        names_in_blocks(&project),
        ["my.leaky.block.json", "my.leaky.formula"]
    );
}

/// The names in the folder `blocks`, sorted.
fn names_in_blocks(project: &TempProject) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(project.path("blocks"))
        .expect("the folder is listed")
        .map(|entry| entry.expect("an entry").file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

/// While its temporary file cannot be removed, the description has two names. The block is
/// taken back all the same, and the temporary file goes with it.
#[test]
fn a_block_is_taken_back_also_while_its_description_has_a_second_name() {
    use easylabs_ir::faults::{FileSystem, on_this_thread};
    use std::cell::Cell;
    let project = TempProject::new("taken-two-names");
    let source = project.path("blocks/n.formula");
    let description = project.path("blocks/n.block.json");
    let held = Cell::new(true);
    let file_system = FileSystem {
        link: Box::new(move |from, to| {
            std::fs::write(&source, "work in progress")?;
            std::fs::hard_link(from, to)
        }),
        // The temporary file is held open until the description is taken back.
        remove: Box::new(move |path| {
            if path == description {
                held.set(false);
            }
            if held.get() && path.extension().is_some_and(|end| end == "tmp") {
                return Err(std::io::Error::other("held open"));
            }
            std::fs::remove_file(path)
        }),
        ..FileSystem::default()
    };
    let block = new_block("n", BlockKind::Layer, SourceLanguage::Formula, "relu(x)");
    let error = on_this_thread(file_system, || {
        easylabs_blocks::create_block(&project.root, &block, &limits(), &Registry::new())
    })
    .expect_err("the file is in the way");
    assert_eq!(error.code(), "EL-BLOCKS-024", "{error}");
    assert_eq!(names_in_blocks(&project), ["n.formula"]);
    assert_eq!(project.read("blocks/n.formula"), "work in progress");
}

/// A file with a name elsewhere is never loaded, so a new block does not count on one that
/// gets the name of its source meanwhile, also if it says the same: it keeps its own.
#[test]
fn a_new_block_keeps_its_source_when_a_link_with_the_same_text_takes_the_name() {
    use easylabs_ir::faults::{FileSystem, on_this_thread};
    let project = TempProject::new("same-text-link");
    let source = project.path("blocks/n.formula");
    project.write("theirs.txt", "relu(x)");
    let theirs = project.path("theirs.txt");
    let file_system = FileSystem {
        link: Box::new(move |from, to| {
            if !source.exists() {
                std::fs::hard_link(&theirs, &source)?;
            }
            std::fs::hard_link(from, to)
        }),
        ..FileSystem::default()
    };
    let block = new_block("n", BlockKind::Layer, SourceLanguage::Formula, "relu(x)");
    on_this_thread(file_system, || {
        easylabs_blocks::create_block(&project.root, &block, &limits(), &Registry::new())
    })
    .expect("the block is made");
    assert!(state(&project, "n").is_usable());
    assert_eq!(project.read("theirs.txt"), "relu(x)");
}

/// A source someone saves while the block is made is kept, and the block is taken back
/// whole: nothing of it stays, and it can be made once the file is out of the way.
#[test]
fn a_block_whose_name_is_taken_while_it_is_made_is_taken_back() {
    use easylabs_ir::faults::{FileSystem, on_this_thread};
    let project = TempProject::new("taken-meanwhile");
    let source = project.path("blocks/n.formula");
    let file_system = FileSystem {
        // The description gets its name: the moment before the source gets its own.
        link: Box::new(move |from, to| {
            std::fs::write(&source, "work in progress")?;
            std::fs::hard_link(from, to)
        }),
        ..FileSystem::default()
    };
    let block = new_block("n", BlockKind::Layer, SourceLanguage::Formula, "relu(x)");
    let error = on_this_thread(file_system, || {
        easylabs_blocks::create_block(&project.root, &block, &limits(), &Registry::new())
    })
    .expect_err("the file is in the way");
    assert_eq!(error.code(), "EL-BLOCKS-024", "{error}");
    assert_eq!(error.file(), Some("blocks/n.formula"));
    assert_eq!(names_in_blocks(&project), ["n.formula"]);
    assert_eq!(project.read("blocks/n.formula"), "work in progress");
    std::fs::remove_file(project.path("blocks/n.formula")).expect("removed");
    create(&project, &block);
    assert!(state(&project, "n").is_usable());
}
