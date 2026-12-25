//! The recipe a window starts with, and the learning rate of a recipe: it belongs to the
//! schedule, and never to the optimizer.

use easylabs_api::{BlockKind, BlockSpec, GradientCheck, ParamKind, ParamSpec};
use easylabs_ir::{BlockId, BlockUse, Hardware, Limits, ParamValue, SafetyProfile};
use easylabs_workbench::{
    Acceptance, BlockInfo, LearningRate, learning_rate, starting_recipe, with_learning_rate,
};
use std::collections::BTreeMap;

fn limits() -> Limits {
    SafetyProfile::Learning.limits(&Hardware { memory_mib: 8_192 })
}

fn block(id: &str, kind: BlockKind, params: Vec<ParamSpec>) -> BlockInfo {
    BlockInfo {
        spec: BlockSpec {
            params,
            ..BlockSpec::native(id, kind, "Name", "What it does.")
        },
        texts: None,
        acceptance: Acceptance::Passed {
            gradient: GradientCheck::NotApplicable,
            values: None,
        },
        file: None,
        refuses_tokens: false,
    }
}

fn needed_rate() -> ParamSpec {
    ParamSpec::required("lr", ParamKind::Float, "The learning rate.")
}

fn plain(id: &str) -> BlockUse {
    BlockUse {
        id: BlockId::new(id),
        params: BTreeMap::new(),
    }
}

#[test]
fn the_learning_rate_goes_to_the_schedule_and_never_to_the_optimizer() {
    let listed = [
        block("std.adamw", BlockKind::Optimizer, Vec::new()),
        block("std.constant", BlockKind::Schedule, vec![needed_rate()]),
    ];
    for blocks in [&listed[..], &[]] {
        let recipe = starting_recipe(&[], &limits(), blocks);
        assert!(recipe.optimizer.params.is_empty());
        assert_eq!(recipe.schedule.id, BlockId::new("std.constant"));
        assert_eq!(
            learning_rate(&recipe.schedule, blocks),
            LearningRate::Stated(0.01)
        );
    }
}

#[test]
fn the_standard_blocks_come_first_and_others_only_if_they_need_nothing_more() {
    let gamma = || ParamSpec::required("gamma", ParamKind::Float, "A number.");
    let mut failed = block("my.first", BlockKind::Loss, Vec::new());
    failed.acceptance = Acceptance::NotChecked;
    let mut blocks = vec![
        failed,
        block("my.focal", BlockKind::Loss, vec![gamma()]),
        block("my.plain", BlockKind::Loss, Vec::new()),
    ];
    let loss = |blocks: &[BlockInfo]| starting_recipe(&[], &limits(), blocks).loss.id;
    assert_eq!(loss(&blocks), BlockId::new("my.plain"));
    blocks.push(block("std.cross_entropy", BlockKind::Loss, Vec::new()));
    assert_eq!(loss(&blocks), BlockId::new("std.cross_entropy"));
}

#[test]
fn a_schedule_without_a_rate_or_with_its_own_gets_none_stated() {
    let none = [block("my.fixed", BlockKind::Schedule, Vec::new())];
    let recipe = starting_recipe(&[], &limits(), &none);
    assert!(recipe.schedule.params.is_empty());
    assert_eq!(
        learning_rate(&recipe.schedule, &none),
        LearningRate::Unknown
    );

    let own = ParamSpec::optional(
        "lr",
        ParamKind::Float,
        ParamValue::Float(0.2),
        "The learning rate.",
    );
    let own = [block("my.own", BlockKind::Schedule, vec![own])];
    let recipe = starting_recipe(&[], &limits(), &own);
    assert!(recipe.schedule.params.is_empty());
    let found = learning_rate(&recipe.schedule, &own);
    assert_eq!(found, LearningRate::Default(0.2));
    assert_eq!(found.value(), Some(0.2));
}

/// A recipe to start from has to start: a loss that cannot train with any data is not in it.
#[test]
fn a_loss_that_does_not_take_tokens_is_not_the_one_to_start_with() {
    let refusing = BlockInfo {
        refuses_tokens: true,
        ..block("my.squares", BlockKind::Loss, Vec::new())
    };
    let fitting = block("my.text", BlockKind::Loss, Vec::new());
    let both = [refusing.clone(), fitting];
    assert_eq!(
        starting_recipe(&[], &limits(), &both).loss,
        plain("my.text")
    );
    let recipe = starting_recipe(&[], &limits(), std::slice::from_ref(&refusing));
    assert_eq!(recipe.loss, plain("std.cross_entropy"));
}

#[test]
fn a_rate_that_is_needed_and_not_stated_is_missing() {
    let params = vec![needed_rate()];
    let blocks = [block("std.constant", BlockKind::Schedule, params)];
    let mut schedule = plain("std.constant");
    assert_eq!(learning_rate(&schedule, &blocks), LearningRate::Missing);
    // Nothing is known of the block: nothing is claimed.
    assert_eq!(learning_rate(&schedule, &[]), LearningRate::Unknown);
    schedule
        .params
        .insert("lr".to_owned(), ParamValue::Text("fast".to_owned()));
    assert_eq!(learning_rate(&schedule, &blocks), LearningRate::Missing);
    schedule.params.insert("lr".to_owned(), ParamValue::Int(1));
    assert_eq!(learning_rate(&schedule, &[]), LearningRate::Stated(1.0));
}

#[test]
fn another_rate_keeps_the_other_parameters() {
    let mut schedule = plain("std.cosine");
    schedule
        .params
        .insert("warmup".to_owned(), ParamValue::Int(3));
    let changed = with_learning_rate(&schedule, 0.5);
    assert_eq!(learning_rate(&changed, &[]), LearningRate::Stated(0.5));
    assert_eq!(changed.params["warmup"], ParamValue::Int(3));
    assert_eq!(changed.id, schedule.id);
}
