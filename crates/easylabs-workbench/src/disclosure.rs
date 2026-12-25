//! How much of a node the inspector shows: the main parameters, "Advanced", "Source".

use easylabs_ir::NodeId;
use std::collections::{BTreeMap, BTreeSet};

/// One level of what the inspector shows of a node, from little to much.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Disclosure {
    /// The few parameters everyone needs. Always shown.
    Main,
    /// The parameters under "Advanced".
    Advanced,
    /// The source text of the block.
    Source,
}

/// Which levels are open for which node.
///
/// Every node starts with only [`Disclosure::Main`] shown. The levels are independent of
/// each other: opening the source does not open "Advanced".
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Disclosures {
    open: BTreeMap<NodeId, BTreeSet<Disclosure>>,
}

impl Disclosures {
    /// Whether `level` is shown for `node`. The main parameters always are.
    pub fn is_open(&self, node: &NodeId, level: Disclosure) -> bool {
        level == Disclosure::Main || self.open.get(node).is_some_and(|set| set.contains(&level))
    }

    /// Shows `level` for `node`.
    pub fn open(&mut self, node: &NodeId, level: Disclosure) {
        if level != Disclosure::Main {
            self.open.entry(node.clone()).or_default().insert(level);
        }
    }

    /// Hides `level` for `node`. The main parameters cannot be hidden.
    pub fn close(&mut self, node: &NodeId, level: Disclosure) {
        if let Some(set) = self.open.get_mut(node) {
            set.remove(&level);
            if set.is_empty() {
                self.open.remove(node);
            }
        }
    }

    /// Shows `level` if it is hidden and hides it if it is shown; says whether it is shown
    /// now.
    pub fn toggle(&mut self, node: &NodeId, level: Disclosure) -> bool {
        if self.is_open(node, level) && level != Disclosure::Main {
            self.close(node, level);
        } else {
            self.open(node, level);
        }
        self.is_open(node, level)
    }

    /// Forgets what was shown for `node`, for a node that is gone.
    pub fn forget(&mut self, node: &NodeId) {
        self.open.remove(node);
    }

    /// Keeps the state of the nodes for which `keep` says yes.
    pub fn retain_nodes(&mut self, mut keep: impl FnMut(&NodeId) -> bool) {
        self.open.retain(|node, _| keep(node));
    }

    /// Moves the state of a node that was renamed.
    pub fn rename(&mut self, from: &NodeId, to: &NodeId) {
        if let Some(set) = self.open.remove(from) {
            self.open.insert(to.clone(), set);
        }
    }
}
