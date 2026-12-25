//! "Create variant": copies of formula and script blocks with their origin, the honest
//! answer for native blocks, comparing, resetting and discarding.

mod common;

use common::*;
use easylabs_api::{BlockKind, Registry};
use easylabs_blocks::{
    Editability, LineChange, OriginKind, Original, Replica, Replicas, SourceLanguage, Trust,
    create_variant, discard_variant, editability, reset_variant, write_source,
};
use easylabs_ir::{BlockId, fingerprint};

const LEAKY: &str =
    "param slope = 0.2  # The slope for negative inputs.\nrelu(x) - slope * relu(-x)\n";

#[test]
fn a_native_block_has_no_source_to_change_and_says_so() {
    let native = native_optimizer("std.momentum");
    let error = Original::from_block(&native, "easylabs 0.1.0-dev.0")
        .expect_err("a native block has no editable source");
    assert_eq!(error.code(), "EL-BLOCKS-016");
    assert!(error.to_string().contains("std.momentum"), "{error}");
    assert_eq!(
        editability(&native.spec, &Replicas::new()),
        Editability::RustOnly
    );
}

#[test]
fn a_native_block_with_a_script_replica_offers_it_as_a_starting_point() {
    let project = TempProject::new("replica");
    let native = native_optimizer("std.momentum");
    let mut replicas = Replicas::new();
    replicas.add(Replica {
        block: BlockId::new("std.momentum"),
        source: easylabs_script::examples::MOMENTUM.to_owned(),
        note: "Behaves like the native optimizer; the native one is faster.".to_owned(),
    });
    assert_eq!(
        editability(&native.spec, &replicas),
        Editability::ScriptReplica
    );
    let replica = replicas.get(&BlockId::new("std.momentum")).unwrap();
    let original = Original::from_replica(&native, replica, "easylabs 0.1.0-dev.0").unwrap();
    assert_eq!(original.how, OriginKind::Replica);
    assert_eq!(original.language, SourceLanguage::Script);

    let mut registry = Registry::new();
    registry.register(native).unwrap();
    let manifest = create_variant(
        &project.root,
        &original,
        &BlockId::new("my.momentum"),
        &limits(),
        &registry,
    )
    .unwrap()
    .manifest;
    let origin = manifest.origin.unwrap();
    assert_eq!(origin.how, OriginKind::Replica);
    assert_eq!(origin.block, BlockId::new("std.momentum"));
    let blocks = project.load_reference(&Trust::Own);
    assert!(
        blocks.blocks()[0].state.is_usable(),
        "{:?}",
        blocks.blocks()[0].state
    );
}

#[test]
fn a_variant_of_a_project_formula_leaves_the_original_as_it_was() {
    let project = TempProject::new("formula-variant");
    create(
        &project,
        &new_block("my.leaky", BlockKind::Layer, SourceLanguage::Formula, LEAKY),
    );
    let before_description = project.read("blocks/my.leaky.block.json");
    let original = Original::from_project(&project.root, &BlockId::new("my.leaky"), &limits())
        .expect("a formula of the project can be copied");
    assert_eq!(original.how, OriginKind::Variant);
    let manifest = create_variant(
        &project.root,
        &original,
        &BlockId::new("my.leaky2"),
        &limits(),
        &Registry::new(),
    )
    .unwrap()
    .manifest;
    assert_eq!(manifest.source.file, "my.leaky2.formula");
    assert_eq!(project.read("blocks/my.leaky2.formula"), LEAKY);

    let changed = LEAKY.replace("0.2", "0.1");
    write_source(
        &project.root,
        &BlockId::new("my.leaky2"),
        &changed,
        &version_in(&project.root, &BlockId::new("my.leaky2"), &limits()),
        &limits(),
    )
    .unwrap();
    assert_eq!(project.read("blocks/my.leaky.formula"), LEAKY);
    assert_eq!(
        project.read("blocks/my.leaky.block.json"),
        before_description
    );

    let blocks = project.load(&Trust::Own);
    assert_eq!(blocks.blocks().len(), 2);
    for block in blocks.blocks() {
        assert!(block.state.is_usable(), "{}: {:?}", block.id, block.state);
    }
    let variant = blocks.get(&BlockId::new("my.leaky2")).unwrap();
    let param = &variant.manifest.as_ref().unwrap().params[0];
    assert_eq!(
        param.default,
        Some(easylabs_ir::ParamValue::Float(0.1)),
        "the description follows the formula"
    );

    let changed = compare(&project, &BlockId::new("my.leaky2"), &Registry::new()).unwrap();
    assert!(!changed.is_original());
    let lines = &changed.diff.lines;
    let kinds: Vec<LineChange> = lines.iter().map(|line| line.change).collect();
    assert_eq!(
        kinds,
        vec![LineChange::Removed, LineChange::Added, LineChange::Same]
    );

    reset_variant(
        &project.root,
        &BlockId::new("my.leaky2"),
        &version_in(&project.root, &BlockId::new("my.leaky2"), &limits()),
        &limits(),
    )
    .unwrap();
    assert_eq!(project.read("blocks/my.leaky2.formula"), LEAKY);
    assert!(
        compare(&project, &BlockId::new("my.leaky2"), &Registry::new())
            .unwrap()
            .is_original()
    );
    let blocks = project.load(&Trust::Own);
    assert!(
        blocks
            .get(&BlockId::new("my.leaky2"))
            .unwrap()
            .state
            .is_usable()
    );
}

#[test]
fn a_variant_needs_an_id_that_is_free_in_the_project_and_in_the_registry() {
    let project = TempProject::new("taken");
    create(
        &project,
        &new_block("my.leaky", BlockKind::Layer, SourceLanguage::Formula, LEAKY),
    );
    let original =
        Original::from_project(&project.root, &BlockId::new("my.leaky"), &limits()).unwrap();
    let mut registry = Registry::new();
    registry.register(native_optimizer("std.momentum")).unwrap();
    for taken in ["my.leaky", "std.momentum"] {
        let error = create_variant(
            &project.root,
            &original,
            &BlockId::new(taken),
            &limits(),
            &registry,
        )
        .expect_err("the id is taken");
        assert_eq!(error.code(), "EL-BLOCKS-019", "{taken}");
    }
    let error = create_variant(
        &project.root,
        &original,
        &BlockId::new("not ok"),
        &limits(),
        &registry,
    )
    .expect_err("the id is not an identifier");
    assert_eq!(error.code(), "EL-BLOCKS-004");
}

#[test]
fn only_a_variant_can_be_compared_reset_or_discarded() {
    let project = TempProject::new("not-a-variant");
    create(
        &project,
        &new_block("my.leaky", BlockKind::Layer, SourceLanguage::Formula, LEAKY),
    );
    let id = BlockId::new("my.leaky");
    for error in [
        compare(&project, &id, &Registry::new()).map(|_| ()),
        reset_variant(
            &project.root,
            &id,
            &version_in(&project.root, &id, &limits()),
            &limits(),
        ),
        discard_variant(
            &project.root,
            &id,
            &version_in(&project.root, &id, &limits()),
            &limits(),
        ),
    ] {
        assert_eq!(error.expect_err("not a variant").code(), "EL-BLOCKS-017");
    }
    assert!(project.exists("blocks/my.leaky.formula"));
    let missing = BlockId::new("my.missing");
    assert_eq!(
        discard_variant(
            &project.root,
            &missing,
            &version_in(&project.root, &missing, &limits()),
            &limits()
        )
        .unwrap_err()
        .code(),
        "EL-BLOCKS-015"
    );
}

#[test]
fn a_changed_copy_of_the_original_is_noticed() {
    let project = TempProject::new("start-changed");
    create(
        &project,
        &new_block("my.leaky", BlockKind::Layer, SourceLanguage::Formula, LEAKY),
    );
    let original =
        Original::from_project(&project.root, &BlockId::new("my.leaky"), &limits()).unwrap();
    let manifest = create_variant(
        &project.root,
        &original,
        &BlockId::new("my.leaky2"),
        &limits(),
        &Registry::new(),
    )
    .unwrap()
    .manifest;
    let origin = manifest.origin.unwrap();
    assert_eq!(origin.sha256, fingerprint(LEAKY.as_bytes()));
    assert_eq!(origin.start_sha256, origin.sha256);
    project.write(&format!("blocks/{}", origin.start_file), "relu(x)");
    let error = compare(&project, &BlockId::new("my.leaky2"), &Registry::new()).unwrap_err();
    assert_eq!(error.code(), "EL-BLOCKS-018");
}
