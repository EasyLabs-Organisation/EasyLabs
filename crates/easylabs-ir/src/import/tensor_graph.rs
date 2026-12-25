//! The format `easy-labs-tensor-graph-v1`: a graph of tensor operators.

use super::{ImportError, decode, names::NodeNames};
use crate::{BlockId, Graph, Node, ParamValue, PortRef, SCHEMA_VERSION, graph_error::preview};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

pub(super) const FORMAT: &str = "easy-labs-tensor-graph-v1";

/// The name a graph gets that has none in its file.
const GRAPH_NAME: &str = "Imported tensor graph";

/// The one output port every operator has.
const OUTPUT_PORT: &str = "out";

/// A file of the format.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct TensorGraph {
    pub(super) schema: String,
    pub(super) batch: u64,
    pub(super) context: u64,
    pub(super) vocab: u64,
    pub(super) nodes: Vec<TensorNode>,
    pub(super) output: String,
}

/// One operator of a file.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct TensorNode {
    pub(super) id: String,
    pub(super) op: String,
    pub(super) inputs: Vec<String>,
    pub(super) options: BTreeMap<String, ParamValue>,
}

/// A size the file states once for the whole graph and a block needs as its own parameter.
#[derive(Clone, Copy)]
enum GraphSize {
    Vocab,
    Context,
}

/// What an operator of the earlier format becomes.
struct Operator {
    /// The first part of the block id: `std` for a block the standard library has, `legacy`
    /// for an operator without one.
    library: &'static str,
    /// The names of the inputs, in the order the file lists them.
    inputs: &'static [&'static str],
    /// The sizes of the graph the block needs as parameters.
    sizes: &'static [GraphSize],
}

fn operator(name: &str) -> Option<Operator> {
    const ONE: &[&str] = &["x"];
    let (library, inputs, sizes): (_, &'static [&'static str], &'static [GraphSize]) = match name {
        "input_ids" => ("std", &[], &[GraphSize::Vocab, GraphSize::Context]),
        "embedding" | "head" => ("std", ONE, &[GraphSize::Vocab]),
        "position" => ("std", ONE, &[GraphSize::Context]),
        "linear" | "attention" | "ffn" | "layernorm" | "rmsnorm" | "gelu" => ("std", ONE, &[]),
        "add" => ("std", &["a", "b"], &[]),
        "gru" | "custom_activation" => ("legacy", ONE, &[]),
        _ => return None,
    };
    Some(Operator {
        library,
        inputs,
        sizes,
    })
}

pub(super) fn import(value: &Value) -> Result<Graph, ImportError> {
    convert(decode(FORMAT, value)?, FORMAT, GRAPH_NAME.to_owned())
}

/// Turns a decoded file into a graph called `name`. `format` is the format of the file the
/// graph came from, for messages.
pub(super) fn convert(
    file: TensorGraph,
    format: &'static str,
    name: String,
) -> Result<Graph, ImportError> {
    let malformed = |detail: String| ImportError::Malformed { format, detail };
    let size = |size: GraphSize| {
        let (name, value) = match size {
            GraphSize::Vocab => ("vocab", file.vocab),
            GraphSize::Context => ("context", file.context),
        };
        i64::try_from(value)
            .map(|value| (name, ParamValue::Int(value)))
            .map_err(|_| malformed(format!("\"{name}\" is too large")))
    };
    let mut names = NodeNames::default();
    let ids = file
        .nodes
        .iter()
        .map(|node| names.add(&node.id))
        .collect::<Result<Vec<_>, _>>()?;
    let mut nodes = Vec::with_capacity(file.nodes.len());
    for (node, id) in file.nodes.iter().zip(ids) {
        let Some(operator) = operator(&node.op) else {
            return Err(ImportError::UnsupportedOperator {
                node: preview(&node.id),
                operator: preview(&node.op),
            });
        };
        if node.inputs.len() != operator.inputs.len() {
            return Err(ImportError::WrongInputCount {
                node: preview(&node.id),
                operator: preview(&node.op),
                expected: operator.inputs.len(),
                found: node.inputs.len(),
            });
        }
        let mut inputs = BTreeMap::new();
        for (input, source) in operator.inputs.iter().zip(&node.inputs) {
            let source = PortRef {
                node: names.find(&node.id, source)?,
                port: OUTPUT_PORT.to_owned(),
            };
            inputs.insert((*input).to_owned(), source);
        }
        let mut params = node.options.clone();
        for graph_size in operator.sizes {
            let (name, value) = size(*graph_size)?;
            if params.insert(name.to_owned(), value).is_some() {
                let detail = format!(
                    "node \"{}\" has an option \"{name}\", which the file states for the whole graph",
                    preview(&node.id)
                );
                return Err(malformed(detail));
            }
        }
        nodes.push(Node {
            id,
            block: BlockId::new(format!("{}.{}", operator.library, node.op)),
            inputs,
            params,
        });
    }
    let output = PortRef {
        node: names.find("output", &file.output)?,
        port: OUTPUT_PORT.to_owned(),
    };
    Ok(Graph {
        schema_version: SCHEMA_VERSION,
        name,
        nodes,
        outputs: vec![output],
    })
}
