//! The document the editor works on: a graph of the core and its layout.

use crate::fast_hash::FastMap;
use crate::{CanvasPoint, EditError, GraphLayout, SavedView, Wire, WireEnd, WireId};
use easylabs_ir::{Graph, Node, NodeId, PortRef};
use std::sync::atomic::{AtomicU64, Ordering};

/// Which document something belongs to. Every document [`GraphDoc::new`] makes gets a new
/// one; a clone keeps it, so that what was worked out on a copy (on a worker thread, for
/// example) still fits the document it was copied from.
///
/// The revision alone does not say this: every new document starts at revision 0.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub struct DocId(u64);

impl DocId {
    /// A new identity, never handed out before in this program. The default (0) is never
    /// handed out: it belongs to no document.
    fn fresh() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Self(NEXT.fetch_add(1, Ordering::Relaxed))
    }
}

/// One document at one revision: what a result worked out in the background is valid for.
/// The default belongs to no document.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct DocStamp {
    /// The document.
    pub doc: DocId,
    /// Its revision.
    pub revision: u64,
}

/// A graph together with the places of its nodes, and a revision that counts its changes.
///
/// The graph stays the format of the core; nothing of the editor goes into it. Changes go
/// through [`GraphDoc::apply`] with an [`Edit`](crate::Edit), so that every change can be
/// undone. Lookups by node id take constant time.
#[derive(Debug)]
pub struct GraphDoc {
    pub(crate) id: DocId,
    pub(crate) graph: Graph,
    pub(crate) layout: GraphLayout,
    pub(crate) revision: u64,
    /// The place of every node in the node list.
    pub(crate) index: FastMap<NodeId, usize>,
    /// The group every grouped node lies in directly, by its place in the group list.
    pub(crate) member_of: FastMap<NodeId, usize>,
    pub(crate) changes: Changes,
}

/// The revision at which parts of the document last changed, for caches that rebuild only
/// what changed.
#[derive(Debug, Clone, Default)]
pub(crate) struct Changes {
    /// Per node: its place, block, parameters or inputs.
    pub(crate) node: FastMap<NodeId, u64>,
    /// Per node: its block, parameters or inputs, not its place.
    pub(crate) edited: FastMap<NodeId, u64>,
    /// Any wire, any graph output.
    pub(crate) wiring: u64,
    /// The set of node ids (add, remove, rename).
    pub(crate) structure: u64,
    /// The place of the model output node.
    pub(crate) anchor: u64,
    /// The groups.
    pub(crate) groups: u64,
}

impl Changes {
    /// Notes that the content of `node` (block, parameters, inputs) changed at `stamp`.
    pub(crate) fn edit(&mut self, node: NodeId, stamp: u64) {
        self.node.insert(node.clone(), stamp);
        self.edited.insert(node, stamp);
    }

    /// Forgets a node that left the document.
    pub(crate) fn forget(&mut self, node: &NodeId) {
        self.node.remove(node);
        self.edited.remove(node);
    }
}

/// What [`GraphDoc::new`] had to correct in the layout.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LayoutReport {
    /// Nodes the layout placed that are not in the graph; their places were dropped.
    pub dropped: Vec<NodeId>,
    /// Nodes of the graph without a usable place; they need one from
    /// [`auto_layout`](crate::auto_layout) or [`GraphDoc::place_unrecorded`].
    pub unplaced: Vec<NodeId>,
}

impl Clone for GraphDoc {
    fn clone(&self) -> Self {
        crate::copy_count::count_graph_copy();
        Self {
            id: self.id,
            graph: self.graph.clone(),
            layout: self.layout.clone(),
            revision: self.revision,
            index: self.index.clone(),
            member_of: self.member_of.clone(),
            changes: self.changes.clone(),
        }
    }
}

impl GraphDoc {
    /// The document of `graph` with `layout`, at revision 0.
    ///
    /// Places of nodes that are not in the graph and places that are not finite are
    /// dropped; both, and the nodes without a place, are listed in the report. Group members
    /// that are not in the graph are dropped as well and listed with the dropped places;
    /// a group left with nothing in it goes with them. Stored places of other flow
    /// directions keep only nodes of the graph.
    ///
    /// Refused is a graph that uses one node id twice ([`EditError::NodeExists`]): the
    /// editor addresses nodes by id; and groups that break a rule of
    /// [`check_groups`](crate::check_groups) ([`EditError::InvalidGroups`]).
    pub fn new(graph: Graph, mut layout: GraphLayout) -> Result<(Self, LayoutReport), EditError> {
        let mut index = FastMap::with_capacity_and_hasher(graph.nodes.len(), Default::default());
        for (position, node) in graph.nodes.iter().enumerate() {
            if index.insert(node.id.clone(), position).is_some() {
                return Err(EditError::NodeExists {
                    node: node.id.clone(),
                });
            }
        }
        let mut report = LayoutReport::default();
        layout.positions.retain(|node, place| {
            if !index.contains_key(node) {
                report.dropped.push(node.clone());
                false
            } else {
                place.iter().all(|value| value.is_finite())
            }
        });
        if layout
            .output_anchor
            .is_some_and(|anchor| !anchor.iter().all(|value| value.is_finite()))
        {
            layout.output_anchor = None;
        }
        crate::check_groups(&layout.groups)
            .map_err(|detail| EditError::InvalidGroups { detail })?;
        for node in crate::groups::prune_groups(&mut layout.groups, |node| index.contains_key(node))
        {
            if !report.dropped.contains(&node) {
                report.dropped.push(node);
            }
        }
        let current = layout.flow;
        layout.other_flows.retain(|flow, _| *flow != current);
        for stored in layout.other_flows.values_mut() {
            stored.positions.retain(|node, place| {
                index.contains_key(node) && place.iter().all(|value| value.is_finite())
            });
        }
        let member_of = crate::groups::member_index(&layout.groups);
        report.unplaced = graph
            .nodes
            .iter()
            .filter(|node| !layout.positions.contains_key(&node.id))
            .map(|node| node.id.clone())
            .collect();
        let doc = Self {
            id: DocId::fresh(),
            graph,
            layout,
            revision: 0,
            index,
            member_of,
            changes: Changes::default(),
        };
        Ok((doc, report))
    }

    /// The graph.
    pub fn graph(&self) -> &Graph {
        &self.graph
    }

    /// The layout.
    pub fn layout(&self) -> &GraphLayout {
        &self.layout
    }

    /// The identity of this document; see [`DocId`].
    pub fn id(&self) -> DocId {
        self.id
    }

    /// This document at its current revision.
    pub fn stamp(&self) -> DocStamp {
        DocStamp {
            doc: self.id,
            revision: self.revision,
        }
    }

    /// The number of changes since the document was made. Every applied edit, including
    /// an undo, counts one.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// Graph and layout, for saving.
    pub fn into_parts(self) -> (Graph, GraphLayout) {
        (self.graph, self.layout)
    }

    /// The node with this id.
    pub fn node(&self, id: &NodeId) -> Option<&Node> {
        self.index
            .get(id)
            .and_then(|index| self.graph.nodes.get(*index))
    }

    /// The place of the node with this id in the node list.
    pub fn node_index(&self, id: &NodeId) -> Option<usize> {
        self.index.get(id).copied()
    }

    /// Whether a node has this id.
    pub fn contains(&self, id: &NodeId) -> bool {
        self.index.contains_key(id)
    }

    /// The top left corner of the node on the canvas, if it has a place.
    pub fn position(&self, id: &NodeId) -> Option<CanvasPoint> {
        self.layout
            .positions
            .get(id)
            .map(|place| CanvasPoint::from_array(*place))
    }

    /// The top left corner of the model output node, if it has a place.
    pub fn output_anchor(&self) -> Option<CanvasPoint> {
        self.layout.output_anchor.map(CanvasPoint::from_array)
    }

    /// The output that `end` reads, if it is wired.
    pub fn source_of(&self, end: &WireEnd) -> Option<&PortRef> {
        match end {
            WireEnd::Input { node, input } => self.node(node)?.inputs.get(input),
            WireEnd::GraphOutput { position } => self.graph.outputs.get(*position),
        }
    }

    /// Every wire: the inputs of the nodes in list order, then the graph outputs.
    pub fn wires(&self) -> Vec<Wire> {
        let inputs = self.graph.nodes.iter().flat_map(|node| {
            node.inputs.iter().map(|(input, from)| Wire {
                id: WireId(WireEnd::Input {
                    node: node.id.clone(),
                    input: input.clone(),
                }),
                from: from.clone(),
            })
        });
        let outputs = self
            .graph
            .outputs
            .iter()
            .enumerate()
            .map(|(position, from)| Wire {
                id: WireId(WireEnd::GraphOutput { position }),
                from: from.clone(),
            });
        inputs.chain(outputs).collect()
    }

    /// Every wire that reads an output of `id`, with the output it reads: inputs of nodes in
    /// list order, then graph outputs.
    pub fn readers_of(&self, id: &NodeId) -> Vec<(WireEnd, PortRef)> {
        let inputs = self.graph.nodes.iter().flat_map(|node| {
            node.inputs
                .iter()
                .filter(|(_, from)| from.node == *id)
                .map(|(input, from)| {
                    let end = WireEnd::Input {
                        node: node.id.clone(),
                        input: input.clone(),
                    };
                    (end, from.clone())
                })
        });
        let outputs = self
            .graph
            .outputs
            .iter()
            .enumerate()
            .filter(|(_, from)| from.node == *id)
            .map(|(position, from)| (WireEnd::GraphOutput { position }, from.clone()));
        inputs.chain(outputs).collect()
    }

    /// Places nodes and the model output without an edit, for example the nodes that
    /// [`GraphDoc::new`] reported as unplaced. This is no step of the history: use it when a
    /// document is opened, not for changes by the user. Places that are not finite and
    /// unknown nodes are skipped. Counts as a change of the revision.
    pub fn place_unrecorded(
        &mut self,
        places: impl IntoIterator<Item = (NodeId, CanvasPoint)>,
        output_anchor: Option<CanvasPoint>,
    ) {
        let next = self.revision + 1;
        for (node, place) in places {
            if place.is_finite() && self.index.contains_key(&node) {
                self.layout.positions.insert(node.clone(), place.to_array());
                self.changes.node.insert(node, next);
            }
        }
        if let Some(anchor) = output_anchor.filter(|anchor| anchor.is_finite()) {
            self.layout.output_anchor = Some(anchor.to_array());
            self.changes.anchor = next;
        }
        self.revision = next;
    }

    /// Stores the view for the next save. No step of the history and no change of the
    /// revision: the view is not part of the content.
    pub fn set_saved_view(&mut self, view: Option<SavedView>) {
        self.layout.view = view;
    }

    /// A copy of one node of the document, counted for the copy check of the `testing`
    /// feature.
    pub(crate) fn copy_node(node: &Node) -> Node {
        crate::copy_count::count_node_copy();
        node.clone()
    }
}
