//! Every state a block of a project can be in, and what each one allows.

mod common;

use common::*;
use easylabs_api::{BlockKind, CheckCase, ExampleInput, GradientCheck, InputSource, Registry};
use easylabs_blocks::{
    BlockState, DraftReason, ExampleFile, InputFile, OutputFile, SourceLanguage, Trust, ValueCheck,
};
use easylabs_ir::BlockId;
use std::collections::BTreeMap;

fn state(blocks: &easylabs_blocks::ProjectBlocks, id: &str) -> BlockState {
    blocks
        .get(&BlockId::new(id))
        .unwrap_or_else(|| panic!("the block {id} is listed"))
        .state
        .clone()
}

fn rejection(state: &BlockState) -> &easylabs_blocks::Rejection {
    match state {
        BlockState::Rejected { rejection } => rejection,
        other => panic!("the block is not rejected: {other:?}"),
    }
}

#[test]
fn a_block_that_passes_every_part_of_the_check_is_accepted() {
    let project = TempProject::new("accepted");
    create(
        &project,
        &new_block(
            "my.leaky",
            BlockKind::Layer,
            SourceLanguage::Formula,
            "param slope = 0.2  # The slope for negative inputs.\nrelu(x) - slope * relu(-x)",
        ),
    );
    let blocks = project.load(&Trust::Own);
    assert_eq!(
        state(&blocks, "my.leaky"),
        BlockState::Accepted {
            gradient: GradientCheck::Passed { points: 3 },
            values: ValueCheck::Recomputed,
        }
    );
    assert!(state(&blocks, "my.leaky").is_usable());
}

/// The script is called ReLU, computes a square, and passes, because it does so
/// consistently. The state says that nobody compared its values with its title, in data and
/// in words.
#[test]
fn an_accepted_block_says_whether_its_values_were_compared() {
    let project = TempProject::new("acceptance-words");
    let mut wrong = new_block(
        "their.relu",
        BlockKind::Layer,
        SourceLanguage::Script,
        "fn infer(inputs) { #{ out: inputs.x } }\n\
         fn forward(inputs, params) { #{ out: inputs.x * inputs.x } }\n",
    );
    wrong.inputs = vec![InputFile {
        name: "x".to_owned(),
        summary: "The input.".to_owned(),
        from: InputSource::Node,
    }];
    wrong.outputs = vec![OutputFile {
        name: "out".to_owned(),
        summary: "The output.".to_owned(),
    }];
    wrong.example = Some(ExampleFile::from(&CheckCase {
        params: BTreeMap::new(),
        inputs: BTreeMap::from([(
            "x".to_owned(),
            ExampleInput {
                tensor_type: batch_by_four(),
                low: -2.0,
                high: 2.0,
            },
        )]),
        sizes: BTreeMap::from([("batch".to_owned(), 3)]),
        steps: 1,
        learning_rate: 0.1,
    }));
    wrong.title = "ReLU".to_owned();
    wrong.summary = "Negative values become 0, others stay.".to_owned();
    create(&project, &wrong);
    let state = state(&project.load(&Trust::Own), "their.relu");
    assert!(state.is_usable(), "{state:?}");
    let BlockState::Accepted { values, gradient } = &state else {
        panic!("the block is not accepted: {state:?}");
    };
    // The script was computed again and agrees with itself, which does not show that it is
    // a ReLU.
    assert_eq!(*values, ValueCheck::Recomputed);
    assert!(
        state.describe().contains("not compared"),
        "{}",
        state.describe()
    );
    let compared = BlockState::Accepted {
        gradient: gradient.clone(),
        values: ValueCheck::Reference,
    };
    assert_ne!(state, compared);
    assert_ne!(state.describe(), compared.describe());
}

#[test]
fn a_derived_block_whose_gradient_was_not_checked_is_its_own_state_and_not_usable() {
    let project = TempProject::new("gradient-unchecked");
    let mut loss = new_block(
        "my.mse",
        BlockKind::Loss,
        SourceLanguage::Formula,
        "mean(square(pred - target))",
    );
    loss.example = Some(comparison_example());
    create(&project, &loss);
    create(
        &project,
        &new_block(
            "my.flat",
            BlockKind::Schedule,
            SourceLanguage::Formula,
            "lr",
        ),
    );

    let blocks = project.load_reference(&Trust::Own);
    let unchecked = state(&blocks, "my.mse");
    match &unchecked {
        BlockState::GradientUnchecked { reason } => assert!(!reason.is_empty()),
        other => panic!("expected the gradient to be unchecked: {other:?}"),
    }
    assert!(!unchecked.is_usable());
    assert_eq!(
        state(&blocks, "my.flat"),
        BlockState::Accepted {
            gradient: GradientCheck::NotApplicable,
            values: ValueCheck::Recomputed,
        },
        "a schedule is not derived, so it needs no gradient check"
    );

    let mut registry = Registry::new();
    let report = blocks.register_into(&mut registry);
    assert_eq!(report.registered, vec![BlockId::new("my.flat")]);
    assert!(registry.get(&BlockId::new("my.mse")).is_none());
    let error = blocks
        .run_sources(&registry, &[BlockId::new("my.mse")])
        .expect_err("a block that is not usable cannot be part of a run");
    assert_eq!(error.code(), "EL-BLOCKS-020");
}

#[test]
fn a_block_of_a_foreign_project_without_approval_is_a_draft_with_its_source_visible() {
    let project = TempProject::new("draft");
    create(
        &project,
        &new_block(
            "my.relu",
            BlockKind::Layer,
            SourceLanguage::Formula,
            "relu(x)",
        ),
    );
    let blocks = project.load(&Trust::Foreign {
        project: "theirs".to_owned(),
        approvals: Vec::new(),
    });
    let loaded = blocks.get(&BlockId::new("my.relu")).unwrap();
    assert_eq!(
        loaded.state,
        BlockState::Draft {
            reason: DraftReason::NotApproved
        }
    );
    assert_eq!(loaded.source.as_deref(), Some("relu(x)"));
    assert!(loaded.manifest.is_some());
    assert!(!loaded.state.is_usable());
}

#[test]
fn a_formula_that_cannot_be_read_is_rejected_with_line_and_column() {
    let project = TempProject::new("rejected-formula");
    create(
        &project,
        &new_block(
            "my.broken",
            BlockKind::Layer,
            SourceLanguage::Formula,
            "# a comment\nrelu(x) +* 2",
        ),
    );
    let blocks = project.load(&Trust::Own);
    let state = state(&blocks, "my.broken");
    let rejection = rejection(&state);
    assert_eq!(rejection.code, "EL-BLOCKS-008");
    assert_eq!(rejection.file.as_deref(), Some("blocks/my.broken.formula"));
    assert_eq!((rejection.line, rejection.column), (Some(2), Some(10)));
    assert!(
        rejection.message.contains("EL-FORMULA-007"),
        "{}",
        rejection.message
    );
    let fault = rejection.fault.as_ref().unwrap();
    assert_eq!(fault.code, "EL-FORMULA-007");
    assert_eq!(fault.values["found"], "`*`");
}

#[test]
fn a_script_that_cannot_be_compiled_is_rejected_with_line_and_column() {
    let project = TempProject::new("rejected-script");
    let mut loss = new_block(
        "my.loss",
        BlockKind::Loss,
        SourceLanguage::Script,
        "fn loss(prediction, target) {\n    mean(square(prediction - target)\n}\n",
    );
    loss.example = Some(comparison_example());
    create(&project, &loss);
    let blocks = project.load_reference(&Trust::Own);
    let state = state(&blocks, "my.loss");
    let rejection = rejection(&state);
    assert_eq!(rejection.code, "EL-BLOCKS-009");
    assert_eq!(rejection.file.as_deref(), Some("blocks/my.loss.rhai"));
    assert_eq!(rejection.line, Some(2));
    assert!(rejection.column.is_some());
    assert!(
        rejection.message.contains("EL-SCRIPT-029"),
        "{}",
        rejection.message
    );
    assert_eq!(rejection.fault.as_ref().unwrap().code, "EL-SCRIPT-029");
}

#[test]
fn a_block_that_fails_its_acceptance_check_is_rejected_and_the_others_still_load() {
    let project = TempProject::new("rejected-check");
    create(
        &project,
        &new_block(
            "my.log",
            BlockKind::Layer,
            SourceLanguage::Formula,
            "log(x)",
        ),
    );
    create(
        &project,
        &new_block(
            "my.relu",
            BlockKind::Layer,
            SourceLanguage::Formula,
            "relu(x)",
        ),
    );
    project.write("blocks/my.junk.block.json", "{ this is not json");

    let blocks = project.load(&Trust::Own);
    assert_eq!(blocks.blocks().len(), 3);
    let log = state(&blocks, "my.log");
    let refused = rejection(&log);
    assert_eq!(refused.code, "EL-BLOCKS-011");
    assert!(
        refused.message.contains("EL-API-304"),
        "{}",
        refused.message
    );
    assert_eq!(rejection(&state(&blocks, "my.junk")).code, "EL-BLOCKS-002");
    assert!(state(&blocks, "my.relu").is_usable());
}
