//! A report is an acceptance only when every part that applies to the block was checked.

mod common;

use common::{constant_block, deriving_ops, reference_ops, scale_block};
use easylabs_api::{
    BlockKind, CheckReport, CheckSettings, Coverage, GradientCheck, ValueCheck, check_block,
};
use easylabs_ir::BlockId;

fn report(gradient: GradientCheck) -> CheckReport {
    CheckReport {
        block: BlockId::new("test.scale"),
        kind: BlockKind::Layer,
        gradient,
        values: ValueCheck::ConsistentOnly,
        seed: 0,
        coverage: Coverage::default(),
    }
}

#[test]
fn a_report_whose_gradient_was_not_run_is_no_acceptance() {
    let unchecked = report(GradientCheck::NotRun {
        reason: "the operations compute values only".to_owned(),
    });
    assert!(!unchecked.is_acceptance());
}

#[test]
fn a_report_whose_gradient_passed_or_does_not_apply_is_an_acceptance() {
    assert!(report(GradientCheck::Passed { points: 4 }).is_acceptance());
    assert!(report(GradientCheck::NotApplicable).is_acceptance());
}

#[test]
fn a_layer_is_accepted_only_by_a_check_that_derives() {
    let block = scale_block();
    let values_only = check_block(&block, &mut reference_ops, &CheckSettings::default()).unwrap();
    assert!(!values_only.is_acceptance());

    let derived = check_block(&block, &mut deriving_ops, &CheckSettings::default()).unwrap();
    assert!(derived.is_acceptance());
}

#[test]
fn a_block_without_a_gradient_is_accepted_by_a_check_of_its_values() {
    let block = constant_block();
    let report = check_block(&block, &mut reference_ops, &CheckSettings::default()).unwrap();
    assert!(report.is_acceptance());
}
