//! Entering the blocks of a project into a registry, and the sources a run records.

mod common;

use common::*;
use easylabs_api::{
    BlockKind, CheckCase, ExampleInput, Forward, InputSource, Ops, RefOps, Registry, Tensors,
};
use easylabs_blocks::{
    BlockState, ExampleFile, InputFile, Original, OutputFile, ParamFile, SourceLanguage, Trust,
    approval_fingerprint, create_block, create_variant, write_source,
};
use easylabs_ir::{BlockId, ParamValue, fingerprint};
use std::collections::BTreeMap;

#[test]
fn a_block_of_the_project_with_the_id_of_a_built_in_block_is_refused_and_the_others_entered() {
    let project = TempProject::new("conflict");
    create(
        &project,
        &new_block(
            "lib.relu",
            BlockKind::Layer,
            SourceLanguage::Formula,
            "relu(x)",
        ),
    );
    create(
        &project,
        &new_block(
            "my.tanh",
            BlockKind::Layer,
            SourceLanguage::Formula,
            "tanh(x)",
        ),
    );
    let blocks = project.load(&Trust::Own);
    let mut registry = Registry::new();
    let builtin = new_formula_layer("lib.relu", "relu(x)");
    registry.register(builtin).unwrap();

    let report = blocks.register_into(&mut registry);
    assert_eq!(report.registered, vec![BlockId::new("my.tanh")]);
    assert_eq!(report.refused.len(), 1);
    let (id, error) = &report.refused[0];
    assert_eq!(id, &BlockId::new("lib.relu"));
    assert_eq!(error.code(), "EL-BLOCKS-013");
    assert!(error.to_string().contains("lib.relu"), "{error}");
    assert_eq!(
        registry.get(&BlockId::new("lib.relu")).unwrap().spec.title,
        "Built-in relu",
        "the built-in block stays"
    );
}

/// In a list, `std.Relu` looks like the built-in `std.relu`, and `std.new` like a block
/// that ships with EasyLabs.
#[test]
fn no_block_is_created_in_the_family_of_the_built_in_ones() {
    let project = TempProject::new("reserved-new");
    let taken = Registry::new();
    let formula = |id: &str| new_block(id, BlockKind::Layer, SourceLanguage::Formula, "relu(x)");
    for id in ["std.Relu", "std.new", "STD.relu", "std."] {
        let error = create_block(&project.root, &formula(id), &limits(), &taken)
            .expect_err("the id is reserved");
        assert_eq!(error.code(), "EL-BLOCKS-033", "{id}: {error}");
    }
    for id in ["stdx.relu", "my.std.relu", "std"] {
        create(&project, &formula(id));
    }
    let original = Original::from_project(&project.root, &BlockId::new("stdx.relu"), &limits())
        .expect("the block can be copied");
    let error = create_variant(
        &project.root,
        &original,
        &BlockId::new("Std.relu"),
        &limits(),
        &taken,
    )
    .expect_err("the id is reserved");
    assert_eq!(error.code(), "EL-BLOCKS-033");
}

/// The files of a project can be written by hand, so such an id can come with a project.
/// The block can be read and copied, but not used.
#[test]
fn a_project_block_cannot_pass_for_a_built_in_one_by_its_id() {
    let project = TempProject::new("reserved-files");
    let mine = new_block(
        "my.relu",
        BlockKind::Layer,
        SourceLanguage::Formula,
        "x * 2.0",
    );
    create(&project, &mine);
    let text = project.read("blocks/my.relu.block.json");
    let mut value: serde_json::Value = serde_json::from_str(&text).expect("it is JSON");
    value["id"] = "std.Relu".into();
    value["source"]["file"] = "std.Relu.formula".into();
    project.write("blocks/std.Relu.block.json", &value.to_string());
    project.write("blocks/std.Relu.formula", "x * 2.0");

    let blocks = project.load(&Trust::Own);
    let id = BlockId::new("std.Relu");
    let loaded = blocks.get(&id).expect("the block is listed");
    assert!(
        matches!(&loaded.state, BlockState::Rejected { rejection } if rejection.code == "EL-BLOCKS-033"),
        "{:?}",
        loaded.state
    );
    assert_eq!(loaded.source.as_deref(), Some("x * 2.0"), "it can be read");

    let mut registry = Registry::new();
    registry
        .register(new_formula_layer("std.relu", "relu(x)"))
        .expect("the built-in block is registered");
    let report = blocks.register_into(&mut registry);
    assert_eq!(report.registered, vec![BlockId::new("my.relu")]);
    assert!(registry.get(&id).is_none());

    let original = Original::from_project(&project.root, &id, &limits())
        .expect("the block can be copied to an id of one's own");
    let own = BlockId::new("my.copy");
    create_variant(&project.root, &original, &own, &limits(), &registry)
        .expect("the variant is created");
}

/// A run that uses the built-in block is not kept from it by a block of the project that
/// has its id and is never used.
#[test]
fn a_block_in_the_family_of_the_built_in_ones_is_no_source_of_a_run() {
    let project = TempProject::new("reserved-run");
    let mine = new_block(
        "my.relu",
        BlockKind::Layer,
        SourceLanguage::Formula,
        "x * 2.0",
    );
    create(&project, &mine);
    let text = project.read("blocks/my.relu.block.json");
    let mut value: serde_json::Value = serde_json::from_str(&text).expect("it is JSON");
    value["id"] = "std.relu".into();
    value["source"]["file"] = "std.relu.formula".into();
    project.write("blocks/std.relu.block.json", &value.to_string());
    project.write("blocks/std.relu.formula", "x * 2.0");

    let mut registry = Registry::new();
    registry
        .register(new_formula_layer("std.relu", "relu(x)"))
        .expect("the built-in block is registered");
    let blocks = project.load(&Trust::Own);
    blocks.register_into(&mut registry);
    let used = [BlockId::new("my.relu"), BlockId::new("std.relu")];
    let sources = blocks
        .run_sources(&registry, &used)
        .expect("the built-in block needs no source");
    let ids: Vec<&str> = sources.iter().map(|source| source.id.as_str()).collect();
    assert_eq!(ids, ["my.relu"]);
}

#[test]
fn a_graph_can_use_a_layer_of_the_project_like_a_built_in_one() {
    let project = TempProject::new("graph");
    create(
        &project,
        &new_block(
            "my.tanh",
            BlockKind::Layer,
            SourceLanguage::Formula,
            "tanh(x)",
        ),
    );
    let blocks = project.load(&Trust::Own);
    let mut registry = Registry::new();
    blocks.register_into(&mut registry);
    let block = registry.get(&BlockId::new("my.tanh")).unwrap();
    assert_eq!(block.spec.inputs[0].name, "x");
    assert_eq!(block.spec.outputs[0].name, "out");
    assert!(block.build_layer(&Default::default()).is_ok());
}

#[test]
fn the_sources_of_a_run_name_every_used_block_of_the_project_with_its_checksum() {
    let project = TempProject::new("run-sources");
    create(
        &project,
        &new_block(
            "my.tanh",
            BlockKind::Layer,
            SourceLanguage::Formula,
            "tanh(x)",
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
    let blocks = project.load(&Trust::Own);
    let mut registry = Registry::new();
    blocks.register_into(&mut registry);
    let sources = blocks
        .run_sources(
            &registry,
            &[
                BlockId::new("my.tanh"),
                BlockId::new("my.relu"),
                BlockId::new("my.tanh"),
            ],
        )
        .unwrap();
    let listed: Vec<(&str, &str, &str)> = sources
        .iter()
        .map(|source| {
            (
                source.id.as_str(),
                source.file.as_str(),
                source.sha256.as_str(),
            )
        })
        .collect();
    let relu = fingerprint(b"relu(x)");
    let tanh = fingerprint(b"tanh(x)");
    assert_eq!(
        listed,
        vec![
            ("my.relu", "blocks/my.relu.formula", relu.as_str()),
            ("my.tanh", "blocks/my.tanh.formula", tanh.as_str()),
        ]
    );
    assert!(blocks.run_sources(&registry, &[]).unwrap().is_empty());
}

/// The parameters of a script and their defaults stand only in the description. Two runs
/// whose block computes something else must not record the same.
#[test]
fn a_run_records_everything_that_decides_what_a_block_computes() {
    let project = TempProject::new("run-record");
    let source = "fn infer(inputs) { #{ out: inputs.x } }\n\
                  fn forward(inputs, params) { #{ out: inputs.x * setting(\"factor\") } }\n";
    let mut block = new_block("my.scale", BlockKind::Layer, SourceLanguage::Script, source);
    block.params = vec![ParamFile::from(&float_param("factor", 2.0))];
    block.inputs = vec![InputFile {
        name: "x".to_owned(),
        summary: "The input.".to_owned(),
        from: InputSource::Node,
    }];
    block.outputs = vec![OutputFile {
        name: "out".to_owned(),
        summary: "The output.".to_owned(),
    }];
    block.example = Some(ExampleFile::from(&CheckCase {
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
    create(&project, &block);
    let id = BlockId::new("my.scale");
    // What a run records of the block, and what the block makes of the value 1.
    let record = || {
        let blocks = project.load(&Trust::Own);
        let mut registry = Registry::new();
        let report = blocks.register_into(&mut registry);
        let state = &blocks.blocks()[0].state;
        assert_eq!(report.registered, std::slice::from_ref(&id), "{state:?}");
        let mut sources = blocks
            .run_sources(&registry, std::slice::from_ref(&id))
            .expect("the sources are listed");
        let mut layer = registry
            .get(&id)
            .expect("the block is registered")
            .build_layer(&BTreeMap::new())
            .expect("a graph can use the block");
        let mut ops = RefOps::new(0);
        let x = ops.tensor_f32(&[1, 4], &[1.0; 4]).expect("a tensor");
        let call = Forward {
            inputs: &Tensors::one("x", x),
            params: &Tensors::new(),
            training: false,
        };
        let made = layer.forward(&mut ops, &call).expect("the layer runs");
        let out = made.get("out").expect("it has an output");
        let out = ops.read(out).expect("the values are read");
        (sources.remove(0), out[0])
    };

    let (before, first) = record();
    let description = project.read("blocks/my.scale.block.json");
    let recorded = before.entry();
    assert_eq!(recorded.id, id);
    assert_eq!(recorded.file, "blocks/my.scale.block.json");
    assert_eq!(recorded.sha256, fingerprint(description.as_bytes()));
    assert_eq!(before.file, "blocks/my.scale.rhai");
    assert_eq!(before.sha256, fingerprint(source.as_bytes()));
    assert_eq!(
        before.fingerprint,
        approval_fingerprint(description.as_bytes(), source.as_bytes())
    );

    let mut value: serde_json::Value = serde_json::from_str(&description).expect("it is JSON");
    value["params"][0]["default"] =
        serde_json::to_value(ParamValue::Float(3.0)).expect("a value is JSON");
    project.write("blocks/my.scale.block.json", &value.to_string());
    let (after, second) = record();
    assert_eq!(
        (first, second),
        (2.0, 3.0),
        "the block computes something else"
    );
    assert_eq!(before.sha256, after.sha256, "the source is the same");
    assert_ne!(before.entry(), after.entry());
    assert_ne!(before.fingerprint, after.fingerprint);

    // The entry pins the source too, because the description states its checksum.
    let doubled = source.replace("setting(\"factor\")", "setting(\"factor\") * 2.0");
    write_source(
        &project.root,
        &id,
        &doubled,
        &version_in(&project.root, &id, &limits()),
        &limits(),
    )
    .expect("the source is written");
    let (last, third) = record();
    assert_eq!(third, 6.0);
    assert_ne!(after.entry(), last.entry());
}

fn new_formula_layer(id: &str, source: &str) -> easylabs_api::Block {
    easylabs_formula::compile(source, BlockKind::Layer, &limits().formula)
        .unwrap()
        .into_block(id, "Built-in relu", "Keeps positive values.")
}

/// The registry keeps the built-in `lib.relu`, so the run sources must not name the
/// formula of the project, which the run does not use.
#[test]
fn a_run_never_names_a_source_the_registry_does_not_use() {
    let project = TempProject::new("run-conflict");
    create(
        &project,
        &new_block(
            "lib.relu",
            BlockKind::Layer,
            SourceLanguage::Formula,
            "tanh(x)",
        ),
    );
    let blocks = project.load(&Trust::Own);
    let mut registry = Registry::new();
    registry
        .register(new_formula_layer("lib.relu", "relu(x)"))
        .unwrap();
    let report = blocks.register_into(&mut registry);
    assert_eq!(report.refused.len(), 1);
    let named = blocks.run_sources(&registry, &[BlockId::new("lib.relu")]);
    assert!(
        !matches!(&named, Ok(sources) if sources.iter().any(|source| source.id.as_str() == "lib.relu")),
        "{named:?}"
    );
    assert_eq!(named.unwrap_err().code(), "EL-BLOCKS-026");

    // A registry without the block, or with an older version of it, does not do either.
    let empty = Registry::new();
    let error = blocks
        .run_sources(&empty, &[BlockId::new("lib.relu")])
        .unwrap_err();
    assert_eq!(error.code(), "EL-BLOCKS-026");
    let mut older = Registry::new();
    project.load(&Trust::Own).register_into(&mut older);
    write_source(
        &project.root,
        &BlockId::new("lib.relu"),
        "sigmoid(x)",
        &version_in(&project.root, &BlockId::new("lib.relu"), &limits()),
        &limits(),
    )
    .unwrap();
    let newer = project.load(&Trust::Own);
    let error = newer
        .run_sources(&older, &[BlockId::new("lib.relu")])
        .unwrap_err();
    assert_eq!(error.code(), "EL-BLOCKS-026");
    let mut current = Registry::new();
    newer.register_into(&mut current);
    let sources = newer
        .run_sources(&current, &[BlockId::new("lib.relu")])
        .unwrap();
    assert_eq!(sources[0].sha256, fingerprint(b"sigmoid(x)"));
}
