//! The selected nodes.

use crate::GraphDoc;
use easylabs_ir::NodeId;
use std::collections::BTreeSet;

/// The selected nodes, by id.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Selection {
    nodes: BTreeSet<NodeId>,
}

impl Selection {
    /// Nothing selected.
    pub fn new() -> Self {
        Self::default()
    }

    /// Whether the node is selected.
    pub fn contains(&self, node: &NodeId) -> bool {
        self.nodes.contains(node)
    }

    /// Selects the node; `false` if it was selected already.
    pub fn insert(&mut self, node: NodeId) -> bool {
        self.nodes.insert(node)
    }

    /// Deselects the node; `false` if it was not selected.
    pub fn remove(&mut self, node: &NodeId) -> bool {
        self.nodes.remove(node)
    }

    /// Selects the node if it was not selected and deselects it otherwise; `true` if it is
    /// selected now.
    pub fn toggle(&mut self, node: &NodeId) -> bool {
        if self.nodes.remove(node) {
            false
        } else {
            self.nodes.insert(node.clone());
            true
        }
    }

    /// Selects exactly these nodes.
    pub fn set(&mut self, nodes: impl IntoIterator<Item = NodeId>) {
        self.nodes = nodes.into_iter().collect();
    }

    /// Deselects everything.
    pub fn clear(&mut self) {
        self.nodes.clear();
    }

    /// The number of selected nodes.
    pub fn len(&self) -> usize {
        self.nodes.len()
    }

    /// Whether nothing is selected.
    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }

    /// The selected nodes, by id.
    pub fn iter(&self) -> impl Iterator<Item = &NodeId> {
        self.nodes.iter()
    }

    /// The selected nodes as a set.
    pub fn nodes(&self) -> &BTreeSet<NodeId> {
        &self.nodes
    }

    /// Deselects nodes that `doc` no longer has, for example after an undo.
    pub fn retain_existing(&mut self, doc: &GraphDoc) {
        self.nodes.retain(|node| doc.contains(node));
    }
}
