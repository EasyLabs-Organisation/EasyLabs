//! Ids that seem to name one block but name another: ids that differ in case only, which
//! are the same files on Windows and macOS, and names with characters that deceive.

mod common;

use common::*;
use easylabs_api::{BlockKind, Registry};
use easylabs_blocks::{
    Approval, BlockState, DraftReason, NewBlock, SourceLanguage, Trust, create_block,
};
use easylabs_ir::BlockId;
use std::fs;

fn files(project: &TempProject) -> Vec<String> {
    let mut files: Vec<String> = fs::read_dir(project.path("blocks"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    files.sort();
    files
}

/// A block whose id differs from one of the project in case only is not created, on
/// every system: on Windows and macOS its files would be the files of the other one.
#[test]
fn an_id_that_differs_in_case_only_is_refused() {
    let project = TempProject::new("case");
    create(
        &project,
        &new_block("my.loss", BlockKind::Layer, SourceLanguage::Formula, "x"),
    );
    let before = files(&project);
    for id in ["My.Loss", "MY.LOSS", "my.Loss"] {
        let block = new_block(id, BlockKind::Layer, SourceLanguage::Formula, "x * 2");
        let error = create_block(&project.root, &block, &limits(), &Registry::new()).expect_err(id);
        assert_eq!(error.code(), "EL-BLOCKS-030", "{id}: {error}");
        assert_eq!(files(&project), before, "{id}: nothing was written");
    }
    let same = new_block("my.loss", BlockKind::Layer, SourceLanguage::Formula, "x");
    let error = create_block(&project.root, &same, &limits(), &Registry::new()).unwrap_err();
    assert_eq!(
        error.code(),
        "EL-BLOCKS-019",
        "the same id is taken: {error}"
    );
    assert_eq!(project.read("blocks/my.loss.formula"), "x");
}

/// On a system that tells names apart by case, a project can hold two such blocks; a load
/// rejects both, and reads neither.
#[cfg(not(any(windows, target_os = "macos")))]
#[test]
fn two_blocks_whose_ids_differ_in_case_only_are_both_rejected() {
    let project = TempProject::new("case-load");
    create(
        &project,
        &new_block("a", BlockKind::Layer, SourceLanguage::Formula, "x"),
    );
    for name in ["a.block.json", "a.formula"] {
        let text = project
            .read(&format!("blocks/{name}"))
            .replace("\"a\"", "\"A\"");
        let renamed = name.replacen('a', "A", 1);
        project.write(&format!("blocks/{renamed}"), &text);
    }
    let blocks = project.load(&Trust::Own);
    let codes: Vec<String> = blocks
        .blocks()
        .iter()
        .map(|block| match &block.state {
            BlockState::Rejected { rejection } => rejection.code.clone(),
            state => format!("{state:?}"),
        })
        .collect();
    assert_eq!(codes, ["EL-BLOCKS-030", "EL-BLOCKS-030"]);
    assert!(blocks.blocks().iter().all(|block| block.source.is_none()));
}

/// An approval names one id exactly; it never carries over to an id that differs in case
/// only, nor to one with a character that looks the same.
#[test]
fn an_approval_does_not_carry_over_to_a_similar_id() {
    let project = TempProject::new("case-approval");
    create(
        &project,
        &new_block("their.loss", BlockKind::Layer, SourceLanguage::Formula, "x"),
    );
    let loaded = project.load(&Trust::Foreign {
        project: "key".to_owned(),
        approvals: Vec::new(),
    });
    let fingerprint = loaded.blocks()[0].approval_fingerprint.clone().unwrap();
    for other in [
        "Their.Loss",
        "THEIR.LOSS",
        "their.loss ",
        "their.lo\u{17f}s",
    ] {
        let trust = Trust::Foreign {
            project: "key".to_owned(),
            approvals: vec![Approval {
                project: "key".to_owned(),
                block: BlockId::new(other),
                fingerprint: fingerprint.clone(),
            }],
        };
        let loaded = project.load(&trust);
        assert_eq!(
            &loaded.blocks()[0].state,
            &BlockState::Draft {
                reason: DraftReason::NotApproved
            },
            "{other:?}"
        );
    }
}

/// An id, a parameter or a port is plain ASCII: a character that turns text around, hides
/// it or only looks like a letter is refused before anything is written.
#[test]
fn deceptive_characters_in_names_are_refused() {
    let project = TempProject::new("deceptive");
    for id in [
        "my\u{202e}ssol",
        "my\u{200b}loss",
        "my.l\u{43e}ss",
        "my.lo\u{17f}s",
        "my\u{ff0e}loss",
        "my/loss",
        "my\\loss",
        "..",
        "con",
    ] {
        let block = new_block(id, BlockKind::Layer, SourceLanguage::Formula, "x");
        let error = create_block(&project.root, &block, &limits(), &Registry::new()).expect_err(id);
        assert!(
            ["EL-BLOCKS-004", "EL-BLOCKS-005"].contains(&error.code()),
            "{id:?}: {} {error}",
            error.code()
        );
    }
    let mut block: NewBlock = new_block("ok", BlockKind::Layer, SourceLanguage::Formula, "x");
    for title in [
        "A\u{202e}B",
        "A\u{200b}B",
        "A\u{2066}B",
        "A\u{feff}B",
        "A\u{7}B",
    ] {
        block.title = title.to_owned();
        let error =
            create_block(&project.root, &block, &limits(), &Registry::new()).expect_err(title);
        assert_eq!(error.code(), "EL-BLOCKS-004", "{title:?}: {error}");
    }
    assert!(!project.exists("blocks/ok.block.json"));
}
