//! A project from elsewhere: its sources are shown, but nothing is compiled or run until
//! the caller approves the block for this project, by the fingerprint of the exact bytes of
//! its description and its source.

mod common;

use common::*;
use easylabs_api::BlockKind;
use easylabs_blocks::{
    Approval, BlockState, DraftReason, SourceLanguage, Trust, approval_fingerprint, write_source,
};
use easylabs_ir::{BlockId, fingerprint};

const BROKEN_SCRIPT: &str =
    "fn loss(prediction, target) {\n    mean(square(prediction - target)\n}\n";
const SCRIPT: &str = "fn loss(prediction, target) {\n    mean(square(prediction - target))\n}\n";
/// The key the application gave the project from elsewhere.
const THEIRS: &str = "their-project";
const LOSS_DESCRIPTION: &str = "blocks/their.loss.block.json";
const LOSS_SOURCE: &str = "blocks/their.loss.rhai";

fn foreign_project() -> TempProject {
    let project = TempProject::new("foreign");
    let mut broken = new_block(
        "their.broken",
        BlockKind::Loss,
        SourceLanguage::Script,
        BROKEN_SCRIPT,
    );
    broken.example = Some(comparison_example());
    create(&project, &broken);
    let mut loss = new_block(
        "their.loss",
        BlockKind::Loss,
        SourceLanguage::Script,
        SCRIPT,
    );
    loss.example = Some(comparison_example());
    create(&project, &loss);
    project
}

fn foreign(project: &str, approvals: Vec<Approval>) -> Trust {
    Trust::Foreign {
        project: project.to_owned(),
        approvals,
    }
}

/// The approval of the loss as its files are now, taken from the files themselves and not
/// from what the loader says.
fn approve_loss(project: &TempProject, key: &str) -> Approval {
    let description = project.read(LOSS_DESCRIPTION);
    let source = project.read(LOSS_SOURCE);
    Approval {
        project: key.to_owned(),
        block: BlockId::new("their.loss"),
        fingerprint: approval_fingerprint(description.as_bytes(), source.as_bytes()),
    }
}

fn loss_state(project: &TempProject, trust: &Trust) -> BlockState {
    let blocks = project.load(trust);
    blocks
        .get(&BlockId::new("their.loss"))
        .unwrap()
        .state
        .clone()
}

#[test]
fn without_approval_nothing_is_compiled_and_every_source_can_be_read() {
    let project = foreign_project();
    let blocks = project.load(&foreign(THEIRS, Vec::new()));
    for block in blocks.blocks() {
        assert_eq!(
            block.state,
            BlockState::Draft {
                reason: DraftReason::NotApproved
            },
            "{}: a script that does not even compile stays a draft, so it was not compiled",
            block.id
        );
        assert!(block.source.is_some());
        assert!(block.block().is_none());
    }
    let mut registry = easylabs_api::Registry::new();
    assert!(blocks.register_into(&mut registry).registered.is_empty());
}

/// The approved script loss runs; the block without an approval stays a draft.
#[test]
fn an_approval_for_the_current_files_lets_exactly_that_block_run() {
    let project = foreign_project();
    let approvals = vec![approve_loss(&project, THEIRS)];
    let blocks = project.load(&foreign(THEIRS, approvals));
    let loss = blocks.get(&BlockId::new("their.loss")).unwrap();
    assert!(loss.state.is_usable(), "{:?}", loss.state);
    let broken = blocks.get(&BlockId::new("their.broken")).unwrap();
    assert_eq!(
        broken.state,
        BlockState::Draft {
            reason: DraftReason::NotApproved
        }
    );
}

/// The approval made from what the loader names lets the loss run.
#[test]
fn the_loader_names_the_fingerprint_of_exactly_the_bytes_it_read() {
    let project = foreign_project();
    let blocks = project.load(&foreign(THEIRS, Vec::new()));
    let loss = blocks.get(&BlockId::new("their.loss")).unwrap();
    assert_eq!(
        Approval::of(THEIRS, loss),
        Some(approve_loss(&project, THEIRS))
    );
    let blocks = project.load(&foreign(THEIRS, vec![Approval::of(THEIRS, loss).unwrap()]));
    assert!(
        blocks
            .get(&BlockId::new("their.loss"))
            .unwrap()
            .state
            .is_usable()
    );
}

/// The loss runs in the project the approval was given for, and only there.
#[test]
fn an_approval_counts_only_for_the_project_it_was_given_for() {
    let project = foreign_project();
    let elsewhere = approve_loss(&project, "another-project");
    assert_eq!(
        loss_state(&project, &foreign(THEIRS, vec![elsewhere.clone()])),
        BlockState::Draft {
            reason: DraftReason::NotApproved
        },
        "the same block with the same bytes in another project is not approved here"
    );
    assert!(loss_state(&project, &foreign("another-project", vec![elsewhere])).is_usable());
}

#[test]
fn the_fingerprint_keeps_the_two_files_apart() {
    assert_ne!(
        approval_fingerprint(b"ab", b"c"),
        approval_fingerprint(b"a", b"bc")
    );
    assert_ne!(approval_fingerprint(b"", b""), fingerprint(b""));
}

#[test]
fn an_approval_ends_when_the_source_changes() {
    let project = foreign_project();
    let approval = approve_loss(&project, THEIRS);
    let approved = approval.fingerprint.clone();
    let changed = SCRIPT.replace("square", "abs");
    write_source(
        &project.root,
        &BlockId::new("their.loss"),
        &changed,
        &version_in(&project.root, &BlockId::new("their.loss"), &limits()),
        &limits(),
    )
    .unwrap();

    let blocks = project.load(&foreign(THEIRS, vec![approval]));
    let loss = blocks.get(&BlockId::new("their.loss")).unwrap();
    assert_eq!(
        loss.state,
        BlockState::Draft {
            reason: DraftReason::ApprovalOutdated {
                approved_fingerprint: approved,
            }
        }
    );
    assert_eq!(loss.source.as_deref(), Some(changed.as_str()));
    assert_eq!(
        loss.source_sha256.as_deref(),
        Some(fingerprint(changed.as_bytes()).as_str())
    );
}

#[test]
fn an_approval_does_not_cover_a_source_that_was_changed_behind_the_description() {
    let project = foreign_project();
    let approvals = vec![approve_loss(&project, THEIRS)];
    project.write(
        LOSS_SOURCE,
        "fn loss(prediction, target) { mean(prediction) }",
    );
    match loss_state(&project, &foreign(THEIRS, approvals)) {
        BlockState::Rejected { rejection } => assert_eq!(rejection.code, "EL-BLOCKS-007"),
        other => panic!("expected a rejection: {other:?}"),
    }
}

#[test]
fn an_approval_ends_when_the_description_changes_under_the_same_source() {
    let project = foreign_project();
    let approvals = vec![approve_loss(&project, THEIRS)];
    let before = project.read(LOSS_DESCRIPTION);
    let after = before.replacen("\"steps\": 4", "\"steps\": 5", 1);
    assert_ne!(before, after, "the example names its steps");
    project.write(LOSS_DESCRIPTION, &after);

    let state = loss_state(&project, &foreign(THEIRS, approvals));
    assert!(
        matches!(
            state,
            BlockState::Draft {
                reason: DraftReason::ApprovalOutdated { .. }
            }
        ),
        "the person approved another description: {state:?}"
    );
}

#[test]
fn an_approval_ends_when_only_a_text_for_people_changes() {
    let project = foreign_project();
    let approvals = vec![approve_loss(&project, THEIRS)];
    let before = project.read(LOSS_DESCRIPTION);
    let after = before.replacen("\"title\": \"", "\"title\": \"New ", 1);
    assert_ne!(before, after, "the description has a title");
    project.write(LOSS_DESCRIPTION, &after);
    let state = loss_state(&project, &foreign(THEIRS, approvals));
    assert!(
        matches!(
            state,
            BlockState::Draft {
                reason: DraftReason::ApprovalOutdated { .. }
            }
        ),
        "every byte of the description is approved, not a choice of fields: {state:?}"
    );
}
