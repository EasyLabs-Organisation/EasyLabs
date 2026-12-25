//! Reading the three graph formats of the earlier application.
//!
//! The importer changes the form of a file, not its meaning: it does not know which blocks
//! exist. What it returns has to pass [`order`](crate::order) and the registry like any
//! other graph.

mod architecture;
mod names;
mod project;
mod tensor_graph;

use crate::{Graph, IdentifierFault, graph_error::preview, named::decode_named};
use serde::{Serialize, de::DeserializeOwned};
use serde_json::Value;

/// Why a file of the earlier application was not imported. Each kind has a stable code.
///
/// Names that come from the refused file are shortened to
/// [`PREVIEW_CHARACTERS`](crate::PREVIEW_CHARACTERS) characters.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ImportError {
    /// The field `schema` does not name a format the importer reads.
    #[error(
        "the file is of no known earlier format ({}); the importer reads \
         ai-studio-project-v1, easy-labs-tensor-graph-v1 and studio-architecture-a01",
        found_format(.found)
    )]
    UnknownFormat {
        /// The text of the field `schema`, if the file has one.
        found: Option<String>,
    },
    /// The file names a known format, but a field is missing, unknown or of the wrong kind.
    #[error("the file is not a valid {format} file: {detail}")]
    Malformed {
        /// The format the file names.
        format: &'static str,
        /// What was found and what was expected.
        detail: String,
    },
    /// A node uses an operator or layer type that has no counterpart.
    #[error("node \"{node}\": the operator \"{operator}\" has no counterpart in EasyLabs")]
    UnsupportedOperator {
        /// The node.
        node: String,
        /// The operator.
        operator: String,
    },
    /// A node is of a kind that cannot be imported, such as a module with its own code.
    #[error("node \"{node}\": a node of the kind \"{kind}\" cannot be imported")]
    UnsupportedNode {
        /// The node.
        node: String,
        /// The kind.
        kind: String,
    },
    /// A name cannot be used as an identifier, not even with `_` in front.
    #[error("the name \"{name}\" cannot be used as an identifier: {reason}")]
    InvalidName {
        /// The name.
        name: String,
        /// The part of the identifier rule that is broken.
        reason: IdentifierFault,
    },
    /// A reference names a node the file does not have.
    #[error("\"{node}\" refers to \"{target}\", which is not a node of the file")]
    UnknownNode {
        /// Where the reference stands: a node, `output`, or `edge <position>`.
        node: String,
        /// The name the reference holds.
        target: String,
    },
    /// Two edges end in the same input.
    #[error("node \"{node}\": the input \"{input}\" is fed by more than one edge")]
    InputTaken {
        /// The node.
        node: String,
        /// The input.
        input: String,
    },
    /// A node has more or fewer inputs than its operator takes.
    #[error(
        "node \"{node}\": the operator \"{operator}\" takes {expected} inputs, the file gives {found}"
    )]
    WrongInputCount {
        /// The node.
        node: String,
        /// The operator.
        operator: String,
        /// How many inputs the operator takes.
        expected: usize,
        /// How many inputs the file gives.
        found: usize,
    },
    /// Two nodes have the same name, or get the same name once both are identifiers.
    #[error("the node name \"{node}\" is used more than once")]
    DuplicateNode {
        /// The name as the imported graph would hold it.
        node: String,
    },
}

impl ImportError {
    /// The stable code of this kind of error.
    pub fn code(&self) -> &'static str {
        match self {
            Self::UnknownFormat { .. } => "EL-IR-241",
            Self::Malformed { .. } => "EL-IR-242",
            Self::UnsupportedOperator { .. } => "EL-IR-243",
            Self::UnsupportedNode { .. } => "EL-IR-244",
            Self::InvalidName { .. } => "EL-IR-245",
            Self::UnknownNode { .. } => "EL-IR-246",
            Self::InputTaken { .. } => "EL-IR-247",
            Self::WrongInputCount { .. } => "EL-IR-248",
            Self::DuplicateNode { .. } => "EL-IR-249",
        }
    }
}

fn found_format(found: &Option<String>) -> String {
    match found {
        Some(format) => format!("it states \"{format}\""),
        None => "it has no text field \"schema\"".to_owned(),
    }
}

/// Decodes a file of `format`, with every field named.
fn decode<T: DeserializeOwned + Serialize>(
    format: &'static str,
    value: &Value,
) -> Result<T, ImportError> {
    decode_named(value).map_err(|detail| ImportError::Malformed { format, detail })
}

/// Turns a file of the earlier application into a [`Graph`] of the current schema version.
///
/// The format is taken from the field `schema` of the file:
///
/// * `ai-studio-project-v1`, a project of inputs, models and outputs joined by edges. Each
///   node becomes a node of the block `legacy.input`, `legacy.model` or `legacy.output`,
///   whose text fields become parameters; each edge becomes an input. The graph gives out
///   the port `out` of every output node. The field `mode` is not carried over.
/// * `easy-labs-tensor-graph-v1`, a graph of tensor operators. Each operator becomes the
///   block `std.<operator>`; `gru` and `custom_activation`, which have no standard block,
///   become `legacy.<operator>`. The single input of an operator is called `x`, the two of
///   `add` are `a` and `b`, and every node has the one port `out`. The vocabulary size and
///   context length of the file become the parameters `vocab` and `context` of the nodes
///   that need them. The batch size is not carried over; it belongs to a recipe.
/// * `studio-architecture-a01`, a list of layers. It becomes the chain the earlier
///   application made of it: a token input `tokens`, then `layer_01`, `layer_02` and so on,
///   each reading from the one before, under the rules of the tensor graph. The training
///   settings are not carried over; they belong to a recipe.
///
/// A name that starts with a digit or `-` gets `_` in front, because the current format
/// does not allow such a start. The importer applies no limits and does not know which
/// blocks exist: the result has to pass [`order`](crate::order) and the registry.
pub fn import_legacy(value: &Value) -> Result<Graph, ImportError> {
    match value.get("schema").and_then(Value::as_str) {
        Some(project::FORMAT) => project::import(value),
        Some(tensor_graph::FORMAT) => tensor_graph::import(value),
        Some(architecture::FORMAT) => architecture::import(value),
        other => Err(ImportError::UnknownFormat {
            found: other.map(preview),
        }),
    }
}
