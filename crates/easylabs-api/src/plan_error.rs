//! Why a graph cannot be run with the blocks of a registry.

use crate::{BlockError, UseError};
use easylabs_ir::{GraphError, NodeId};

/// Why a graph cannot be run with the blocks of a registry. Every kind that concerns one
/// node carries the node's id, and each kind has a stable code.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PlanError {
    /// The structure of the graph is broken. The code is the code of the [`GraphError`].
    #[error(transparent)]
    Graph(#[from] GraphError),
    /// The block of a node is not known, is not a layer, or does not accept the node's
    /// parameters. The code is the code of the [`UseError`].
    #[error("node \"{node}\": {source}")]
    Block {
        /// The node.
        node: NodeId,
        /// What is wrong with the use of the block.
        source: UseError,
    },
    /// A node wires an input its block does not have.
    #[error("node \"{node}\": the block \"{block}\" has no input \"{input}\"")]
    UnknownInput {
        /// The node.
        node: NodeId,
        /// The id of the node's block.
        block: String,
        /// The name the node wires.
        input: String,
    },
    /// A node leaves an input of its block unwired.
    #[error("node \"{node}\": the input \"{input}\" of the block \"{block}\" is not wired")]
    MissingInput {
        /// The node.
        node: NodeId,
        /// The id of the node's block.
        block: String,
        /// The name of the input.
        input: String,
    },
    /// A node wires an input that its block reads from the batch.
    #[error(
        "node \"{node}\": the input \"{input}\" is fed from the batch and must not be wired \
         to another node"
    )]
    BatchInputWired {
        /// The node.
        node: NodeId,
        /// The name of the input.
        input: String,
    },
    /// An input reads from a port the source node does not have.
    #[error(
        "node \"{node}\": the input \"{input}\" reads from the port \"{port}\" of the node \
         \"{from}\", which has no such output"
    )]
    UnknownPort {
        /// The node that reads.
        node: NodeId,
        /// The name of its input.
        input: String,
        /// The node it reads from.
        from: NodeId,
        /// The port that does not exist.
        port: String,
    },
    /// A graph output reads from a port the node does not have.
    #[error(
        "output {position} reads from the port \"{port}\" of the node \"{node}\", which has no such output"
    )]
    UnknownOutput {
        /// Position of the output in the output list, counted from 0.
        position: usize,
        /// The node the output reads from.
        node: NodeId,
        /// The port that does not exist.
        port: String,
    },
    /// A node reads a batch field that the data does not provide.
    #[error("node \"{node}\": the batch has no field \"{input}\"")]
    MissingBatchField {
        /// The node.
        node: NodeId,
        /// The name of the input and of the missing field.
        input: String,
    },
    /// The inputs of a node have types or shapes its block cannot work with.
    #[error("node \"{node}\": {source}")]
    Shape {
        /// The node.
        node: NodeId,
        /// What the block reported.
        source: BlockError,
    },
    /// A block does not keep to its own description.
    #[error("node \"{node}\": the block \"{block}\" breaks its contract: {reason}")]
    Contract {
        /// The node.
        node: NodeId,
        /// The id of the node's block.
        block: String,
        /// The rule the block breaks.
        reason: String,
    },
    /// The model has more trainable numbers than the limits allow.
    #[error("the model has {found} trainable numbers, the limit is {maximum}")]
    TooManyParameters {
        /// The number of trainable numbers.
        found: u64,
        /// The largest accepted number.
        maximum: u64,
    },
    /// The trainable numbers of the model cannot be counted in 64 bits. Such a model is
    /// refused under every profile, also where the limit is the largest number there is.
    #[error(
        "node \"{node}\": the model has more trainable numbers than can be counted, from this \
         node on"
    )]
    ParameterCountOverflow {
        /// The node whose trainable tensors made the count overflow.
        node: NodeId,
    },
}

impl PlanError {
    /// The stable code of this kind of error.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Graph(error) => error.code(),
            Self::Block { source, .. } => source.code(),
            Self::UnknownInput { .. } => "EL-API-231",
            Self::MissingInput { .. } => "EL-API-232",
            Self::BatchInputWired { .. } => "EL-API-233",
            Self::UnknownPort { .. } => "EL-API-234",
            Self::UnknownOutput { .. } => "EL-API-235",
            Self::MissingBatchField { .. } => "EL-API-236",
            Self::Shape { .. } => "EL-API-237",
            Self::Contract { .. } => "EL-API-238",
            Self::TooManyParameters { .. } => "EL-API-239",
            Self::ParameterCountOverflow { .. } => "EL-API-240",
        }
    }
}
