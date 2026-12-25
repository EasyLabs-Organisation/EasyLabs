//! The two ways through the crate from start to end, in a project folder on disk.

mod common;

use common::*;
use easylabs_api::{BlockKind, GradientCheck, Ops, RefOps, Registry};
use easylabs_blocks::{
    BlockState, LineChange, OriginCheck, OriginPlace, Original, SourceLanguage, Trust, ValueCheck,
    create_variant, discard_variant, write_source,
};
use easylabs_ir::{BlockId, BlockUse, ParamValue, fingerprint};
use std::collections::BTreeMap;

const MSE: &str = "# The mean of the squared differences.\nmean(square(pred - target))\n";

#[test]
fn a_formula_loss_is_created_loaded_accepted_and_used_like_a_built_in_block() {
    let project = TempProject::new("formula-loss");
    let mut block = new_block("my.mse", BlockKind::Loss, SourceLanguage::Formula, MSE);
    block.example = Some(comparison_example());
    create(&project, &block);

    assert!(project.exists("blocks/my.mse.block.json"));
    assert_eq!(project.read("blocks/my.mse.formula"), MSE);

    let blocks = project.load(&Trust::Own);
    let loaded = blocks
        .get(&BlockId::new("my.mse"))
        .expect("the block is listed");
    assert_eq!(
        loaded.state,
        BlockState::Accepted {
            gradient: GradientCheck::Passed { points: 3 },
            values: ValueCheck::Recomputed,
        }
    );
    assert_eq!(loaded.source.as_deref(), Some(MSE));

    let mut registry = Registry::new();
    registry
        .register(native_optimizer("std.momentum"))
        .expect("the built-in block is registered");
    let report = blocks.register_into(&mut registry);
    assert_eq!(report.registered, vec![BlockId::new("my.mse")]);
    assert!(report.refused.is_empty());

    let use_ = BlockUse {
        id: BlockId::new("my.mse"),
        params: BTreeMap::new(),
    };
    let mut loss = registry.loss(&use_).expect("the recipe can use the block");
    let mut ops = RefOps::new(0);
    let prediction = ops.tensor_f32(&[2], &[1.0, 3.0]).unwrap();
    let target = ops.tensor_f32(&[2], &[0.0, 1.0]).unwrap();
    let value = loss.loss(&mut ops, prediction, target).unwrap();
    assert_eq!(ops.read(value).unwrap(), vec![2.5]);
    let spec = registry.get(&BlockId::new("my.mse")).unwrap();
    assert_eq!(
        spec.spec.source,
        easylabs_api::Source::Formula(MSE.to_owned())
    );

    let sources = blocks
        .run_sources(
            &registry,
            &[BlockId::new("my.mse"), BlockId::new("std.momentum")],
        )
        .expect("the sources of the run are listed");
    assert_eq!(sources.len(), 1, "built-in blocks are pinned by the engine");
    assert_eq!(sources[0].id, BlockId::new("my.mse"));
    assert_eq!(sources[0].file, "blocks/my.mse.formula");
    assert_eq!(sources[0].sha256, fingerprint(MSE.as_bytes()));
}

#[test]
fn a_variant_of_a_script_optimizer_is_created_changed_compared_and_discarded() {
    let project = TempProject::new("optimizer-variant");
    let builtin = builtin_script(
        "std.momentum",
        BlockKind::Optimizer,
        easylabs_script::examples::MOMENTUM,
        vec![float_param("momentum", 0.9)],
        optimizer_example(&[]),
    );
    let mut registry = Registry::new();
    let original = Original::from_block(&builtin, "easylabs 0.1.0-dev.0")
        .expect("a script block has a source to copy");
    registry.register(builtin).unwrap();

    let manifest = create_variant(
        &project.root,
        &original,
        &BlockId::new("my.momentum"),
        &limits(),
        &registry,
    )
    .expect("the variant is created")
    .manifest;
    let origin = manifest
        .origin
        .clone()
        .expect("the variant knows its origin");
    assert_eq!(origin.block, BlockId::new("std.momentum"));
    assert_eq!(origin.version, "easylabs 0.1.0-dev.0");
    assert_eq!(
        origin.sha256,
        fingerprint(easylabs_script::examples::MOMENTUM.as_bytes())
    );
    assert_eq!(
        project.read("blocks/my.momentum.rhai"),
        easylabs_script::examples::MOMENTUM
    );
    let unchanged = compare(&project, &BlockId::new("my.momentum"), &registry).unwrap();
    assert!(unchanged.is_original(), "{unchanged:?}");

    let changed = easylabs_script::examples::MOMENTUM.replace(
        "velocity = velocity * setting(\"momentum\") + grad;",
        "velocity = velocity * setting(\"momentum\") + grad * 0.5;",
    );
    assert_ne!(changed, easylabs_script::examples::MOMENTUM);
    write_source(
        &project.root,
        &BlockId::new("my.momentum"),
        &changed,
        &version_in(&project.root, &BlockId::new("my.momentum"), &limits()),
        &limits(),
    )
    .expect("the source of the variant is written");

    let blocks = project.load_reference(&Trust::Own);
    let loaded = blocks.get(&BlockId::new("my.momentum")).unwrap();
    assert_eq!(
        loaded.state,
        BlockState::Accepted {
            gradient: GradientCheck::NotApplicable,
            values: ValueCheck::ConsistentOnly,
        }
    );
    let report = blocks.register_into(&mut registry);
    assert_eq!(report.registered, vec![BlockId::new("my.momentum")]);
    let registered = registry.get(&BlockId::new("my.momentum")).unwrap();
    assert_eq!(registered.spec.origin, Some(BlockId::new("std.momentum")));
    let use_ = BlockUse {
        id: BlockId::new("my.momentum"),
        params: BTreeMap::from([("momentum".to_owned(), ParamValue::Float(0.5))]),
    };
    assert!(registry.optimizer(&use_).is_ok());

    let compared = compare(&project, &BlockId::new("my.momentum"), &registry).unwrap();
    assert!(!compared.is_original());
    assert_eq!(
        compared.origin,
        OriginCheck::Confirmed {
            place: OriginPlace::Registry,
            other_params: Vec::new(),
        },
        "the starting point still is the built-in source"
    );
    let diff = compared.diff;
    let removed: Vec<_> = diff
        .lines
        .iter()
        .filter(|line| line.change == LineChange::Removed)
        .collect();
    let added: Vec<_> = diff
        .lines
        .iter()
        .filter(|line| line.change == LineChange::Added)
        .collect();
    assert_eq!(removed.len(), 1);
    assert_eq!(added.len(), 1);
    assert!(removed[0].text.ends_with("+ grad;"));
    assert!(added[0].text.ends_with("+ grad * 0.5;"));
    assert_eq!(removed[0].old_line, added[0].new_line);
    assert!(removed[0].old_line.is_some());

    discard_variant(
        &project.root,
        &BlockId::new("my.momentum"),
        &version_in(&project.root, &BlockId::new("my.momentum"), &limits()),
        &limits(),
    )
    .expect("the variant is discarded");
    assert!(!project.exists("blocks/my.momentum.block.json"));
    assert!(!project.exists("blocks/my.momentum.rhai"));
    let after = project.load_reference(&Trust::Own);
    assert!(after.blocks().is_empty());
}
