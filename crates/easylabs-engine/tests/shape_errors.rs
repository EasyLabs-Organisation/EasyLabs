//! Burn ends the program on a tensor of the wrong shape, so every standard block checks its
//! inputs before anything is computed. One faulty graph per kind of block: each is refused
//! with a code and the name of the node, and nothing crashes.

mod common;

use common::{Setup, Task, VOCAB, mlp, named, node_after, transformer_block};
use easylabs_api::{Batch, HostTensor, HostValues, Session, TARGET};
use easylabs_ir::{DType, DeviceChoice, Graph, ParamValue, PortRef, TensorType};

/// The code and the message with which preparing `setup` is refused.
fn refusal(setup: &Setup) -> (&'static str, String) {
    match setup.compile(DeviceChoice::Cpu) {
        Ok(_) => panic!("the graph \"{}\" was accepted", setup.graph.name),
        Err(error) => (error.code(), error.to_string()),
    }
}

/// The output `out` of `node`.
fn out_of(node: &str) -> PortRef {
    PortRef {
        node: node.into(),
        port: "out".to_owned(),
    }
}

/// `graph` with a node `bad` of `block` that reads the output of `from`.
fn with_bad_node(graph: Graph, block: &str, from: &str, params: &[(&str, ParamValue)]) -> Setup {
    let mut graph = graph;
    graph.nodes.push(node_after("bad", block, from, params));
    Setup::new(graph)
}

/// Requires the refusal of `setup` to be a shape error of the node `bad` that says `detail`.
fn assert_refused_at_bad(setup: &Setup, detail: &str) {
    let (code, message) = refusal(setup);
    assert_eq!(code, "EL-API-237", "{message}");
    assert!(message.contains("node \"bad\""), "{message}");
    assert!(message.contains(detail), "{message}");
}

#[test]
fn every_layer_that_needs_features_refuses_token_ids_with_its_node() {
    let layers: [(&str, &[(&str, ParamValue)]); 8] = [
        ("std.position", &[("context", ParamValue::Int(16))]),
        ("std.linear", &[("width", ParamValue::Int(8))]),
        ("std.attention", &[("heads", ParamValue::Int(2))]),
        ("std.ffn", &[]),
        ("std.layernorm", &[]),
        ("std.rmsnorm", &[]),
        ("std.gelu", &[]),
        ("std.head", &[("vocab", ParamValue::Int(32))]),
    ];
    for (block, params) in layers {
        let setup = with_bad_node(mlp(), block, "ids", params);
        let (code, message) = refusal(&setup);
        assert_eq!(code, "EL-API-237", "{block}: {message}");
        assert!(message.contains("node \"bad\""), "{block}: {message}");
        assert!(
            message.contains("holds i64 values, f32 is needed"),
            "{block}: {message}"
        );
    }
}

#[test]
fn the_embedding_refuses_features_with_its_node() {
    let setup = with_bad_node(
        mlp(),
        "std.embedding",
        "emb",
        &[
            ("vocab", ParamValue::Int(32)),
            ("width", ParamValue::Int(8)),
        ],
    );
    assert_refused_at_bad(&setup, "token ids (i64) are needed");
}

#[test]
fn the_token_input_refuses_numbers_that_are_not_token_ids_with_its_node() {
    let mut setup = Setup::new(mlp());
    setup.batch.insert(
        "ids".to_owned(),
        TensorType {
            dtype: DType::F32,
            shape: vec![named("batch"), named("seq")],
        },
    );
    let (code, message) = refusal(&setup);
    assert_eq!(code, "EL-API-237", "{message}");
    assert!(message.contains("node \"ids\""), "{message}");
    assert!(
        message.contains("holds f32 values, i64 is needed"),
        "{message}"
    );
}

#[test]
fn the_sum_refuses_terms_of_different_widths_and_token_ids_with_its_node() {
    let mut graph = mlp();
    graph.nodes.push(node_after("bad", "std.add", "l1", &[]));
    if let Some(node) = graph.nodes.last_mut() {
        node.inputs.clear();
        node.inputs.insert("a".to_owned(), out_of("l1"));
        node.inputs.insert("b".to_owned(), out_of("l2"));
    }
    assert_refused_at_bad(
        &Setup::new(graph.clone()),
        "[batch, seq, 64] and [batch, seq, 32]",
    );

    if let Some(node) = graph.nodes.last_mut() {
        node.inputs.insert("b".to_owned(), out_of("ids"));
    }
    assert_refused_at_bad(&Setup::new(graph), "holds i64 values, f32 is needed");
}

#[test]
fn attention_refuses_a_width_its_heads_cannot_share_with_its_node() {
    let setup = with_bad_node(
        transformer_block(),
        "std.attention",
        "ln1",
        &[("heads", ParamValue::Int(3))],
    );
    assert_refused_at_bad(&setup, "3 heads");
}

#[test]
fn the_loss_refuses_a_prediction_that_is_not_scores_with_its_place() {
    let mut setup = Setup::new(mlp());
    setup.graph.outputs = vec![out_of("ids")];
    let (code, message) = refusal(&setup);
    assert_eq!(code, "EL-API-216", "{message}");
    assert!(
        message.starts_with("the loss of the recipe cannot be used: "),
        "{message}"
    );
    assert!(message.contains("token ids"), "{message}");
}

/// A batch of the task with one token id replaced by `token` in the field `field`.
fn batch_with(field: &str, token: i64) -> Batch {
    let mut batch = Task::new(17).next_batch();
    let tensor = &batch[field];
    let shape = tensor.shape().to_vec();
    let mut values = match tensor.values() {
        HostValues::I64(values) => values.clone(),
        HostValues::F32(_) => panic!("token ids are whole numbers"),
    };
    values[5] = token;
    batch.insert(field.to_owned(), HostTensor::i64(shape, values).unwrap());
    batch
}

/// The code and the message of the error that ends the first step of `setup` on `batch`;
/// the session stays at step 0.
fn step_error(setup: &Setup, batch: &Batch) -> (&'static str, String) {
    let mut session: Box<dyn Session> = setup.cpu();
    let error = session.train_step(batch).unwrap_err();
    assert_eq!(session.steps_done(), 0);
    (error.code(), error.to_string())
}

#[test]
fn values_and_lengths_only_a_batch_reveals_are_refused_with_the_node_while_training() {
    // A token beyond the vocabulary.
    let setup = Setup::new(mlp());
    let (code, message) = step_error(&setup, &batch_with("ids", VOCAB as i64 + 8));
    assert_eq!(code, "EL-API-403", "{message}");
    assert!(message.starts_with("node \"ids\": "), "{message}");
    assert!(
        message.contains("the vocabulary has 32 entries"),
        "{message}"
    );

    // A target beyond the scores of the model.
    let (code, message) = step_error(&setup, &batch_with(TARGET, VOCAB as i64 + 8));
    assert_eq!(code, "EL-API-403", "{message}");
    assert!(message.starts_with("the loss of the recipe: "), "{message}");

    // Sequences longer than the table of positions: the type of the batch allows any
    // length, so only the batch shows it.
    let mut graph = transformer_block();
    for node in &mut graph.nodes {
        if node.id.as_str() == "pos" {
            node.params.insert("context".to_owned(), ParamValue::Int(8));
        }
    }
    let setup = Setup::new(graph);
    let (code, message) = step_error(&setup, &Task::new(17).next_batch());
    assert_eq!(code, "EL-API-403", "{message}");
    assert!(message.starts_with("node \"pos\": "), "{message}");
    assert!(
        message.contains("sequences of 16 positions, the context of the model is 8"),
        "{message}"
    );
}

#[test]
fn a_batch_whose_fields_disagree_is_refused_before_any_block_computes() {
    let setup = Setup::new(mlp());
    let mut batch = Task::new(17).next_batch();
    batch.insert(
        TARGET.to_owned(),
        HostTensor::i64(vec![8, 15], vec![0; 8 * 15]).unwrap(),
    );
    let (code, message) = step_error(&setup, &batch);
    assert_eq!(code, "EL-API-402", "{message}");
    assert!(message.contains("\"target\""), "{message}");

    let mut batch = Task::new(17).next_batch();
    batch.insert(
        "ids".to_owned(),
        HostTensor::f32(vec![8, 16], vec![0.0; 8 * 16]).unwrap(),
    );
    let (code, message) = step_error(&setup, &batch);
    assert_eq!(code, "EL-API-402", "{message}");
    assert!(message.contains("\"ids\""), "{message}");
}
