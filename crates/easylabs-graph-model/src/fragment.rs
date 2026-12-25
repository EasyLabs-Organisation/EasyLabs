//! Copy, paste and duplicate: parts of a graph as graphs of their own.
//!
//! The clipboard holds a fragment in the graph format of the core ([`Graph::to_json`]), so
//! that it can be read, checked and pasted elsewhere. That format has no places (it refuses
//! unknown fields), so pasted nodes are arranged with [`auto_layout`] and put at the paste
//! point. Duplicating does not go through the clipboard and keeps the arrangement.

use crate::{
    CanvasPoint, CanvasVec, Edit, EditError, GraphDoc, LayoutSpacing, NodeMetrics, PortCatalog,
    WireEnd, auto_layout, fresh_node_id,
};
use easylabs_ir::{Graph, GraphError, GraphLimits, Node, NodeId, SCHEMA_VERSION, check_identifier};
use std::collections::{BTreeMap, BTreeSet};

/// Why a text could not be pasted.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PasteError {
    /// The text is not a graph; the inner error tells why.
    #[error("the text is not a graph: {0}")]
    Graph(GraphError),
    /// The graph has no nodes.
    #[error("the graph has no nodes to paste")]
    Empty,
    /// The nodes do not fit into the document, for example because of the node limit.
    #[error(transparent)]
    Edit(EditError),
}

impl PasteError {
    /// The stable code of this kind of error; a wrapped error reports its own code.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Graph(error) => error.code(),
            Self::Empty => "EL-GRAPH-401",
            Self::Edit(error) => error.code(),
        }
    }
}

/// The nodes of `nodes` as a graph fragment in JSON, for the clipboard: in the order of the
/// node list, with the wires among them and without wires from outside or graph outputs.
pub fn copy_fragment(doc: &GraphDoc, nodes: &BTreeSet<NodeId>) -> Result<String, GraphError> {
    let fragment = Graph {
        schema_version: SCHEMA_VERSION,
        name: doc.graph().name.clone(),
        nodes: doc
            .graph()
            .nodes
            .iter()
            .filter(|node| nodes.contains(&node.id))
            .map(|node| {
                let mut copy = GraphDoc::copy_node(node);
                copy.inputs.retain(|_, source| nodes.contains(&source.node));
                copy
            })
            .collect(),
        outputs: Vec::new(),
    };
    let bytes = fragment.to_json()?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

/// Chooses the ids of copies, one node after the other: an id that is free in `doc` and
/// among the copies so far is kept (when `keep` allows it), any other gets a fresh id of
/// its block. Returns the map from the old id to the new one, first occurrence first.
fn new_ids<'a>(
    doc: &GraphDoc,
    nodes: impl Iterator<Item = &'a Node>,
    keep: bool,
    limits: &GraphLimits,
) -> Result<(Vec<NodeId>, BTreeMap<NodeId, NodeId>), EditError> {
    let mut chosen: Vec<NodeId> = Vec::new();
    let mut taken: BTreeSet<NodeId> = BTreeSet::new();
    let mut map = BTreeMap::new();
    for node in nodes {
        let id = if keep && !doc.contains(&node.id) && !taken.contains(&node.id) {
            check_identifier(node.id.as_str(), limits.max_identifier_bytes).map_err(|fault| {
                EditError::InvalidName {
                    name: node.id.to_string(),
                    fault,
                }
            })?;
            node.id.clone()
        } else {
            fresh_node_id(
                &node.block,
                |candidate| {
                    let candidate = NodeId::new(candidate);
                    doc.contains(&candidate) || taken.contains(&candidate)
                },
                limits.max_identifier_bytes,
            )?
        };
        taken.insert(id.clone());
        map.entry(node.id.clone()).or_insert_with(|| id.clone());
        chosen.push(id);
    }
    Ok((chosen, map))
}

fn check_room(doc: &GraphDoc, adding: usize, limits: &GraphLimits) -> Result<(), EditError> {
    if doc.graph().nodes.len().saturating_add(adding) > limits.max_nodes {
        return Err(EditError::TooManyNodes {
            maximum: limits.max_nodes,
        });
    }
    Ok(())
}

/// The copies of `nodes` under their new ids. A wire between two copied nodes follows the
/// copies; a wire from outside is kept when `keep_outside` and dropped otherwise.
fn copies<'a>(
    nodes: impl Iterator<Item = &'a Node>,
    ids: &[NodeId],
    map: &BTreeMap<NodeId, NodeId>,
    keep_outside: bool,
) -> Vec<Node> {
    nodes
        .zip(ids)
        .map(|(node, id)| {
            let mut copy = GraphDoc::copy_node(node);
            copy.id = id.clone();
            copy.inputs = std::mem::take(&mut copy.inputs)
                .into_iter()
                .filter_map(|(input, mut source)| match map.get(&source.node) {
                    Some(renamed) => {
                        source.node = renamed.clone();
                        Some((input, source))
                    }
                    None => keep_outside.then_some((input, source)),
                })
                .collect();
            copy
        })
        .collect()
}

/// How much further, step by step, nodes that are to go to `places` have to go so that none of
/// them stands on a node of `doc`: two nodes at one place look like one.
fn step_aside(doc: &GraphDoc, places: &[CanvasPoint], step: CanvasVec) -> CanvasVec {
    let near = step.length() / 2.0;
    let mut aside = CanvasVec::default();
    // Not more steps than nodes, whatever stands there.
    for _ in &doc.graph().nodes {
        let is_taken = |place: &CanvasPoint| {
            let mut others = doc.layout().positions.values();
            others.any(|other| CanvasPoint::from_array(*other).distance(*place + aside) < near)
        };
        if !places.iter().any(is_taken) {
            break;
        }
        aside += step;
    }
    aside
}

/// Plans pasting the fragment in `text` with its top left corner at `at`, or a little further
/// down right if a node stands there already.
///
/// Ids that exist in `doc` get fresh ids of their block, and the wires inside the fragment
/// follow; wires to nodes outside the fragment are dropped. Returns the edit and the ids of
/// the new nodes, in the order of the fragment.
pub fn plan_paste(
    doc: &GraphDoc,
    text: &str,
    at: CanvasPoint,
    catalog: &PortCatalog,
    metrics: &NodeMetrics,
    spacing: &LayoutSpacing,
    limits: &GraphLimits,
) -> Result<(Edit, Vec<NodeId>), PasteError> {
    let fragment = Graph::from_json(text.as_bytes()).map_err(PasteError::Graph)?;
    if fragment.nodes.is_empty() {
        return Err(PasteError::Empty);
    }
    check_room(doc, fragment.nodes.len(), limits).map_err(PasteError::Edit)?;
    if !at.is_finite() {
        return Err(PasteError::Edit(EditError::NotFinite {
            what: "the paste point".to_owned(),
        }));
    }
    let (ids, map) = new_ids(doc, fragment.nodes.iter(), true, limits).map_err(PasteError::Edit)?;
    let placed = Graph {
        nodes: copies(fragment.nodes.iter(), &ids, &map, false),
        ..fragment
    };
    let places = auto_layout(&placed, catalog, metrics, spacing);
    let corner = places
        .values()
        .copied()
        .reduce(|low, place| CanvasPoint::new(low.x.min(place.x), low.y.min(place.y)))
        .unwrap_or(at);
    let shift = at - corner;
    let wanted: Vec<_> = places.values().map(|place| *place + shift).collect();
    let step = CanvasVec::new(spacing.row_gap, spacing.row_gap);
    let shift = shift + step_aside(doc, &wanted, step);
    let start = doc.graph().nodes.len();
    let nodes = placed
        .nodes
        .into_iter()
        .map(|node| {
            let at = places.get(&node.id).map(|place| *place + shift);
            (node, at)
        })
        .collect();
    Ok((add_then_wire(nodes, start), ids))
}

/// Plans copies of `nodes` next to them, `offset` away, or as often `offset` further on as a
/// node stands there already. Wires among the copied nodes follow the copies; wires from
/// outside are kept, so a copy reads what its original reads. Returns the edit and the ids of
/// the copies, in the order of the node list.
pub fn plan_duplicate(
    doc: &GraphDoc,
    nodes: &BTreeSet<NodeId>,
    offset: CanvasVec,
    limits: &GraphLimits,
) -> Result<(Edit, Vec<NodeId>), EditError> {
    if let Some(missing) = nodes.iter().find(|node| !doc.contains(node)) {
        return Err(EditError::UnknownNode {
            node: missing.clone(),
        });
    }
    check_room(doc, nodes.len(), limits)?;
    let originals = || {
        doc.graph()
            .nodes
            .iter()
            .filter(|node| nodes.contains(&node.id))
    };
    let (ids, map) = new_ids(doc, originals(), false, limits)?;
    let places = originals().filter_map(|node| doc.position(&node.id));
    let wanted: Vec<_> = places.map(|place| place + offset).collect();
    let offset = offset + step_aside(doc, &wanted, offset);
    let start = doc.graph().nodes.len();
    let nodes = copies(originals(), &ids, &map, true)
        .into_iter()
        .zip(originals())
        .map(|(node, original)| {
            let at = doc.position(&original.id).map(|place| place + offset);
            (node, at)
        })
        .collect();
    Ok((add_then_wire(nodes, start), ids))
}

/// One step that appends `nodes` (each with its place) from `start` of the node list on,
/// then makes the wires among them.
///
/// The wires among the new nodes are separate [`Edit::Connect`]s after every
/// [`Edit::AddNode`], not inputs of the added nodes: undo then cuts these wires first and
/// removes the nodes after, whatever their order in the list, a cycle among them included.
/// Inputs from nodes that were there before stay with the added node.
fn add_then_wire(nodes: Vec<(Node, Option<CanvasPoint>)>, start: usize) -> Edit {
    let added: BTreeSet<NodeId> = nodes.iter().map(|(node, _)| node.id.clone()).collect();
    let mut edits = Vec::with_capacity(nodes.len());
    let mut wires = Vec::new();
    for (offset, (mut node, at)) in nodes.into_iter().enumerate() {
        let (inner, outer): (BTreeMap<_, _>, BTreeMap<_, _>) = std::mem::take(&mut node.inputs)
            .into_iter()
            .partition(|(_, source)| added.contains(&source.node));
        node.inputs = outer;
        wires.extend(inner.into_iter().map(|(input, source)| Edit::Connect {
            to: WireEnd::Input {
                node: node.id.clone(),
                input,
            },
            from: source,
            replaced: None,
        }));
        edits.push(Edit::AddNode {
            node,
            at,
            index: start + offset,
        });
    }
    edits.extend(wires);
    Edit::Group(edits)
}
