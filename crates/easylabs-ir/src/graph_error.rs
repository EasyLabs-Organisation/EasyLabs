//! Why a graph was refused.

use crate::{IdentifierFault, NodeId, ReadError};
use std::fmt;

/// The bound of [`GraphLimits`](crate::GraphLimits) that a graph went over.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LimitKind {
    /// The number of nodes of the graph.
    Nodes,
    /// The number of outputs of the graph.
    Outputs,
    /// The number of inputs of one node.
    InputsPerNode,
    /// The number of parameters of one node.
    ParamsPerNode,
    /// The length in bytes of the graph name or of a text parameter.
    TextBytes,
}

impl fmt::Display for LimitKind {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Nodes => "nodes",
            Self::Outputs => "outputs",
            Self::InputsPerNode => "inputs",
            Self::ParamsPerNode => "parameters",
            Self::TextBytes => "bytes of text",
        })
    }
}

/// The kind of name inside a node that broke the identifier rule.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NameKind {
    /// The id of the block the node uses.
    Block,
    /// The name of an input of the node.
    Input,
    /// The port of another node that an input reads from.
    SourcePort,
    /// The name of a parameter of the node.
    Parameter,
    /// The port of the node that a graph output reads from.
    OutputPort,
}

impl fmt::Display for NameKind {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Block => "block id",
            Self::Input => "input name",
            Self::SourcePort => "source port",
            Self::Parameter => "parameter name",
            Self::OutputPort => "output port",
        })
    }
}

/// Why a graph was refused. Each kind has a stable code for messages and documentation.
///
/// Names that come from the refused file and may be of any length (`id`, `name`, `target`)
/// are shortened to [`PREVIEW_CHARACTERS`] characters.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum GraphError {
    /// The strict reader refused the file. The code is the code of the [`ReadError`].
    #[error(transparent)]
    Read(#[from] ReadError),
    /// The file is JSON, but not a graph: a field is missing, unknown or of the wrong kind.
    #[error("the file is not a graph: {detail}")]
    Format {
        /// What was found and what was expected.
        detail: String,
    },
    /// The file was written for another version of the format.
    #[error(
        "the graph has schema version {found}, this build reads version {supported}; \
         a newer file needs a newer EasyLabs"
    )]
    UnsupportedSchemaVersion {
        /// The version the file states.
        found: u64,
        /// The version this build reads.
        supported: u32,
    },
    /// The graph as a whole is larger than the limits allow.
    #[error("the graph has {found} {what}, the limit is {maximum}")]
    TooLarge {
        /// The bound that was exceeded.
        what: LimitKind,
        /// The size that was found.
        found: usize,
        /// The largest accepted size.
        maximum: usize,
    },
    /// One node is larger than the limits allow.
    #[error("node \"{node}\" has {found} {what}, the limit is {maximum}")]
    NodeTooLarge {
        /// The node.
        node: NodeId,
        /// The bound that was exceeded.
        what: LimitKind,
        /// The size that was found.
        found: usize,
        /// The largest accepted size.
        maximum: usize,
    },
    /// The id of a node breaks the identifier rule.
    #[error("node {position} has the id \"{id}\", which is not an identifier: {reason}")]
    InvalidNodeId {
        /// Position of the node in the node list, counted from 0.
        position: usize,
        /// The refused id.
        id: String,
        /// The part of the rule that is broken.
        reason: IdentifierFault,
    },
    /// A name inside a node breaks the identifier rule.
    #[error("node \"{node}\": the {kind} \"{name}\" is not an identifier: {reason}")]
    InvalidName {
        /// The node that holds the name; for an output port, the node the output reads from.
        node: NodeId,
        /// What the name stands for.
        kind: NameKind,
        /// The refused name.
        name: String,
        /// The part of the rule that is broken.
        reason: IdentifierFault,
    },
    /// A parameter holds a number that is not finite.
    #[error("node \"{node}\": the parameter \"{param}\" is not a finite number")]
    NonFiniteParam {
        /// The node.
        node: NodeId,
        /// The name of the parameter.
        param: String,
    },
    /// Two nodes have the same id.
    #[error("the node id \"{node}\" is used more than once")]
    DuplicateNode {
        /// The repeated id.
        node: NodeId,
    },
    /// An input reads from a node that does not exist.
    #[error(
        "node \"{node}\": the input \"{input}\" reads from \"{target}\", which is not a node of this graph"
    )]
    DanglingInput {
        /// The node with the input.
        node: NodeId,
        /// The name of the input.
        input: String,
        /// The id the input names.
        target: String,
    },
    /// An input of a node reads from the node itself.
    #[error("node \"{node}\": the input \"{input}\" reads from the node itself")]
    SelfReference {
        /// The node.
        node: NodeId,
        /// The name of the input.
        input: String,
    },
    /// A graph output reads from a node that does not exist.
    #[error("output {position} reads from \"{target}\", which is not a node of this graph")]
    DanglingOutput {
        /// Position of the output in the output list, counted from 0.
        position: usize,
        /// The id the output names.
        target: String,
    },
    /// Nodes read from each other in a ring, so none of them can run first.
    #[error("the nodes form a cycle: {}", cycle_path(.nodes))]
    Cycle {
        /// The nodes of one cycle in the direction of the data: each feeds the next and the
        /// last feeds the first. The list starts with the smallest id.
        nodes: Vec<NodeId>,
    },
    /// A text for people, such as the name of the graph, holds a control character.
    #[error("the {what} contains a control character")]
    InvalidText {
        /// The text, for example `graph name`.
        what: &'static str,
    },
}

impl GraphError {
    /// The stable code of this kind of error.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Read(error) => error.code(),
            Self::Format { .. } => "EL-IR-101",
            Self::UnsupportedSchemaVersion { .. } => "EL-IR-102",
            Self::TooLarge { .. } => "EL-IR-103",
            Self::NodeTooLarge { .. } => "EL-IR-104",
            Self::InvalidNodeId { .. } => "EL-IR-105",
            Self::InvalidName { .. } => "EL-IR-106",
            Self::NonFiniteParam { .. } => "EL-IR-107",
            Self::DuplicateNode { .. } => "EL-IR-108",
            Self::DanglingInput { .. } => "EL-IR-109",
            Self::SelfReference { .. } => "EL-IR-110",
            Self::DanglingOutput { .. } => "EL-IR-111",
            Self::Cycle { .. } => "EL-IR-112",
            Self::InvalidText { .. } => "EL-IR-113",
        }
    }

    /// The node the error concerns; of a cycle, the first one it lists. None for an error of
    /// the graph as a whole or of an output that reads from no node, and for a node whose id
    /// is no identifier: the message says where it stands.
    pub fn node(&self) -> Option<&NodeId> {
        match self {
            Self::NodeTooLarge { node, .. }
            | Self::InvalidName { node, .. }
            | Self::NonFiniteParam { node, .. }
            | Self::DuplicateNode { node }
            | Self::DanglingInput { node, .. }
            | Self::SelfReference { node, .. } => Some(node),
            Self::Cycle { nodes } => nodes.first(),
            Self::Read(_)
            | Self::Format { .. }
            | Self::UnsupportedSchemaVersion { .. }
            | Self::TooLarge { .. }
            | Self::InvalidNodeId { .. }
            | Self::DanglingOutput { .. }
            | Self::InvalidText { .. } => None,
        }
    }
}

/// How many characters of a refused name an error carries.
pub const PREVIEW_CHARACTERS: usize = 64;

/// How many nodes of a cycle the message of an error lists.
const CYCLE_NODES_IN_MESSAGE: usize = 16;

/// `name`, cut after [`PREVIEW_CHARACTERS`] characters and marked with `...` if it was cut,
/// with every hidden character made visible as by [`printable`].
pub fn preview(name: &str) -> String {
    match name.char_indices().nth(PREVIEW_CHARACTERS) {
        Some((end, _)) => format!("{}...", printable(&name[..end])),
        None => printable(name),
    }
}

/// The longest message of another reader that [`short_message`] keeps whole, in characters.
const MESSAGE_CHARACTERS: usize = 400;

/// `message`, the text of an error of another reader, for the message of an own error.
///
/// Such a text may repeat a name or a value of the refused file of any length. Hidden
/// characters are made visible as by [`printable`], and of a message longer than 400
/// characters the middle is left out: what is wrong stands at its start, and the line and the
/// column at its end.
pub fn short_message(message: &str) -> String {
    let message = message.trim_end();
    let count = message.chars().count();
    if count <= MESSAGE_CHARACTERS {
        return printable(message);
    }
    let start: String = message.chars().take(MESSAGE_CHARACTERS - 80).collect();
    let end: String = message.chars().skip(count - 80).collect();
    format!("{} ... {}", printable(&start), printable(&end))
}

/// Whether `character` changes how text is shown instead of being shown. It is the one
/// list of such characters of EasyLabs, and it holds:
///
/// - every control character (Unicode category Cc), which can steer a terminal;
/// - every format character (category Cf, as of Unicode 16): the marks, embeddings and
///   isolates of direction, the Arabic letter mark, the zero widths, the word joiner and
///   the invisible operators, the soft hyphen, the byte order mark, the tags, the
///   interlinear annotation marks and the format controls of single scripts;
/// - the separators of lines and paragraphs (categories Zl and Zp), which break a line
///   unseen;
/// - the characters without a glyph that are letters or marks by category: the combining
///   grapheme joiner, the Hangul and Khmer fillers, the Mongolian free variation selectors
///   and every variation selector;
/// - the specials U+FFF0 to U+FFF8, which are not assigned, and every character of the
///   plane of tags, U+E0000 to U+E0FFF.
pub fn is_hidden(character: char) -> bool {
    character.is_control()
        || matches!(
            character,
            '\u{00ad}'
                | '\u{034f}'
                | '\u{0600}'..='\u{0605}'
                | '\u{061c}'
                | '\u{06dd}'
                | '\u{070f}'
                | '\u{0890}'..='\u{0891}'
                | '\u{08e2}'
                | '\u{115f}'
                | '\u{1160}'
                | '\u{17b4}'
                | '\u{17b5}'
                | '\u{180b}'..='\u{180f}'
                | '\u{200b}'..='\u{200f}'
                | '\u{2028}'..='\u{202e}'
                | '\u{2060}'..='\u{206f}'
                | '\u{3164}'
                | '\u{fe00}'..='\u{fe0f}'
                | '\u{feff}'
                | '\u{ffa0}'
                | '\u{fff0}'..='\u{fffb}'
                | '\u{110bd}'
                | '\u{110cd}'
                | '\u{13430}'..='\u{1343f}'
                | '\u{1bca0}'..='\u{1bca3}'
                | '\u{1d173}'..='\u{1d17a}'
                | '\u{e0000}'..='\u{e0fff}'
        )
}

/// `text` with every hidden character written as an escape such as `\u{1b}`, so that text
/// from a file can be shown in a message and on a terminal as it is.
pub fn printable(text: &str) -> String {
    if !text.chars().any(is_hidden) {
        return text.to_owned();
    }
    text.chars()
        .map(|character| {
            if is_hidden(character) {
                character.escape_unicode().to_string()
            } else {
                character.to_string()
            }
        })
        .collect()
}

/// The cycle as `"a" -> "b" -> "a"`. A long cycle is cut and its length is stated.
fn cycle_path(nodes: &[NodeId]) -> String {
    let mut path: Vec<String> = nodes
        .iter()
        .take(CYCLE_NODES_IN_MESSAGE)
        .map(|node| format!("\"{node}\""))
        .collect();
    if nodes.len() > CYCLE_NODES_IN_MESSAGE {
        path.push(format!("... ({} nodes in all)", nodes.len()));
    } else if let Some(first) = path.first().cloned() {
        path.push(first);
    }
    path.join(" -> ")
}
