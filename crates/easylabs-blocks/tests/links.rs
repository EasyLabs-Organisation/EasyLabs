//! The folder `blocks` and its files are reached by name; a link must never let an
//! operation read or change a place outside the project.

mod common;

use common::*;
use easylabs_api::{BlockKind, Registry};
use easylabs_blocks::{
    CancelSignal, Original, SourceLanguage, Trust, create_block, create_variant, discard_variant,
    load_project, reset_variant, write_source,
};
use easylabs_ir::BlockId;
use std::{collections::BTreeMap, fs, path::Path};

const LEAKY: &str =
    "param slope = 0.2  # The slope for negative inputs.\nrelu(x) - slope * relu(-x)\n";

/// A project with the formula `my.leaky` and its variant `my.leaky2`.
fn project_with_a_variant(name: &str) -> TempProject {
    let project = TempProject::new(name);
    create(
        &project,
        &new_block("my.leaky", BlockKind::Layer, SourceLanguage::Formula, LEAKY),
    );
    let original =
        Original::from_project(&project.root, &BlockId::new("my.leaky"), &limits()).unwrap();
    create_variant(
        &project.root,
        &original,
        &BlockId::new("my.leaky2"),
        &limits(),
        &Registry::new(),
    )
    .unwrap();
    project
}

/// Every file of a folder with its bytes.
fn contents(folder: &Path) -> BTreeMap<String, Vec<u8>> {
    fs::read_dir(folder)
        .unwrap()
        .map(|entry| {
            let entry = entry.unwrap();
            let name = entry.file_name().to_string_lossy().into_owned();
            (name, fs::read(entry.path()).unwrap())
        })
        .collect()
}

/// Makes `link` a link to the folder `target`: a junction on Windows, which needs no
/// rights, a symbolic link elsewhere. Every check here refuses the link without going
/// through it, so it runs the same in a session that may not go through a link.
fn link_folder(target: &Path, link: &Path) {
    easylabs_ir::test_links::link_folder(link, target);
}

/// Removes the link `link` itself, never what it leads to.
fn remove_link(link: &Path) {
    #[cfg(windows)]
    fs::remove_dir(link).unwrap();
    #[cfg(not(windows))]
    fs::remove_file(link).unwrap();
}

/// A folder `blocks` that is a link that cannot be followed, as every link in a session
/// that may not go through one, or one whose target is gone, is refused as a link by every
/// operation, also by those that create the folder when it is missing.
#[test]
fn a_folder_blocks_that_is_a_link_that_cannot_be_followed_is_refused_as_a_link() {
    let project = project_with_a_variant("unfollowed-folder");
    let elsewhere = TempProject::new("unfollowed-folder-target");
    let target = elsewhere.path("blocks");
    fs::rename(project.path("blocks"), &target).unwrap();
    link_folder(&target, &project.path("blocks"));
    fs::remove_dir_all(&target).unwrap();
    let leaky2 = BlockId::new("my.leaky2");
    let outcomes = [
        (
            "create_block",
            create_block(
                &project.root,
                &new_block("my.new", BlockKind::Layer, SourceLanguage::Formula, "x"),
                &limits(),
                &Registry::new(),
            )
            .map(|_| ()),
        ),
        (
            "variant_diff",
            compare(&project, &leaky2, &Registry::new()).map(|_| ()),
        ),
    ];
    for (what, outcome) in outcomes {
        let error = outcome.expect_err(what);
        assert_eq!(error.code(), "EL-BLOCKS-001", "{what}: {error}");
        assert!(error.to_string().contains("link"), "{what}: {error}");
    }
    assert!(fs::symlink_metadata(&target).is_err(), "nothing was made");
    remove_link(&project.path("blocks"));
}

#[test]
fn no_operation_goes_through_a_folder_blocks_that_is_a_link() {
    let project = project_with_a_variant("linked-folder");
    let elsewhere = TempProject::new("linked-folder-target");
    let target = elsewhere.path("blocks");
    fs::rename(project.path("blocks"), &target).unwrap();
    link_folder(&target, &project.path("blocks"));
    let before = contents(&target);
    let (leaky, leaky2) = (BlockId::new("my.leaky"), BlockId::new("my.leaky2"));
    let changed = LEAKY.replace("0.2", "0.1");

    let mut refused = Vec::new();
    let mut note = |what: &str, outcome: Result<(), easylabs_blocks::BlocksError>| match outcome {
        Ok(()) => refused.push(format!("{what}: went through the link")),
        Err(error) => {
            assert_eq!(error.code(), "EL-BLOCKS-001", "{what}: {error}");
            assert!(error.to_string().contains("link"), "{what}: {error}");
        }
    };
    note(
        "write_source",
        write_source(
            &project.root,
            &leaky2,
            &changed,
            &version_in(&project.root, &leaky2, &limits()),
            &limits(),
        )
        .map(|_| ()),
    );
    note(
        "reset_variant",
        reset_variant(
            &project.root,
            &leaky2,
            &version_in(&project.root, &leaky2, &limits()),
            &limits(),
        )
        .map(|_| ()),
    );
    note(
        "variant_diff",
        compare(&project, &leaky2, &Registry::new()).map(|_| ()),
    );
    note(
        "from_project",
        Original::from_project(&project.root, &leaky, &limits()).map(|_| ()),
    );
    note(
        "create_block",
        create_block(
            &project.root,
            &new_block("my.new", BlockKind::Layer, SourceLanguage::Formula, "x"),
            &limits(),
            &Registry::new(),
        )
        .map(|_| ()),
    );
    note(
        "discard_variant",
        discard_variant(
            &project.root,
            &leaky2,
            &version_in(&project.root, &leaky2, &limits()),
            &limits(),
        )
        .map(|_| ()),
    );
    let mut make_ops = |seed: u64| -> Result<Box<dyn easylabs_api::Ops>, easylabs_api::OpsError> {
        Ok(Box::new(recording::RecordingOps::new(seed)))
    };
    note(
        "load_project",
        load_project(
            &project.root,
            &limits(),
            &Trust::Own,
            &mut make_ops,
            &easylabs_api::CheckSettings::default(),
            &CancelSignal::new(),
        )
        .map(|_| ()),
    );
    assert!(refused.is_empty(), "{refused:#?}");
    assert_eq!(
        contents(&target),
        before,
        "nothing outside the project changed"
    );
    remove_link(&project.path("blocks"));
}

#[test]
fn saving_a_source_that_is_a_hard_link_leaves_the_other_name_as_it_was() {
    let project = project_with_a_variant("hard-link");
    let elsewhere = TempProject::new("hard-link-target");
    let outside = elsewhere.path("kept.formula");
    fs::write(&outside, LEAKY).unwrap();
    let source = project.path("blocks/my.leaky2.formula");
    fs::remove_file(&source).unwrap();
    fs::hard_link(&outside, &source).unwrap();

    let changed = LEAKY.replace("0.2", "0.1");
    write_source(
        &project.root,
        &BlockId::new("my.leaky2"),
        &changed,
        &version_in(&project.root, &BlockId::new("my.leaky2"), &limits()),
        &limits(),
    )
    .unwrap();
    assert_eq!(fs::read_to_string(&outside).unwrap(), LEAKY);
    assert_eq!(project.read("blocks/my.leaky2.formula"), changed);
    assert!(
        project
            .load(&Trust::Own)
            .get(&BlockId::new("my.leaky2"))
            .unwrap()
            .state
            .is_usable()
    );
}

/// A file of the folder `blocks` that has another name too (a hard link to a file outside
/// the project, with exactly the bytes the description expects) is not read, whichever file
/// of a block it is: the block is not usable and its text is not handed out, and comparing
/// a variant does not read the copy of its starting point.
#[test]
fn a_file_with_another_name_is_never_read() {
    for (index, file) in [
        "my.leaky2.formula",
        "my.leaky2.block.json",
        "my.leaky2.formula.origin",
    ]
    .into_iter()
    .enumerate()
    {
        let project = project_with_a_variant(&format!("other-names-{index}"));
        let elsewhere = TempProject::new(&format!("other-names-outside-{index}"));
        let inside = project.path(&format!("blocks/{file}"));
        let outside = elsewhere.path("kept");
        fs::copy(&inside, &outside).unwrap();
        fs::remove_file(&inside).unwrap();
        fs::hard_link(&outside, &inside).unwrap();
        let id = BlockId::new("my.leaky2");
        let loaded = project.load(&Trust::Own);
        let block = loaded.get(&id).unwrap();
        let state = match &block.state {
            easylabs_blocks::BlockState::Rejected { rejection } => rejection.code.clone(),
            other => other.describe(),
        };
        if file.ends_with(".origin") {
            // A load does not read the copy of the starting point.
            assert!(block.state.is_usable(), "{file}: {state}");
            let compared = compare(&project, &id, &Registry::new());
            assert_eq!(compared.unwrap_err().code(), "EL-BLOCKS-032", "{file}");
        } else {
            assert_eq!(state, "EL-BLOCKS-032", "{file}");
            assert_eq!(block.source, None, "{file}");
        }
        assert_eq!(fs::read(&outside).unwrap(), fs::read(&inside).unwrap());
    }
}
