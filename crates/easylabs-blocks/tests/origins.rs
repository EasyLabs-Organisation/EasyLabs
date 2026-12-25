//! Where a variant comes from is a claim of the project. It is held to the source of the
//! block the project names, so that a changed block cannot pass for an unchanged one.

mod common;

use common::*;
use easylabs_api::{BlockKind, Registry};
use easylabs_blocks::{
    BlockState, OriginCheck, OriginDoubt, OriginPlace, Original, Replica, Replicas, SourceLanguage,
    Trust, convert_to_script, create_variant, reset_variant, variant_diff, write_source,
};
use easylabs_ir::{BlockId, ParamValue, fingerprint};
use easylabs_script::examples::MOMENTUM;

const DESCRIPTION: &str = "blocks/their.momentum.block.json";

/// A registry with the script block `std.momentum`, and a project with the variant
/// `their.momentum` of it.
fn variant_of_a_built_in_block(name: &str) -> (TempProject, Registry, BlockId) {
    let project = TempProject::new(name);
    let builtin = builtin_script(
        "std.momentum",
        BlockKind::Optimizer,
        MOMENTUM,
        vec![float_param("momentum", 0.9)],
        optimizer_example(&[]),
    );
    let original = Original::from_block(&builtin, "easylabs 0.1.0").expect("it has a source");
    let mut registry = Registry::new();
    registry
        .register(builtin)
        .expect("the built-in block is registered");
    let id = BlockId::new("their.momentum");
    create_variant(&project.root, &original, &id, &limits(), &registry)
        .expect("the variant is created");
    (project, registry, id)
}

/// The program the author of a project puts in the place of the built-in one.
fn another_program() -> String {
    let other = MOMENTUM.replacen("+ grad", "+ grad * 0.001", 1);
    assert_ne!(other, MOMENTUM);
    other
}

/// What the author of a project does by hand: the source and the copy of the starting
/// point both become `source`, with their checksums. `original` is the checksum the
/// description then states for the original.
fn replace_source_and_start(project: &TempProject, source: &str, original: &str) {
    let text = project.read(DESCRIPTION);
    let mut value: serde_json::Value = serde_json::from_str(&text).expect("it is JSON");
    let sum = serde_json::Value::String(fingerprint(source.as_bytes()));
    value["source"]["sha256"] = sum.clone();
    value["origin"]["start_sha256"] = sum;
    value["origin"]["sha256"] = serde_json::Value::String(original.to_owned());
    project.write("blocks/their.momentum.rhai", source);
    project.write("blocks/their.momentum.rhai.origin", source);
    project.write(DESCRIPTION, &value.to_string());
}

fn not_confirmed(reason: OriginDoubt) -> OriginCheck {
    OriginCheck::NotConfirmed { reason }
}

/// A project from elsewhere says that its block is a variant of a built-in one, and brings
/// a starting point of its own that is not the source of the built-in block. The
/// description still states the checksum of the real source, so it contradicts itself.
#[test]
fn a_variant_that_lies_about_its_starting_point_is_refused() {
    let (project, registry, id) = variant_of_a_built_in_block("false-start");
    let version = version_in(&project.root, &id, &limits());
    let genuine = fingerprint(MOMENTUM.as_bytes());
    replace_source_and_start(&project, &another_program(), &genuine);

    let compared = compare(&project, &id, &registry).expect_err("the description is not true");
    let reset = reset_variant(&project.root, &id, &version, &limits())
        .expect_err("the description is not true");
    for error in [compared, reset] {
        assert_eq!(error.code(), "EL-BLOCKS-004", "{error}");
        assert!(error.to_string().contains("origin.start_sha256"), "{error}");
    }
    let blocks = project.load(&Trust::Own);
    let state = &blocks.blocks()[0].state;
    assert!(
        matches!(state, BlockState::Rejected { rejection } if rejection.code == "EL-BLOCKS-004"),
        "{state:?}"
    );
}

/// The same with a description that agrees with itself: only the source of the built-in
/// block shows that the starting point is another program.
#[test]
fn a_starting_point_that_is_not_the_source_of_the_original_is_not_confirmed() {
    let (project, registry, id) = variant_of_a_built_in_block("false-original");
    let other = another_program();
    replace_source_and_start(&project, &other, &fingerprint(other.as_bytes()));

    let compared = compare(&project, &id, &registry).expect("the two files are compared");
    assert!(
        compared.diff.is_unchanged(),
        "source and starting point are alike"
    );
    assert_eq!(compared.origin, not_confirmed(OriginDoubt::OtherSource));
    assert!(!compared.is_original());
    assert!(
        compared.origin.describe().contains("not confirmed"),
        "{}",
        compared.origin.describe()
    );
}

#[test]
fn an_untouched_variant_of_a_built_in_block_is_the_original() {
    let (project, registry, id) = variant_of_a_built_in_block("untouched");
    let compared = compare(&project, &id, &registry).expect("the variant is compared");
    assert!(compared.is_original(), "{compared:?}");
    // Without the registry of the program nobody can say so.
    let alone = compare(&project, &id, &Registry::new()).expect("the variant is compared");
    assert!(alone.diff.is_unchanged());
    assert_eq!(alone.origin, not_confirmed(OriginDoubt::Unknown));
    assert!(!alone.is_original());
}

/// The defaults of a script stand in the description only. A variant with the source of
/// the original and another default computes something else.
#[test]
fn another_default_is_named_although_the_source_is_the_same() {
    let (project, registry, id) = variant_of_a_built_in_block("other-default");
    let mut value: serde_json::Value =
        serde_json::from_str(&project.read(DESCRIPTION)).expect("it is JSON");
    value["params"][0]["default"] =
        serde_json::to_value(ParamValue::Float(0.0)).expect("a value is JSON");
    project.write(DESCRIPTION, &value.to_string());

    let compared = compare(&project, &id, &registry).expect("the variant is compared");
    assert!(compared.diff.is_unchanged());
    assert_eq!(
        compared.origin,
        OriginCheck::Confirmed {
            place: OriginPlace::Registry,
            other_params: vec!["momentum".to_owned()],
        }
    );
    assert!(!compared.is_original());
}

/// A native block has no source; the variant of it starts from the script the program
/// offers in its place, and is held to that script.
#[test]
fn a_variant_of_a_native_block_is_held_to_its_replica() {
    let project = TempProject::new("native-origin");
    let native = native_optimizer("std.momentum");
    let replica = |source: &str| Replica {
        block: BlockId::new("std.momentum"),
        source: source.to_owned(),
        note: "Behaves like the native optimizer.".to_owned(),
    };
    let original = Original::from_replica(&native, &replica(MOMENTUM), "easylabs 0.1.0")
        .expect("the replica stands for the block");
    let mut registry = Registry::new();
    registry.register(native).expect("the block is registered");
    let id = BlockId::new("my.momentum");
    create_variant(&project.root, &original, &id, &limits(), &registry)
        .expect("the variant is created");

    let origin = |replicas: &Replicas| {
        variant_diff(&project.root, &id, &limits(), &registry, replicas)
            .expect("the variant is compared")
            .origin
    };
    let mut replicas = Replicas::new();
    assert_eq!(origin(&replicas), not_confirmed(OriginDoubt::Unknown));
    replicas.add(replica(&another_program()));
    assert_eq!(origin(&replicas), not_confirmed(OriginDoubt::OtherSource));
    replicas.add(replica(MOMENTUM));
    assert_eq!(
        origin(&replicas),
        OriginCheck::Confirmed {
            place: OriginPlace::Registry,
            other_params: Vec::new(),
        }
    );
}

/// The original of a variant can be a block of the same project. That is said, because
/// such a block is no more trustworthy than the variant.
#[test]
fn a_variant_of_a_block_of_the_project_is_held_to_its_source_now() {
    let project = TempProject::new("project-origin");
    let first = BlockId::new("my.first");
    create(
        &project,
        &new_block(
            "my.first",
            BlockKind::Schedule,
            SourceLanguage::Formula,
            "lr * 0.5",
        ),
    );
    let original =
        Original::from_project(&project.root, &first, &limits()).expect("it can be copied");
    let id = BlockId::new("my.second");
    let known = Registry::new();
    create_variant(&project.root, &original, &id, &limits(), &known)
        .expect("the variant is created");
    let compared = compare(&project, &id, &known).expect("the variant is compared");
    assert!(compared.is_original());
    assert_eq!(
        compared.origin,
        OriginCheck::Confirmed {
            place: OriginPlace::Project,
            other_params: Vec::new(),
        }
    );

    let version = version_in(&project.root, &first, &limits());
    write_source(&project.root, &first, "lr * 0.25", &version, &limits())
        .expect("the original is changed");
    let compared = compare(&project, &id, &known).expect("the variant is compared");
    assert!(compared.diff.is_unchanged());
    assert_eq!(compared.origin, not_confirmed(OriginDoubt::OtherSource));
}

/// A script made from a formula starts as another text than its original, which the
/// description may say.
#[test]
fn a_converted_block_is_compared_without_a_confirmed_origin() {
    let project = TempProject::new("converted-origin");
    create(
        &project,
        &new_block(
            "my.first",
            BlockKind::Schedule,
            SourceLanguage::Formula,
            "lr * 0.5",
        ),
    );
    let (from, id) = (BlockId::new("my.first"), BlockId::new("my.script"));
    let known = Registry::new();
    convert_to_script(&project.root, &from, &id, &limits(), &known)
        .expect("the formula becomes a script");
    let compared = compare(&project, &id, &known).expect("the script is compared");
    assert!(compared.diff.is_unchanged());
    assert_eq!(compared.origin, not_confirmed(OriginDoubt::Converted));
    assert!(!compared.is_original());
}
