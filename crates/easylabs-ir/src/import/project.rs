//! The format `ai-studio-project-v1`: inputs, models and outputs joined by edges.

use super::{
    ImportError, decode,
    names::{NodeNames, import_name},
};
use crate::{
    BlockId, Graph, Node, NodeId, ParamValue, PortRef, SCHEMA_VERSION, graph_error::preview,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

pub(super) const FORMAT: &str = "ai-studio-project-v1";

/// The port an output node gives its value out on.
const OUTPUT_PORT: &str = "out";

/// A file of the format.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Project {
    schema: String,
    name: String,
    mode: String,
    nodes: Vec<ProjectNode>,
    edges: Vec<Edge>,
}

/// One node of a file. Which fields a node has depends on its kind.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ProjectNode {
    id: String,
    kind: String,
    data_type: Option<String>,
    value: Option<String>,
    asset: Option<String>,
    model: Option<String>,
    adapter: Option<String>,
    inputs: Option<Value>,
    outputs: Option<Value>,
    code: Option<Value>,
}

/// One edge of a file: from the port `out` of the node `from` to the input `in` of `to`.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Edge {
    from: String,
    out: String,
    to: String,
    #[serde(rename = "in")]
    input: String,
}

impl ProjectNode {
    /// The block a node of this kind becomes. A node that declares its own ports or code,
    /// as a module does, becomes none.
    fn block(&self) -> Option<&'static str> {
        let carries_code = self.inputs.is_some() || self.outputs.is_some() || self.code.is_some();
        match self.kind.as_str() {
            _ if carries_code => None,
            "input" => Some("legacy.input"),
            "model" => Some("legacy.model"),
            "output" => Some("legacy.output"),
            _ => None,
        }
    }

    /// The text fields of the node as parameters.
    fn params(&self) -> BTreeMap<String, ParamValue> {
        [
            ("data_type", &self.data_type),
            ("value", &self.value),
            ("asset", &self.asset),
            ("model", &self.model),
            ("adapter", &self.adapter),
        ]
        .into_iter()
        .filter_map(|(name, text)| Some((name.to_owned(), ParamValue::Text(text.clone()?))))
        .collect()
    }
}

pub(super) fn import(value: &Value) -> Result<Graph, ImportError> {
    let file: Project = decode(FORMAT, value)?;
    let mut names = NodeNames::default();
    let mut nodes = Vec::with_capacity(file.nodes.len());
    let mut outputs = Vec::new();
    for node in &file.nodes {
        let Some(block) = node.block() else {
            return Err(ImportError::UnsupportedNode {
                node: preview(&node.id),
                kind: preview(&node.kind),
            });
        };
        let id = names.add(&node.id)?;
        if node.kind == "output" {
            outputs.push(PortRef {
                node: id.clone(),
                port: OUTPUT_PORT.to_owned(),
            });
        }
        nodes.push(Node {
            id,
            block: BlockId::new(block),
            inputs: BTreeMap::new(),
            params: node.params(),
        });
    }
    let mut wiring = wiring(&file.edges, &names)?;
    for node in &mut nodes {
        node.inputs = wiring.remove(&node.id).unwrap_or_default();
    }
    Ok(Graph {
        schema_version: SCHEMA_VERSION,
        name: file.name,
        nodes,
        outputs,
    })
}

/// The inputs the edges give to each node.
fn wiring(
    edges: &[Edge],
    names: &NodeNames,
) -> Result<BTreeMap<NodeId, BTreeMap<String, PortRef>>, ImportError> {
    let mut wiring: BTreeMap<NodeId, BTreeMap<String, PortRef>> = BTreeMap::new();
    for (position, edge) in edges.iter().enumerate() {
        let target = names.find(&format!("edge {position}"), &edge.to)?;
        let source = PortRef {
            node: names.find(&edge.to, &edge.from)?,
            port: import_name(&edge.out)?,
        };
        let input = import_name(&edge.input)?;
        let inputs = wiring.entry(target).or_default();
        if inputs.insert(input.clone(), source).is_some() {
            return Err(ImportError::InputTaken {
                node: preview(&edge.to),
                input: preview(&input),
            });
        }
    }
    Ok(wiring)
}
