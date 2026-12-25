//! What changed in a document after a revision, for layers that keep caches of their own
//! (measured text widths, descriptions for screen readers) and redo only what changed.

use crate::GraphDoc;
use easylabs_ir::NodeId;

/// The parts of a document that changed after a revision; see [`GraphDoc::changes_since`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DocChanges {
    /// Nodes were added, removed or renamed.
    pub structure: bool,
    /// A wire or a graph output was made, changed or removed.
    pub wiring: bool,
    /// The groups changed.
    pub groups: bool,
    /// The model output node moved.
    pub anchor: bool,
    /// The nodes whose place, block, parameters or inputs changed, in the order of the node
    /// list. Nodes that were removed are not in it (see `structure`).
    pub nodes: Vec<NodeId>,
    /// The nodes among [`DocChanges::nodes`] whose block, parameters or inputs changed:
    /// everything but the place. Texts measured for a node stay valid when it only moved.
    pub edited: Vec<NodeId>,
}

impl DocChanges {
    /// Whether nothing changed.
    pub fn is_empty(&self) -> bool {
        !(self.structure || self.wiring || self.groups || self.anchor) && self.nodes.is_empty()
    }
}

impl GraphDoc {
    /// What changed after `revision`. A revision the document never had (larger than
    /// [`GraphDoc::revision`]) counts as "everything changed", so a cache made for another
    /// document is never taken as current.
    ///
    /// Costs time in proportion to the number of nodes, without copying any of them except
    /// the ids of the changed ones.
    pub fn changes_since(&self, revision: u64) -> DocChanges {
        if revision > self.revision {
            let nodes: Vec<NodeId> = self
                .graph
                .nodes
                .iter()
                .map(|node| node.id.clone())
                .collect();
            return DocChanges {
                structure: true,
                wiring: true,
                groups: true,
                anchor: true,
                edited: nodes.clone(),
                nodes,
            };
        }
        let after = |stamp: Option<&u64>| stamp.is_some_and(|stamp| *stamp > revision);
        let mut nodes = Vec::new();
        let mut edited = Vec::new();
        for node in &self.graph.nodes {
            if after(self.changes.node.get(&node.id)) {
                nodes.push(node.id.clone());
                if after(self.changes.edited.get(&node.id)) {
                    edited.push(node.id.clone());
                }
            }
        }
        DocChanges {
            structure: after(Some(&self.changes.structure)),
            wiring: after(Some(&self.changes.wiring)),
            groups: after(Some(&self.changes.groups)),
            anchor: after(Some(&self.changes.anchor)),
            nodes,
            edited,
        }
    }
}
