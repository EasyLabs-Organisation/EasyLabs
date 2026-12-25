//! What the core said about the graph: tensor shapes and problems, by place.

use crate::text::int;
use crate::{
    CanvasRequest, DocStamp, EditorContext, EditorOutcome, EditorState, Focus, GraphDoc, Msg,
    PortAddr,
};
use easylabs_ir::{NodeId, PortRef, TensorType};
use std::collections::{BTreeMap, BTreeSet};

/// One problem the core found, as the editor shows it.
#[derive(Debug, Clone, PartialEq)]
pub struct ProblemRef {
    /// Its place in the list of problems of the check, so that the problem panel can show
    /// the same entry.
    pub index: usize,
    /// Its code, for example `EL-API-232`.
    pub code: String,
    /// What is wrong, as a text the caller provides.
    pub what: Msg,
}

/// Where a problem sits.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProblemPlace {
    /// At a node.
    Node(NodeId),
    /// At a port.
    Port(PortAddr),
    /// At the graph as a whole.
    Graph,
}

/// The shapes and problems of one check of the graph by the core, for one document at one
/// revision.
///
/// A check runs in the background; its answer may arrive after further edits. The editor
/// then still shows it, dimmed and marked as stale ([`Annotations::is_current`]).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Annotations {
    /// The document that was checked, at the revision that was checked.
    pub stamp: DocStamp,
    /// The type of every output the core could infer.
    pub port_types: BTreeMap<PortRef, TensorType>,
    /// Problems at nodes.
    pub node_problems: BTreeMap<NodeId, Vec<ProblemRef>>,
    /// Problems at ports, for example an input whose shape does not fit.
    pub port_problems: BTreeMap<PortAddr, Vec<ProblemRef>>,
    /// Problems of the graph as a whole.
    pub graph_problems: Vec<ProblemRef>,
}

impl Annotations {
    /// No shapes and no problems, for the document of `stamp` at its revision. Take the
    /// stamp from the document that is sent to be checked ([`GraphDoc::stamp`]).
    pub fn new(stamp: DocStamp) -> Self {
        Self {
            stamp,
            ..Self::default()
        }
    }

    /// Whether these annotations belong to `doc` as it is now: the same document (not only
    /// one at the same revision) and no change since the check.
    pub fn is_current(&self, doc: &GraphDoc) -> bool {
        self.stamp == doc.stamp()
    }

    /// The type of an output, if the core inferred it.
    pub fn shape_of(&self, port: &PortRef) -> Option<&TensorType> {
        self.port_types.get(port)
    }

    /// The problems at a node.
    pub fn problems_of_node(&self, node: &NodeId) -> &[ProblemRef] {
        self.node_problems.get(node).map_or(&[], Vec::as_slice)
    }

    /// The problems at a port.
    pub fn problems_of_port(&self, port: &PortAddr) -> &[ProblemRef] {
        self.port_problems.get(port).map_or(&[], Vec::as_slice)
    }

    /// The number of different problems: a problem shown at several places counts once.
    pub fn problem_count(&self) -> usize {
        let indices: BTreeSet<usize> = self
            .node_problems
            .values()
            .chain(self.port_problems.values())
            .flatten()
            .chain(&self.graph_problems)
            .map(|problem| problem.index)
            .collect();
        indices.len()
    }

    /// Every problem with its place, in the order F8 visits them: node by node in the
    /// order of the node list (the node's own problems, then those of its ports), then the
    /// problems of the graph. Places of nodes that are not in `doc` are left out.
    pub fn problem_list(&self, doc: &GraphDoc) -> Vec<(ProblemPlace, &ProblemRef)> {
        let mut by_node: BTreeMap<&NodeId, Vec<(&PortAddr, &ProblemRef)>> = BTreeMap::new();
        for (port, problems) in &self.port_problems {
            by_node
                .entry(port.node())
                .or_default()
                .extend(problems.iter().map(|problem| (port, problem)));
        }
        let mut list = Vec::new();
        for node in &doc.graph().nodes {
            for problem in self.problems_of_node(&node.id) {
                list.push((ProblemPlace::Node(node.id.clone()), problem));
            }
            for (port, problem) in by_node.get(&node.id).into_iter().flatten() {
                list.push((ProblemPlace::Port((*port).clone()), *problem));
            }
        }
        list.extend(
            self.graph_problems
                .iter()
                .map(|problem| (ProblemPlace::Graph, problem)),
        );
        list
    }
}

impl EditorState {
    /// F8 and Shift+F8: the next or previous problem. Its node is chosen and its place gets the
    /// focus; it is announced, and a request asks to show it. The problems of a check of another
    /// state of the graph are walked through from the start.
    pub(crate) fn walk_problems(
        &mut self,
        context: &EditorContext<'_>,
        forward: bool,
    ) -> EditorOutcome {
        let list = context
            .annotations
            .map(|annotations| annotations.problem_list(context.doc))
            .unwrap_or_default();
        if list.is_empty() {
            self.problem_cursor = None;
            return EditorOutcome::say(vec![Msg::new("graph.problem.none")]);
        }
        let total = list.len();
        let check = context.annotations.map(|annotations| annotations.stamp);
        let walked = self.problem_cursor;
        let walked = walked.filter(|(of, cursor)| Some(*of) == check && *cursor < total);
        let index = match walked {
            Some((_, cursor)) if forward => (cursor + 1) % total,
            Some((_, cursor)) => (cursor + total - 1) % total,
            None if forward => 0,
            None => total - 1,
        };
        self.problem_cursor = check.map(|check| (check, index));
        let (place, problem) = &list[index];
        // The node is chosen as well: that is what marks it among all the others.
        match place {
            crate::ProblemPlace::Node(node) => {
                self.focus = Focus::Node(node.clone());
                self.selection.set([node.clone()]);
            }
            crate::ProblemPlace::Port(port) => {
                self.focus = Focus::Port(port.clone());
                self.selection.set([port.node().clone()]);
            }
            crate::ProblemPlace::Graph => {}
        }
        self.reveal_focus(context);
        let announce = vec![
            Msg::new("graph.problem.position")
                .with("index", int(index + 1))
                .with("total", int(total)),
            Msg::new("graph.problem.code").with("code", crate::Arg::Code(problem.code.clone())),
            problem.what.clone(),
        ];
        EditorOutcome {
            edit: None,
            announce,
            request: Some(CanvasRequest::ShowProblem((*problem).clone())),
        }
    }
}
