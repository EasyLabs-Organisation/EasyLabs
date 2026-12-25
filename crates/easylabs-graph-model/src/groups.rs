//! Groups of nodes: named sets of nodes that are drawn in a frame or, collapsed, as one
//! box, and that may hold further groups.
//!
//! Groups live in the layout file next to the places of the nodes; the graph of the core
//! knows nothing of them. A node belongs to at most one group directly; the groups form a
//! forest through [`NodeGroup::parent`]. Every change of the groups is one
//! [`Edit::SetGroups`](crate::Edit::SetGroups) that carries the groups before and after, so
//! undo restores them exactly.

use crate::GraphDoc;
use crate::fast_hash::{FastMap, FastSet};
use easylabs_ir::NodeId;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// Nodes that belong together, drawn in a frame or, collapsed, as one box.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NodeGroup {
    /// The id of the group: not empty, unique among the groups of a layout.
    pub id: String,
    /// The title shown at the group.
    pub title: String,
    /// A short note shown next to the title, for example the number of parameters.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// The group this group lies in, if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    /// The nodes that lie directly in this group, not in one of its inner groups.
    #[serde(default)]
    pub members: BTreeSet<NodeId>,
    /// Whether the group is shown as one box; its nodes and inner groups are then hidden.
    #[serde(default, skip_serializing_if = "is_false")]
    pub collapsed: bool,
}

fn is_false(value: &bool) -> bool {
    !*value
}

impl NodeGroup {
    /// An open group without a parent and without a note.
    pub fn new(
        id: impl Into<String>,
        title: impl Into<String>,
        members: impl IntoIterator<Item = NodeId>,
    ) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            note: None,
            parent: None,
            members: members.into_iter().collect(),
            collapsed: false,
        }
    }
}

/// Checks the rules of a list of groups and says which one is broken: every id is not empty
/// and unique, every parent is another group of the list, the parents form no cycle, no
/// node is in two groups, and every group holds a node or an inner group.
pub fn check_groups(groups: &[NodeGroup]) -> Result<(), String> {
    let mut ids: FastSet<&str> = FastSet::default();
    for group in groups {
        if group.id.is_empty() {
            return Err("a group has an empty id".to_owned());
        }
        if !ids.insert(group.id.as_str()) {
            return Err(format!("the group id \"{}\" is used twice", group.id));
        }
    }
    let parents: FastMap<&str, Option<&str>> = groups
        .iter()
        .map(|group| (group.id.as_str(), group.parent.as_deref()))
        .collect();
    let mut has_child: FastSet<&str> = FastSet::default();
    for group in groups {
        if let Some(parent) = group.parent.as_deref() {
            if !ids.contains(parent) {
                return Err(format!(
                    "group \"{}\" lies in an unknown group \"{parent}\"",
                    group.id
                ));
            }
            has_child.insert(parent);
        }
        let mut step = group.parent.as_deref();
        for _ in 0..groups.len() {
            match step {
                Some(id) if id == group.id => {
                    return Err(format!("group \"{}\" lies in itself", group.id));
                }
                Some(id) => step = parents.get(id).copied().flatten(),
                None => break,
            }
        }
    }
    let mut seen: FastSet<&NodeId> = FastSet::default();
    for group in groups {
        if let Some(node) = group.members.iter().find(|node| !seen.insert(*node)) {
            return Err(format!("node \"{node}\" is in two groups"));
        }
        if group.members.is_empty() && !has_child.contains(group.id.as_str()) {
            return Err(format!("group \"{}\" holds nothing", group.id));
        }
    }
    Ok(())
}

/// Drops the members that `keep` refuses, then every group that holds nothing any more,
/// inner ones first. Returns the dropped members.
pub(crate) fn prune_groups(
    groups: &mut Vec<NodeGroup>,
    keep: impl Fn(&NodeId) -> bool,
) -> Vec<NodeId> {
    let mut dropped = Vec::new();
    for group in groups.iter_mut() {
        group.members.retain(|node| {
            let kept = keep(node);
            if !kept {
                dropped.push(node.clone());
            }
            kept
        });
    }
    loop {
        let parents: FastSet<String> = groups
            .iter()
            .filter_map(|group| group.parent.clone())
            .collect();
        let before = groups.len();
        groups.retain(|group| !group.members.is_empty() || parents.contains(&group.id));
        if groups.len() == before {
            return dropped;
        }
    }
}

/// The group of every grouped node, by the position of the group in the list.
pub(crate) fn member_index(groups: &[NodeGroup]) -> FastMap<NodeId, usize> {
    groups
        .iter()
        .enumerate()
        .flat_map(|(position, group)| {
            group
                .members
                .iter()
                .map(move |node| (node.clone(), position))
        })
        .collect()
}

impl GraphDoc {
    /// The groups, in the order of the layout file.
    pub fn groups(&self) -> &[NodeGroup] {
        &self.layout.groups
    }

    /// The group with this id.
    pub fn group(&self, id: &str) -> Option<&NodeGroup> {
        self.layout.groups.iter().find(|group| group.id == id)
    }

    /// The group `node` lies in directly.
    pub fn group_of(&self, node: &NodeId) -> Option<&NodeGroup> {
        self.member_of
            .get(node)
            .and_then(|position| self.layout.groups.get(*position))
    }

    /// The groups that lie directly in `parent` (`None`: the groups at the top), in the
    /// order of the layout file.
    pub fn child_groups(&self, parent: Option<&str>) -> Vec<&NodeGroup> {
        self.layout
            .groups
            .iter()
            .filter(|group| group.parent.as_deref() == parent)
            .collect()
    }

    /// The group with this id and every group around it, inside out.
    pub fn group_chain(&self, id: &str) -> Vec<&NodeGroup> {
        let mut chain = Vec::new();
        let mut step = self.group(id);
        while let Some(group) = step {
            if chain.len() > self.layout.groups.len() {
                break;
            }
            chain.push(group);
            step = group
                .parent
                .as_deref()
                .and_then(|parent| self.group(parent));
        }
        chain
    }

    /// Every node in the group `id` and its inner groups, in the order of the node list.
    pub fn group_nodes(&self, id: &str) -> Vec<NodeId> {
        let inside = self.groups_within(id);
        let mut nodes: Vec<(usize, NodeId)> = self
            .layout
            .groups
            .iter()
            .filter(|group| inside.contains(group.id.as_str()))
            .flat_map(|group| group.members.iter())
            .filter_map(|node| Some((self.node_index(node)?, node.clone())))
            .collect();
        nodes.sort_unstable_by_key(|(index, _)| *index);
        nodes.into_iter().map(|(_, node)| node).collect()
    }

    /// The ids of the group `id` and every group inside it.
    pub fn groups_within(&self, id: &str) -> BTreeSet<&str> {
        let mut inside: BTreeSet<&str> = BTreeSet::new();
        let Some(group) = self.group(id) else {
            return inside;
        };
        inside.insert(group.id.as_str());
        loop {
            let before = inside.len();
            for group in &self.layout.groups {
                if group
                    .parent
                    .as_deref()
                    .is_some_and(|parent| inside.contains(parent))
                {
                    inside.insert(group.id.as_str());
                }
            }
            if inside.len() == before {
                return inside;
            }
        }
    }

    /// The outermost collapsed group that hides `node`, if any: the box the node is drawn
    /// as.
    pub fn hidden_by(&self, node: &NodeId) -> Option<&NodeGroup> {
        let group = self.group_of(node)?;
        self.group_chain(&group.id)
            .into_iter()
            .rev()
            .find(|group| group.collapsed)
    }

    /// The outermost collapsed group around the group `id` itself (not counting it), if any.
    pub fn group_hidden_by(&self, id: &str) -> Option<&NodeGroup> {
        self.group_chain(id)
            .into_iter()
            .skip(1)
            .rev()
            .find(|group| group.collapsed)
    }
}
