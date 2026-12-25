//! Where a failure sits: at a node, an input, a parameter, a file, the run.

use crate::{Arg, CoreFailure, FailureDetail, Msg};
use easylabs_api::{BlockError, EngineError, PlanError, UseError};
use easylabs_graph_model::PortAddr;
use easylabs_ir::{FileKind, FormatError, GraphError, NameKind, NodeId};
use std::fmt;

/// The place a failure belongs to, for showing it where the user can act on it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Place {
    /// A node as a whole.
    Node(NodeId),
    /// One parameter of a node.
    Param {
        /// The node.
        node: NodeId,
        /// The name of the parameter.
        param: String,
    },
    /// One input or output of a node.
    Port(PortAddr),
    /// A place of the list of graph outputs ("Model output"), counted from 0.
    GraphOutput(usize),
    /// The graph as a whole.
    Graph,
    /// The recipe; the field is the name of the field or the part (`loss`, `optimizer`,
    /// `splits[1].sha256`), empty if the whole recipe is meant.
    Recipe(String),
    /// A file of the project that is neither the graph, the recipe nor a dataset.
    File(FileKind),
    /// The data of a run.
    Dataset,
    /// A run, as a whole.
    Job,
    /// The settings of the user.
    Settings,
    /// The components that are installed after the program.
    Components,
    /// No place the interface can point at; the message stands alone.
    General,
}

impl Place {
    /// The node the place belongs to, if there is one.
    pub fn node(&self) -> Option<&NodeId> {
        match self {
            Self::Node(node) | Self::Param { node, .. } => Some(node),
            Self::Port(port) => Some(port.node()),
            _ => None,
        }
    }

    /// The place in words, as a text to draw: "Input “x” of the block “linear_1”".
    pub fn label(&self) -> Msg {
        let node = |node: &NodeId| Arg::Text(node.to_string());
        match self {
            Self::Node(id) => Msg::new("diag.place.node").with("node", node(id)),
            Self::Param { node: id, param } => Msg::new("diag.place.param")
                .with("node", node(id))
                .with("param", Arg::Text(param.clone())),
            Self::Port(PortAddr::Input { node: id, input }) => Msg::new("diag.place.input")
                .with("node", node(id))
                .with("port", Arg::Text(input.clone())),
            Self::Port(PortAddr::Output { node: id, port }) => Msg::new("diag.place.output")
                .with("node", node(id))
                .with("port", Arg::Text(port.clone())),
            Self::GraphOutput(position) => Msg::new("diag.place.graph_output")
                .with("position", Arg::Int(shown_position(*position))),
            Self::Graph => Msg::new("diag.place.graph"),
            Self::Recipe(field) if field.is_empty() => Msg::new("diag.place.recipe_whole"),
            Self::Recipe(field) => {
                Msg::new("diag.place.recipe").with("field", Arg::Text(field.clone()))
            }
            Self::File(_) => Msg::new("diag.place.file"),
            Self::Dataset => Msg::new("diag.place.dataset"),
            Self::Job => Msg::new("diag.place.job"),
            Self::General => Msg::new("diag.place.general"),
            Self::Settings => Msg::new("diag.place.settings"),
            Self::Components => Msg::new("diag.place.components"),
        }
    }
}

/// A position of the output list as a person counts it: from 1.
fn shown_position(position: usize) -> i64 {
    i64::try_from(position).map_or(i64::MAX, |position| position.saturating_add(1))
}

/// The place in English, for the technical details that a user copies into a report.
impl fmt::Display for Place {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Node(node) => write!(formatter, "node {node}"),
            Self::Param { node, param } => write!(formatter, "parameter {param} of node {node}"),
            Self::Port(PortAddr::Input { node, input }) => {
                write!(formatter, "input {input} of node {node}")
            }
            Self::Port(PortAddr::Output { node, port }) => {
                write!(formatter, "output {port} of node {node}")
            }
            Self::GraphOutput(position) => {
                write!(formatter, "graph output {}", shown_position(*position))
            }
            Self::Graph => formatter.write_str("graph"),
            Self::Recipe(field) if field.is_empty() => formatter.write_str("recipe"),
            Self::Recipe(field) => write!(formatter, "recipe, field {field}"),
            Self::File(kind) => write!(formatter, "{kind}"),
            Self::Dataset => formatter.write_str("data"),
            Self::Job => formatter.write_str("run"),
            Self::Settings => formatter.write_str("settings"),
            Self::Components => formatter.write_str("components"),
            Self::General => formatter.write_str("no particular place"),
        }
    }
}

/// The place of a failure. Where a failure belongs to several nodes (a cycle), this is the
/// first of them; [`places_of`] lists all.
pub fn place_of(failure: &CoreFailure) -> Place {
    places_of(failure)
        .into_iter()
        .next()
        .unwrap_or(Place::General)
}

/// Every place a failure belongs to, the most specific first. Never empty.
///
/// A failure that names a node is at that node, and at its input or parameter where it names
/// one; a cycle is at every node of the ring. Where the core gives only a code (the typed
/// error is missing, as for errors of the worker process), the place follows from the code
/// and from the node the worker names, if it names one.
pub fn places_of(failure: &CoreFailure) -> Vec<Place> {
    let places = match &*failure.detail {
        FailureDetail::Plan(error) => plan_places(error),
        FailureDetail::Graph(error) => graph_places(error),
        FailureDetail::Use(_) => vec![Place::Graph],
        FailureDetail::Engine(error) => engine_places(error),
        FailureDetail::Format(error) => format_places(error),
        FailureDetail::Event(_) => vec![Place::Job],
        FailureDetail::Worker { node: Some(node) } => vec![Place::Node(node.clone())],
        FailureDetail::OtherAccount { .. } => vec![Place::Settings],
        FailureDetail::Worker { node: None } | FailureDetail::Other => {
            vec![place_by_code(&failure.code)]
        }
    };
    if places.is_empty() {
        vec![Place::General]
    } else {
        places
    }
}

/// The place of an error that has no typed form here, from its code alone.
fn place_by_code(code: &str) -> Place {
    let number: Option<u32> = code
        .rsplit('-')
        .next()
        .and_then(|digits| digits.parse().ok());
    let number = number.unwrap_or(0);
    if code.starts_with("EL-COMP-") {
        Place::Components
    } else if code.starts_with("EL-GRAPH-") {
        Place::Graph
    } else if code.starts_with("EL-WB-") {
        match number {
            4..=13 => Place::Settings,
            103 | 105 | 106 => Place::Job,
            _ => Place::General,
        }
    } else if code.starts_with("EL-API-") {
        match number {
            211..=240 => Place::Graph,
            401..=407 => Place::Job,
            _ => Place::General,
        }
    } else if code.starts_with("EL-ENGINE-") {
        // The engine names a saved file it cannot use with a code of its own.
        Place::Job
    } else if code.starts_with("EL-IR-") {
        match number {
            101..=113 => Place::Graph,
            231..=235 => Place::Job,
            _ => Place::General,
        }
    } else {
        Place::General
    }
}

fn input_of(node: &NodeId, input: &str) -> Place {
    Place::Port(PortAddr::Input {
        node: node.clone(),
        input: input.to_owned(),
    })
}

fn param_of(node: &NodeId, param: &str) -> Place {
    Place::Param {
        node: node.clone(),
        param: param.to_owned(),
    }
}

fn plan_places(error: &PlanError) -> Vec<Place> {
    let place = match error {
        PlanError::Graph(error) => return graph_places(error),
        PlanError::Block { node, source } => match source {
            UseError::UnknownParam { param, .. }
            | UseError::MissingParam { param, .. }
            | UseError::ParamType { param, .. } => param_of(node, param),
            UseError::UnknownBlock { .. }
            | UseError::WrongKind { .. }
            | UseError::Rejected { .. } => Place::Node(node.clone()),
        },
        PlanError::UnknownInput { node, input, .. }
        | PlanError::MissingInput { node, input, .. }
        | PlanError::BatchInputWired { node, input }
        | PlanError::UnknownPort { node, input, .. }
        | PlanError::MissingBatchField { node, input } => input_of(node, input),
        PlanError::UnknownOutput { position, .. } => Place::GraphOutput(*position),
        PlanError::Shape { node, source } => match source {
            BlockError::Input { input, .. } => input_of(node, input),
            BlockError::Param { param, .. } => param_of(node, param),
            _ => Place::Node(node.clone()),
        },
        PlanError::Contract { node, .. } | PlanError::ParameterCountOverflow { node } => {
            Place::Node(node.clone())
        }
        PlanError::TooManyParameters { .. } => Place::Graph,
    };
    vec![place]
}

fn graph_places(error: &GraphError) -> Vec<Place> {
    let place = match error {
        GraphError::Read(_)
        | GraphError::Format { .. }
        | GraphError::UnsupportedSchemaVersion { .. }
        | GraphError::TooLarge { .. }
        | GraphError::InvalidText { .. } => Place::Graph,
        GraphError::NodeTooLarge { node, .. }
        | GraphError::DuplicateNode { node }
        | GraphError::InvalidName {
            node,
            kind: NameKind::Block | NameKind::SourcePort | NameKind::OutputPort,
            ..
        } => Place::Node(node.clone()),
        GraphError::InvalidNodeId { id, .. } => Place::Node(NodeId::new(id.clone())),
        GraphError::InvalidName {
            node,
            kind: NameKind::Input,
            name,
            ..
        } => input_of(node, name),
        GraphError::InvalidName {
            node,
            kind: NameKind::Parameter,
            name,
            ..
        }
        | GraphError::NonFiniteParam { node, param: name } => param_of(node, name),
        GraphError::DanglingInput { node, input, .. }
        | GraphError::SelfReference { node, input } => input_of(node, input),
        GraphError::DanglingOutput { position, .. } => Place::GraphOutput(*position),
        GraphError::Cycle { nodes } => {
            return nodes.iter().cloned().map(Place::Node).collect();
        }
    };
    vec![place]
}

fn engine_places(error: &EngineError) -> Vec<Place> {
    let place = match error {
        EngineError::Plan(error) => return plan_places(error),
        EngineError::Recipe { role, .. } => Place::Recipe((*role).to_owned()),
        EngineError::Batch { .. } => Place::Dataset,
        EngineError::Block { place, .. } => match node_in_place(place) {
            Some(node) => Place::Node(node),
            None => Place::Recipe(place.clone()),
        },
        EngineError::DeviceUnavailable { .. }
        | EngineError::NonFiniteLoss { .. }
        | EngineError::Checkpoint { .. }
        | EngineError::Unsupported { .. }
        | EngineError::Parameters { .. }
        | EngineError::Backend { .. } => Place::Job,
        // The engine may add kinds of errors later; until they are given a place of their
        // own, they belong to the run as a whole.
        _ => Place::Job,
    };
    vec![place]
}

/// The node of a place the engine states as `node "<id>"`.
pub(crate) fn node_in_place(place: &str) -> Option<NodeId> {
    let id = place.strip_prefix("node \"")?.strip_suffix('"')?;
    Some(NodeId::new(id))
}

fn format_places(error: &FormatError) -> Vec<Place> {
    let place = match error {
        FormatError::Read(_) | FormatError::Migrate(_) => Place::General,
        FormatError::Invalid { file, field, .. } => file_place(*file, field),
        FormatError::Toml { file, .. }
        | FormatError::NotThisFormat { file, .. }
        | FormatError::NotWritable { file, .. } => file_place(*file, ""),
    };
    vec![place]
}

fn file_place(file: FileKind, field: &str) -> Place {
    match file {
        FileKind::Recipe => Place::Recipe(field.to_owned()),
        FileKind::Dataset => Place::Dataset,
        other => Place::File(other),
    }
}
