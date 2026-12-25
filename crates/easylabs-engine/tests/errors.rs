//! A graph or recipe that cannot run is refused when the session is prepared: with the
//! name of the node, a code, and no crash.

mod common;

use common::{Setup, block_use, mlp, node_after, transformer_block};
use easylabs_api::{EngineError, PlanError, Session};
use easylabs_ir::{DeviceChoice, Graph, Node, ParamValue, PortRef, SafetyProfile};

/// The code and the message with which the engine refuses to prepare `setup`.
fn refusal(setup: &Setup) -> (&'static str, String) {
    let result: Result<Box<dyn Session>, EngineError> = setup.compile(DeviceChoice::Cpu);
    match result {
        Ok(_) => panic!("the graph \"{}\" was accepted", setup.graph.name),
        Err(error) => (error.code(), error.to_string()),
    }
}

/// The reference graph with one node changed.
fn changed(graph: Graph, id: &str, change: impl FnOnce(&mut Node)) -> Setup {
    let mut graph = graph;
    let node = graph
        .nodes
        .iter_mut()
        .find(|node| node.id.as_str() == id)
        .unwrap();
    change(node);
    Setup::new(graph)
}

fn out_of(node: &str) -> PortRef {
    PortRef {
        node: node.into(),
        port: "out".to_owned(),
    }
}

#[test]
fn an_unknown_block_names_its_node() {
    let setup = changed(mlp(), "act", |node| node.block = "std.swish".into());
    let (code, message) = refusal(&setup);
    assert_eq!(code, "EL-API-211");
    assert_eq!(
        message,
        "node \"act\": the block \"std.swish\" is not known"
    );
}

#[test]
fn a_block_of_another_kind_in_a_graph_names_its_node() {
    let setup = changed(mlp(), "act", |node| node.block = "std.sgd".into());
    let (code, message) = refusal(&setup);
    assert_eq!(code, "EL-API-212");
    assert!(message.starts_with("node \"act\": "), "{message}");
}

#[test]
fn shapes_that_do_not_fit_name_the_node() {
    // 32 features cannot be split among 5 heads.
    let setup = changed(transformer_block(), "attn", |node| {
        node.params.insert("heads".to_owned(), ParamValue::Int(5));
    });
    let (code, message) = refusal(&setup);
    assert_eq!(code, "EL-API-237");
    assert!(message.contains("node \"attn\""), "{message}");
    assert!(message.contains("32 features"), "{message}");
    assert!(message.contains("5 heads"), "{message}");

    // The residual sum of 32 and 64 features.
    let mut graph = transformer_block();
    graph.nodes.push(node_after(
        "wide",
        "std.linear",
        "attn",
        &[("width", ParamValue::Int(64))],
    ));
    let setup = changed(graph, "res1", |node| {
        node.inputs.insert("b".to_owned(), out_of("wide"));
    });
    let (code, message) = refusal(&setup);
    assert_eq!(code, "EL-API-237");
    assert!(message.contains("node \"res1\""), "{message}");
    assert!(
        message.contains("[batch, seq, 32] and [batch, seq, 64]"),
        "{message}"
    );

    // Token ids where features are needed, and features where token ids are needed.
    let setup = changed(mlp(), "l1", |node| {
        node.inputs.insert("x".to_owned(), out_of("ids"));
    });
    let (code, message) = refusal(&setup);
    assert_eq!(code, "EL-API-237");
    assert!(message.contains("node \"l1\""), "{message}");
    assert!(
        message.contains("holds i64 values, f32 is needed"),
        "{message}"
    );
    let mut graph = mlp();
    graph.nodes.push(node_after(
        "again",
        "std.embedding",
        "emb",
        &[
            ("vocab", ParamValue::Int(32)),
            ("width", ParamValue::Int(8)),
        ],
    ));
    let (code, message) = refusal(&Setup::new(graph));
    assert_eq!(code, "EL-API-237");
    assert!(message.contains("node \"again\""), "{message}");

    // A sequence longer than the context of the model.
    let mut setup = changed(mlp(), "ids", |node| {
        node.params.insert("context".to_owned(), ParamValue::Int(8));
    });
    setup.batch.insert(
        "ids".to_owned(),
        easylabs_ir::TensorType {
            dtype: easylabs_ir::DType::I64,
            shape: vec![common::named("batch"), easylabs_ir::Dim::Fixed(16)],
        },
    );
    let (code, message) = refusal(&setup);
    assert_eq!(code, "EL-API-237");
    assert!(message.contains("node \"ids\""), "{message}");
    assert!(
        message.contains("16 tokens, the context of the model is 8"),
        "{message}"
    );
}

#[test]
fn a_cycle_names_its_nodes() {
    let setup = changed(mlp(), "l1", |node| {
        node.inputs.insert("x".to_owned(), out_of("l2"));
    });
    let (code, message) = refusal(&setup);
    assert_eq!(code, "EL-IR-112");
    for node in ["l1", "act", "l2"] {
        assert!(message.contains(node), "{message}");
    }
}

#[test]
fn a_missing_or_unknown_input_names_its_node() {
    let setup = changed(mlp(), "l2", |node| node.inputs.clear());
    let (code, message) = refusal(&setup);
    assert_eq!(code, "EL-API-232");
    assert!(message.contains("\"l2\""), "{message}");
    assert!(message.contains("\"x\""), "{message}");

    let setup = changed(mlp(), "l2", |node| {
        node.inputs.insert("y".to_owned(), out_of("act"));
    });
    let (code, message) = refusal(&setup);
    assert_eq!(code, "EL-API-231");
    assert!(message.contains("\"l2\""), "{message}");

    let setup = changed(mlp(), "l2", |node| {
        node.inputs.insert("x".to_owned(), out_of("nowhere"));
    });
    let (code, message) = refusal(&setup);
    assert_eq!(code, "EL-IR-109");
    assert!(
        message.contains("l2") && message.contains("nowhere"),
        "{message}"
    );

    let setup = changed(mlp(), "l2", |node| {
        node.inputs.insert(
            "x".to_owned(),
            PortRef {
                node: "act".into(),
                port: "left".to_owned(),
            },
        );
    });
    let (code, message) = refusal(&setup);
    assert_eq!(code, "EL-API-234");
    assert!(
        message.contains("\"l2\"") && message.contains("left"),
        "{message}"
    );

    // The token input reads the batch; a graph must not wire it.
    let mut graph = mlp();
    let mut second = graph.nodes[0].clone();
    second.id = "second".into();
    graph.nodes.push(second);
    let setup = changed(graph, "ids", |node| {
        node.inputs.insert("ids".to_owned(), out_of("second"));
    });
    assert_eq!(refusal(&setup).0, "EL-API-233");
}

#[test]
fn parameters_that_do_not_fit_name_the_node() {
    let setup = changed(mlp(), "l1", |node| {
        node.params.remove("width");
    });
    let (code, message) = refusal(&setup);
    assert_eq!(code, "EL-API-214");
    assert_eq!(
        message,
        "node \"l1\": the block \"std.linear\" needs the parameter \"width\""
    );

    let setup = changed(mlp(), "l1", |node| {
        node.params.insert("depth".to_owned(), ParamValue::Int(2));
    });
    assert_eq!(refusal(&setup).0, "EL-API-213");

    let setup = changed(mlp(), "l1", |node| {
        node.params
            .insert("width".to_owned(), ParamValue::Text("wide".to_owned()));
    });
    assert_eq!(refusal(&setup).0, "EL-API-215");

    let setup = changed(mlp(), "l1", |node| {
        node.params.insert("width".to_owned(), ParamValue::Int(0));
    });
    let (code, message) = refusal(&setup);
    assert_eq!(code, "EL-API-216");
    assert!(message.starts_with("node \"l1\": "), "{message}");
}

#[test]
fn a_batch_field_the_data_does_not_have_names_the_node() {
    let mut setup = Setup::new(mlp());
    setup.batch.remove("ids");
    let (code, message) = refusal(&setup);
    assert_eq!(code, "EL-API-236");
    assert!(message.contains("\"ids\""), "{message}");
}

#[test]
fn a_model_larger_than_the_profile_allows_is_refused() {
    let mut setup = changed(mlp(), "l1", |node| {
        node.params
            .insert("width".to_owned(), ParamValue::Int(4_000_000));
    });
    setup.limits = SafetyProfile::Learning.limits(&easylabs_ir::Hardware { memory_mib: 16_384 });
    let error = setup.compile(DeviceChoice::Cpu).err().unwrap();
    assert_eq!(error.code(), "EL-API-239");
    assert!(matches!(
        error,
        EngineError::Plan(PlanError::TooManyParameters { .. })
    ));
}

#[test]
fn the_blocks_of_the_recipe_are_checked_with_their_place() {
    let mut setup = Setup::new(mlp());
    setup.loss = block_use("std.focal", &[]);
    let (code, message) = refusal(&setup);
    assert_eq!(code, "EL-API-211");
    assert_eq!(
        message,
        "the loss of the recipe cannot be used: the block \"std.focal\" is not known"
    );

    let mut setup = Setup::new(mlp());
    setup.optimizer = block_use("std.cosine", &[("lr", ParamValue::Float(0.1))]);
    let (code, message) = refusal(&setup);
    assert_eq!(code, "EL-API-212");
    assert!(
        message.starts_with("the optimizer of the recipe cannot be used"),
        "{message}"
    );

    let mut setup = Setup::new(mlp());
    setup.schedule = block_use("std.constant", &[]);
    let (code, message) = refusal(&setup);
    assert_eq!(code, "EL-API-214");
    assert!(
        message.starts_with("the schedule of the recipe cannot be used"),
        "{message}"
    );

    // Scores against floating point targets: the cross entropy needs token ids.
    let mut setup = Setup::new(mlp());
    setup.batch.insert(
        "target".to_owned(),
        easylabs_ir::TensorType {
            dtype: easylabs_ir::DType::F32,
            shape: vec![common::named("batch"), common::named("seq")],
        },
    );
    let (code, message) = refusal(&setup);
    assert_eq!(code, "EL-API-216");
    assert!(
        message.starts_with("the loss of the recipe cannot be used"),
        "{message}"
    );

    let mut setup = Setup::new(mlp());
    setup.batch.remove("target");
    let (code, message) = refusal(&setup);
    assert_eq!(code, "EL-API-216");
    assert!(message.contains("no field \"target\""), "{message}");

    let mut setup = Setup::new(mlp());
    setup.graph.outputs.clear();
    let (code, message) = refusal(&setup);
    assert_eq!(code, "EL-API-216");
    assert!(message.contains("the graph has no output"), "{message}");
}
