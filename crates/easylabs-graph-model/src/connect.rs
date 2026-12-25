//! What may be wired to what, and connecting by keyboard.
//!
//! The editor checks at once what it knows without the core: that the ports exist, that an
//! input is not fed from the data, and that no cycle arises. Whether the tensor shapes fit
//! only the core knows; its answer arrives as [`Annotations`](crate::Annotations).

use crate::text::text;
use crate::{GeometryCache, GraphDoc, Msg, PortAddr, PortCatalog, WireEnd};
use easylabs_ir::{NodeId, PortRef};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

/// What a wire that may be made would do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectPreview {
    /// The output the end reads now and would stop reading.
    pub replaces: Option<PortRef>,
}

/// Why a wire may not be made. Each kind has a stable code.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ConnectRefusal {
    /// The output and the input belong to the same node.
    #[error("a node cannot read its own output")]
    SameNode,
    /// The input is fed from the data, not wired.
    #[error("input \"{input}\" comes from the data and cannot be wired")]
    BatchInput {
        /// The input.
        input: String,
    },
    /// The wire would close a cycle along `path`: from the reading node down to the node
    /// whose output it would read.
    #[error("the wire would close a cycle through {}", path_text(.path))]
    WouldCycle {
        /// The nodes of the cycle, in wiring order.
        path: Vec<NodeId>,
    },
    /// The output or its node does not exist.
    #[error("there is no output {}.{}", .port.node, .port.port)]
    UnknownOutput {
        /// The output.
        port: PortRef,
    },
    /// The input, its node or the model output slot does not exist.
    #[error("there is no such input or model output slot")]
    UnknownInput {
        /// The end.
        end: WireEnd,
    },
    /// The end reads this output already.
    #[error("the wire exists already")]
    AlreadyConnected,
}

fn path_text(path: &[NodeId]) -> String {
    path.iter()
        .map(NodeId::as_str)
        .collect::<Vec<_>>()
        .join(" → ")
}

impl ConnectRefusal {
    /// The stable code of this kind of refusal.
    pub fn code(&self) -> &'static str {
        match self {
            Self::SameNode => "EL-GRAPH-301",
            Self::BatchInput { .. } => "EL-GRAPH-302",
            Self::WouldCycle { .. } => "EL-GRAPH-303",
            Self::UnknownOutput { .. } => "EL-GRAPH-304",
            Self::UnknownInput { .. } => "EL-GRAPH-305",
            Self::AlreadyConnected => "EL-GRAPH-306",
        }
    }

    /// The refusal as a text for the person.
    pub fn message(&self) -> Msg {
        match self {
            Self::SameNode => Msg::new("graph.connect.refused.same_node"),
            Self::BatchInput { input } => {
                Msg::new("graph.connect.refused.batch_input").with("input", text(input))
            }
            Self::WouldCycle { path } => {
                Msg::new("graph.connect.refused.cycle").with("path", text(path_text(path)))
            }
            Self::UnknownOutput { port } => Msg::new("graph.connect.refused.unknown_output")
                .with("output", text(format!("{}.{}", port.node, port.port))),
            Self::UnknownInput { .. } => Msg::new("graph.connect.refused.unknown_input"),
            Self::AlreadyConnected => Msg::new("graph.connect.refused.already_connected"),
        }
    }
}

/// Whether a wire from the output `from` to `to` may be made, and what it would replace.
///
/// A graph output end at the position after the last output is the free slot: the wire
/// appends a model output. Whether the graph may have one more output is a limit of the
/// safety profile, checked when the edit is planned.
pub fn can_connect(
    doc: &GraphDoc,
    catalog: &PortCatalog,
    from: &PortRef,
    to: &WireEnd,
) -> Result<ConnectPreview, ConnectRefusal> {
    let unknown_output = || ConnectRefusal::UnknownOutput { port: from.clone() };
    let source = doc.node(&from.node).ok_or_else(unknown_output)?;
    if !catalog.ports_of(source, doc.graph()).has_output(&from.port) {
        return Err(unknown_output());
    }
    let unknown_input = || ConnectRefusal::UnknownInput { end: to.clone() };
    let replaces = match to {
        WireEnd::Input { node, input } => {
            let reader = doc.node(node).ok_or_else(unknown_input)?;
            let ports = catalog.ports_of(reader, doc.graph());
            let port = ports.input(input).ok_or_else(unknown_input)?;
            if *node == from.node {
                return Err(ConnectRefusal::SameNode);
            }
            if port.from_batch {
                return Err(ConnectRefusal::BatchInput {
                    input: input.clone(),
                });
            }
            if let Some(path) = upstream_path(doc, &from.node, node) {
                return Err(ConnectRefusal::WouldCycle { path });
            }
            reader.inputs.get(input).cloned()
        }
        WireEnd::GraphOutput { position } => {
            let outputs = &doc.graph().outputs;
            if *position > outputs.len() {
                return Err(unknown_input());
            }
            outputs.get(*position).cloned()
        }
    };
    if replaces.as_ref() == Some(from) {
        return Err(ConnectRefusal::AlreadyConnected);
    }
    Ok(ConnectPreview { replaces })
}

/// The chain of wires from `target` down to `start`, if `target` lies upstream of `start`:
/// `[target, …, start]`. Searched upstream from `start` along the inputs.
fn upstream_path(doc: &GraphDoc, start: &NodeId, target: &NodeId) -> Option<Vec<NodeId>> {
    let mut parent: BTreeMap<&NodeId, &NodeId> = BTreeMap::new();
    let mut queue = VecDeque::from([start]);
    let mut seen = BTreeSet::from([start]);
    while let Some(current) = queue.pop_front() {
        if current == target {
            let mut path = vec![current.clone()];
            let mut step = current;
            while let Some(next) = parent.get(step) {
                path.push((*next).clone());
                step = next;
            }
            return Some(path);
        }
        for source in doc
            .node(current)
            .into_iter()
            .flat_map(|node| node.inputs.values())
        {
            if seen.insert(&source.node) {
                parent.insert(&source.node, current);
                queue.push_back(&source.node);
            }
        }
    }
    None
}

/// Every node upstream of `start`, `start` included: wiring `start` into any of them would
/// close a cycle.
fn upstream_of<'a>(doc: &'a GraphDoc, start: &'a NodeId) -> BTreeSet<&'a NodeId> {
    let mut seen = BTreeSet::from([start]);
    let mut queue = vec![start];
    while let Some(current) = queue.pop() {
        for source in doc
            .node(current)
            .into_iter()
            .flat_map(|node| node.inputs.values())
        {
            if seen.insert(&source.node) {
                queue.push(&source.node);
            }
        }
    }
    seen
}

/// One end a wire from the session's output may go to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectCandidate {
    /// The end.
    pub to: WireEnd,
    /// What the wire would replace there.
    pub replaces: Option<PortRef>,
}

/// Connecting by keyboard: the output to connect from, the ends it may go to, nearest
/// first, and the one chosen now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectSession {
    /// The output.
    pub from: PortRef,
    /// The ends that [`can_connect`] allows, nearest to the output first.
    pub candidates: Vec<ConnectCandidate>,
    /// The chosen candidate.
    pub index: usize,
}

impl ConnectSession {
    /// Starts connecting from `from`: every end that [`can_connect`] allows, nearest to the
    /// output first (ties in the order of the ends). The nodes that would close a cycle
    /// are found in one pass over the graph, not once per end.
    pub fn start(
        doc: &GraphDoc,
        catalog: &PortCatalog,
        cache: &GeometryCache,
        from: PortRef,
    ) -> Self {
        let mut candidates: Vec<(f32, ConnectCandidate)> = Vec::new();
        let source_ok = doc
            .node(&from.node)
            .is_some_and(|node| catalog.ports_of(node, doc.graph()).has_output(&from.port));
        if source_ok {
            // Upstream of the output, its own node included: same node or a cycle.
            let blocked = upstream_of(doc, &from.node);
            let origin = cache.port_position(&PortAddr::Output {
                node: from.node.clone(),
                port: from.port.clone(),
            });
            let mut offer = |to: WireEnd, replaces: Option<&PortRef>, at| {
                if replaces == Some(&from) {
                    return;
                }
                let distance = match (origin, at) {
                    (Some(origin), Some(at)) => origin.distance(at),
                    _ => f32::INFINITY,
                };
                let replaces = replaces.cloned();
                candidates.push((distance, ConnectCandidate { to, replaces }));
            };
            for node in &doc.graph().nodes {
                if blocked.contains(&node.id) {
                    continue;
                }
                for input in &catalog.ports_of(node, doc.graph()).inputs {
                    if input.from_batch {
                        continue;
                    }
                    let at = cache
                        .node(&node.id)
                        .and_then(|shape| shape.input(&input.name));
                    let to = WireEnd::Input {
                        node: node.id.clone(),
                        input: input.name.clone(),
                    };
                    offer(to, node.inputs.get(&input.name), at);
                }
            }
            let outputs = &doc.graph().outputs;
            for position in 0..=outputs.len() {
                let at = cache.slot_position(position);
                offer(WireEnd::GraphOutput { position }, outputs.get(position), at);
            }
        }
        candidates.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.to.cmp(&b.1.to)));
        Self {
            from,
            candidates: candidates
                .into_iter()
                .map(|(_, candidate)| candidate)
                .collect(),
            index: 0,
        }
    }

    /// The chosen candidate, if there is any.
    pub fn current(&self) -> Option<&ConnectCandidate> {
        self.candidates.get(self.index)
    }

    /// Chooses the next candidate, or the previous one; at the ends it wraps around.
    pub fn step(&mut self, forward: bool) {
        let count = self.candidates.len();
        if count == 0 {
            return;
        }
        self.index = if forward {
            (self.index + 1) % count
        } else {
            (self.index + count - 1) % count
        };
    }
}
