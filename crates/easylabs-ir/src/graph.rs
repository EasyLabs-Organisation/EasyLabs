//! The model graph: blocks as nodes, wired from output ports to named inputs.

use crate::{
    BlockId, GraphError, NodeId, ParamValue, SCHEMA_VERSION, fingerprint_json,
    graph_error::{preview, short_message},
    strict,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{collections::BTreeMap, path::Path};

/// One output of one node.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PortRef {
    /// The node that produces the value.
    pub node: NodeId,
    /// The name of the output of that node. Which outputs a block has is known to the
    /// registry, not to the graph.
    pub port: String,
}

/// One use of a block in a graph.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Node {
    /// The name of this node, unique within the graph.
    pub id: NodeId,
    /// The block this node runs.
    pub block: BlockId,
    /// Where each input of the block reads from, by input name. May be left out of a file
    /// when empty.
    #[serde(default)]
    pub inputs: BTreeMap<String, PortRef>,
    /// The parameters of the block, by name. May be left out of a file when empty.
    #[serde(default)]
    pub params: BTreeMap<String, ParamValue>,
}

/// A model graph.
///
/// Reading a graph checks its form only. [`order`](crate::order) checks its structure and
/// has to be called before a graph is run.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Graph {
    /// The version of the format the graph was written in.
    pub schema_version: u32,
    /// A name for people.
    pub name: String,
    /// The nodes. Their order is part of the content and of the fingerprint, but not of the
    /// meaning: [`order`](crate::order) gives the same result for every arrangement.
    pub nodes: Vec<Node>,
    /// The values the graph gives out, in this order.
    pub outputs: Vec<PortRef>,
}

impl Graph {
    /// Reads a graph from the bytes of a JSON file, under the rules of the strict reader.
    ///
    /// Refused are, beyond what the strict reader refuses: a schema version other than
    /// [`SCHEMA_VERSION`], a missing field, an unknown field and a value of the wrong kind.
    pub fn from_json(bytes: &[u8]) -> Result<Self, GraphError> {
        Self::from_value(strict::parse(bytes)?)
    }

    /// Reads a graph from the JSON file at `path`, under the rules of [`Graph::from_json`].
    pub fn load(path: &Path) -> Result<Self, GraphError> {
        Self::from_value(strict::load(path)?)
    }

    /// Turns a JSON value that the strict reader produced into a graph.
    pub fn from_value(value: Value) -> Result<Self, GraphError> {
        let stated = value.get("schema_version").and_then(Value::as_u64);
        if let Some(found) = stated.filter(|found| *found != u64::from(SCHEMA_VERSION)) {
            return Err(GraphError::UnsupportedSchemaVersion {
                found,
                supported: SCHEMA_VERSION,
            });
        }
        check_written_with_names(&value)?;
        serde_json::from_value(value).map_err(format_error)
    }

    /// The graph as the bytes of a JSON file: indented, with a final line break.
    ///
    /// Fails with [`GraphError::NonFiniteParam`] if a parameter is not a finite number.
    pub fn to_json(&self) -> Result<Vec<u8>, GraphError> {
        let mut bytes = serde_json::to_vec_pretty(&self.to_value()?).map_err(format_error)?;
        bytes.push(b'\n');
        Ok(bytes)
    }

    /// The identity of the graph: SHA-256 over its canonical JSON form.
    ///
    /// Spacing, the order of keys and whether an empty map is written out do not change it.
    /// Everything else does, including the order of the node list.
    ///
    /// Fails with [`GraphError::NonFiniteParam`] if a parameter is not a finite number.
    pub fn fingerprint(&self) -> Result<String, GraphError> {
        Ok(fingerprint_json(&self.to_value()?))
    }

    fn to_value(&self) -> Result<Value, GraphError> {
        for node in &self.nodes {
            node.check_params_finite()?;
        }
        serde_json::to_value(self).map_err(format_error)
    }
}

impl Node {
    /// Checks that no parameter of this node is a number that is not finite.
    pub(crate) fn check_params_finite(&self) -> Result<(), GraphError> {
        let not_finite =
            |value: &ParamValue| value.as_float().is_some_and(|float| !float.is_finite());
        match self.params.iter().find(|(_, value)| not_finite(value)) {
            Some((param, _)) => Err(GraphError::NonFiniteParam {
                node: self.id.clone(),
                param: param.clone(),
            }),
            None => Ok(()),
        }
    }
}

fn format_error(error: serde_json::Error) -> GraphError {
    GraphError::Format {
        detail: short_message(&error.to_string()),
    }
}

/// Refuses a graph, node or port reference that is written as a list of values instead of
/// an object with named fields. The typed decoding alone would accept such a list and take
/// the fields by position.
fn check_written_with_names(graph: &Value) -> Result<(), GraphError> {
    let require = |value: &Value, what: String| {
        if value.is_array() {
            Err(GraphError::Format {
                detail: format!("{what} is a list, expected an object with named fields"),
            })
        } else {
            Ok(())
        }
    };
    require(graph, "the graph".to_owned())?;
    for (position, node) in listed(graph.get("nodes")).enumerate() {
        require(node, format!("node {position}"))?;
        let inputs = node.get("inputs").and_then(Value::as_object);
        for (input, source) in inputs.into_iter().flatten() {
            require(
                source,
                format!("input \"{}\" of node {position}", preview(input)),
            )?;
        }
    }
    for (position, output) in listed(graph.get("outputs")).enumerate() {
        require(output, format!("output {position}"))?;
    }
    Ok(())
}

/// The items of `value` if it is a list, and nothing otherwise.
fn listed(value: Option<&Value>) -> impl Iterator<Item = &Value> {
    value.and_then(Value::as_array).into_iter().flatten()
}
