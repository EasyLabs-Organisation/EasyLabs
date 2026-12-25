//! The result of a check of the graph, ready for the editor and for the list of problems.
//!
//! The core answers a check with a list of failures. This module gives each failure its
//! message and its place, puts the list in an order in which the problems are best solved,
//! and sorts the problems into the [`Annotations`] the editor draws from: one list per node,
//! per port and for the graph as a whole.

mod scheduler;

use crate::{Arg, CoreFailure, FailureDetail, GraphCheck, Msg, Place, Presentation};
use crate::{place::places_of, present::present};
use easylabs_api::PlanError;
use easylabs_graph_model::{Annotations, Arg as GraphArg, DocStamp, Msg as GraphMsg, ProblemRef};
use easylabs_ir::{GraphError, NodeId};

pub use scheduler::{DEFAULT_QUIET_MS, DiagnosisScheduler};

/// One problem of a check, with everything the interface shows about it.
#[derive(Debug, Clone, PartialEq)]
pub struct Problem {
    /// The place of the problem in the ordered list; the same number the editor's
    /// [`ProblemRef`] carries.
    pub index: usize,
    /// What the core reported.
    pub failure: CoreFailure,
    /// The most specific place of the problem.
    pub place: Place,
    /// Every place of the problem; more than one for a ring of nodes.
    pub places: Vec<Place>,
    /// The message in three parts, with its actions.
    pub presentation: Presentation,
}

/// Turns the answer of a check into annotations and a list of problems.
///
/// The type holds nothing; it names the functions.
#[derive(Debug, Clone, Copy)]
pub struct Diagnosis;

impl Diagnosis {
    /// The annotations of the editor and the ordered list of problems for the check of the
    /// document at `stamp` ([`GraphDoc::stamp`](easylabs_graph_model::GraphDoc::stamp) of
    /// the copy that was checked).
    ///
    /// The problems are ordered so that earlier ones are the ones to solve first, because
    /// later ones often follow from them: a file that cannot be read, then the structure of
    /// the graph, then blocks and their parameters, then wiring, then shapes, then limits.
    /// Within one kind the order of the core is kept; use [`Diagnosis::from_check_in`] to
    /// order them by the nodes' place in the graph instead.
    pub fn from_check(check: &GraphCheck, stamp: DocStamp) -> (Annotations, Vec<Problem>) {
        Self::from_check_in(check, stamp, &[])
    }

    /// Like [`Diagnosis::from_check`]; within one kind, problems come in the order of
    /// `nodes` (the node list of the graph, or the order the nodes run in). Problems at
    /// nodes that `nodes` does not list come last.
    pub fn from_check_in(
        check: &GraphCheck,
        stamp: DocStamp,
        nodes: &[NodeId],
    ) -> (Annotations, Vec<Problem>) {
        let mut ordered: Vec<&CoreFailure> = check.problems.iter().collect();
        ordered.sort_by_key(|failure| (rank(failure), position(failure, nodes)));
        let problems: Vec<Problem> = ordered
            .into_iter()
            .enumerate()
            .map(|(index, failure)| {
                let places = places_of(failure);
                Problem {
                    index,
                    failure: failure.clone(),
                    place: places.first().cloned().unwrap_or(Place::General),
                    places,
                    presentation: present(failure),
                }
            })
            .collect();
        let mut annotations = Annotations::new(stamp);
        annotations.port_types.clone_from(&check.port_types);
        for problem in &problems {
            annotate(&mut annotations, problem);
        }
        (annotations, problems)
    }

    /// The line above a list of problems: how many there are, or that there are none.
    pub fn summary(problems: &[Problem]) -> Msg {
        if problems.is_empty() {
            Msg::new("diag.summary.clean")
        } else {
            let count = u64::try_from(problems.len()).unwrap_or(u64::MAX);
            Msg::new("diag_problems").with(Msg::COUNT, Arg::Count(count))
        }
    }

    /// The note that training is locked, while there are problems; `None` if there are none.
    pub fn training_note(problems: &[Problem]) -> Option<Msg> {
        (!problems.is_empty()).then(|| Msg::new("diag.summary.blocked"))
    }
}

/// Files the problem under each of its places.
fn annotate(annotations: &mut Annotations, problem: &Problem) {
    let reference = ProblemRef {
        index: problem.index,
        code: problem.presentation.code.clone(),
        what: graph_msg(&problem.presentation.what),
    };
    let mut at_graph = false;
    let mut nodes_done: Vec<&NodeId> = Vec::new();
    for place in &problem.places {
        match place {
            Place::Node(node) | Place::Param { node, .. } => {
                if !nodes_done.contains(&node) {
                    nodes_done.push(node);
                    annotations
                        .node_problems
                        .entry(node.clone())
                        .or_default()
                        .push(reference.clone());
                }
            }
            Place::Port(port) => annotations
                .port_problems
                .entry(port.clone())
                .or_default()
                .push(reference.clone()),
            _ if !at_graph => {
                at_graph = true;
                annotations.graph_problems.push(reference.clone());
            }
            _ => {}
        }
    }
}

/// A text of the interface as a text of the editor model; both hold a key and values.
fn graph_msg(msg: &Msg) -> GraphMsg {
    msg.args()
        .iter()
        .fold(GraphMsg::new(msg.key().to_owned()), |graph, (name, arg)| {
            graph.with(name.clone(), graph_arg(arg))
        })
}

fn graph_arg(arg: &Arg) -> GraphArg {
    match arg {
        Arg::Text(text) => GraphArg::Text(text.clone()),
        Arg::Int(number) => GraphArg::Int(*number),
        Arg::Float { value, decimals } => GraphArg::Float {
            value: *value,
            decimals: *decimals,
        },
        Arg::Code(code) => GraphArg::Code(code.clone()),
        Arg::Count(count) => GraphArg::Count(*count),
        // The canvas has no word lookup; the key stands as a code.
        Arg::Word(key) => GraphArg::Code(key.to_string()),
    }
}

/// How early in the list a kind of problem belongs: causes before what follows from them.
fn rank(failure: &CoreFailure) -> u8 {
    match &*failure.detail {
        FailureDetail::Format(_) | FailureDetail::Event(_) => 0,
        FailureDetail::Graph(error) => graph_rank(error),
        FailureDetail::Use(_) => 2,
        FailureDetail::Plan(error) => plan_rank(error),
        FailureDetail::Engine(easylabs_api::EngineError::Plan(error)) => plan_rank(error),
        FailureDetail::Engine(_)
        | FailureDetail::Worker { .. }
        | FailureDetail::OtherAccount { .. }
        | FailureDetail::Other => 6,
    }
}

fn graph_rank(error: &GraphError) -> u8 {
    match error {
        GraphError::Read(_)
        | GraphError::Format { .. }
        | GraphError::UnsupportedSchemaVersion { .. }
        | GraphError::TooLarge { .. } => 0,
        _ => 1,
    }
}

fn plan_rank(error: &PlanError) -> u8 {
    match error {
        PlanError::Graph(error) => graph_rank(error),
        PlanError::Block { .. } => 2,
        PlanError::UnknownInput { .. }
        | PlanError::MissingInput { .. }
        | PlanError::BatchInputWired { .. }
        | PlanError::UnknownPort { .. }
        | PlanError::UnknownOutput { .. }
        | PlanError::MissingBatchField { .. } => 3,
        PlanError::Shape { .. } | PlanError::Contract { .. } => 4,
        PlanError::TooManyParameters { .. } | PlanError::ParameterCountOverflow { .. } => 5,
    }
}

/// Where the first node of the problem stands in `nodes`; problems without a node, or at a
/// node `nodes` does not list, stand behind all others of their kind.
fn position(failure: &CoreFailure, nodes: &[NodeId]) -> usize {
    places_of(failure)
        .iter()
        .find_map(Place::node)
        .and_then(|node| nodes.iter().position(|listed| listed == node))
        .unwrap_or(usize::MAX)
}
