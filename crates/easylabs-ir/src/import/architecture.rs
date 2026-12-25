//! The format `studio-architecture-a01`: a model as a list of layers.

use super::{
    ImportError, decode,
    tensor_graph::{self, TensorGraph, TensorNode},
};
use crate::{Graph, ParamValue};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

pub(super) const FORMAT: &str = "studio-architecture-a01";

/// The name of the token input the chain starts with.
const TOKEN_INPUT: &str = "tokens";

/// A file of the format.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Architecture {
    schema: String,
    name: String,
    vocab: u64,
    context: u64,
    training: Training,
    layers: Vec<Layer>,
}

/// The training settings of a file. They are read so that a file with other fields is
/// refused; a graph has no place for them.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Training {
    steps: u64,
    batch: u64,
    seed: u64,
    lr: f64,
    optimizer: String,
}

/// One layer of a file.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Layer {
    #[serde(rename = "type")]
    kind: String,
    options: BTreeMap<String, ParamValue>,
}

pub(super) fn import(value: &Value) -> Result<Graph, ImportError> {
    let file: Architecture = decode(FORMAT, value)?;
    let mut nodes = vec![TensorNode {
        id: TOKEN_INPUT.to_owned(),
        op: "input_ids".to_owned(),
        inputs: Vec::new(),
        options: BTreeMap::new(),
    }];
    let mut previous = TOKEN_INPUT.to_owned();
    for (position, layer) in file.layers.into_iter().enumerate() {
        let id = format!("layer_{:02}", position + 1);
        nodes.push(TensorNode {
            id: id.clone(),
            op: layer.kind,
            inputs: vec![previous],
            options: layer.options,
        });
        previous = id;
    }
    let chain = TensorGraph {
        schema: file.schema,
        batch: file.training.batch,
        context: file.context,
        vocab: file.vocab,
        nodes,
        output: previous,
    };
    tensor_graph::convert(chain, FORMAT, file.name)
}
