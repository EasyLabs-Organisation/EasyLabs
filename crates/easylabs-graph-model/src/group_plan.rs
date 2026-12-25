//! Planning changes of the groups: make, dissolve, collapse, open, rename and move a group.
//! Every plan reads the document and changes nothing.

use crate::fast_hash::FastSet;
use crate::groups::prune_groups;
use crate::{CanvasVec, Edit, EditError, GraphDoc, NodeGroup, check_groups};
use easylabs_ir::NodeId;
use std::collections::BTreeSet;

impl GraphDoc {
    /// An id for a new group that no group has yet: `group_1`, `group_2`, …
    pub fn fresh_group_id(&self) -> String {
        let taken: FastSet<&str> = self
            .groups()
            .iter()
            .map(|group| group.id.as_str())
            .collect();
        (1..)
            .map(|number: u64| format!("group_{number}"))
            .find(|id| !taken.contains(id.as_str()))
            .unwrap_or_default()
    }

    /// Makes a group titled `title` of `nodes`; its id is [`GraphDoc::fresh_group_id`].
    ///
    /// A group whose nodes, inner groups included, are all among `nodes` moves into the new
    /// group whole; the other nodes leave their groups and lie in the new group directly.
    /// The new group lies in the innermost group that held all of that before, or at the
    /// top. A group left with nothing is dissolved.
    ///
    /// Refused: no nodes ([`EditError::NothingToGroup`]) and unknown nodes.
    pub fn plan_group(&self, nodes: &BTreeSet<NodeId>, title: &str) -> Result<Edit, EditError> {
        if nodes.is_empty() {
            return Err(EditError::NothingToGroup);
        }
        if let Some(node) = nodes.iter().find(|node| !self.contains(node)) {
            return Err(EditError::UnknownNode { node: node.clone() });
        }
        let covered: FastSet<&str> = self
            .groups()
            .iter()
            .map(|group| group.id.as_str())
            .filter(|id| {
                let inside = self.group_nodes(id);
                !inside.is_empty() && inside.iter().all(|node| nodes.contains(node))
            })
            .collect();
        let is_covered = |id: Option<&str>| id.is_some_and(|id| covered.contains(id));
        let tops: Vec<&NodeGroup> = self
            .groups()
            .iter()
            .filter(|group| covered.contains(group.id.as_str()))
            .filter(|group| !is_covered(group.parent.as_deref()))
            .collect();
        let loose: Vec<&NodeId> = nodes
            .iter()
            .filter(|node| !is_covered(self.group_of(node).map(|group| group.id.as_str())))
            .collect();
        let mut containers: Vec<Option<&str>> = loose
            .iter()
            .map(|node| self.group_of(node).map(|group| group.id.as_str()))
            .collect();
        containers.extend(tops.iter().map(|group| group.parent.as_deref()));
        let parent = self.common_container(&containers);
        let id = self.fresh_group_id();
        let mut after = self.groups().to_vec();
        for group in &mut after {
            group.members.retain(|node| !loose.contains(&node));
            if tops.iter().any(|top| top.id == group.id) {
                group.parent = Some(id.clone());
            }
        }
        after.push(NodeGroup {
            id: id.clone(),
            title: title.to_owned(),
            note: None,
            parent,
            members: loose.into_iter().cloned().collect(),
            collapsed: false,
        });
        prune_groups(&mut after, |_| true);
        self.set_groups_edit(after)
    }

    /// Dissolves the group `id`: its nodes and inner groups move to the group around it, or
    /// to the top.
    pub fn plan_ungroup(&self, id: &str) -> Result<Edit, EditError> {
        let group = self.require_group(id)?.clone();
        let mut after: Vec<NodeGroup> = self
            .groups()
            .iter()
            .filter(|found| found.id != id)
            .cloned()
            .collect();
        for found in &mut after {
            if found.parent.as_deref() == Some(id) {
                found.parent = group.parent.clone();
            }
            if Some(&found.id) == group.parent.as_ref() {
                found.members.extend(group.members.iter().cloned());
            }
        }
        self.set_groups_edit(after)
    }

    /// Collapses the group `id` into one box, or opens it; `None` if it is so already.
    pub fn plan_collapse(&self, id: &str, collapsed: bool) -> Result<Option<Edit>, EditError> {
        if self.require_group(id)?.collapsed == collapsed {
            return Ok(None);
        }
        self.change_group(id, |group| group.collapsed = collapsed)
            .map(Some)
    }

    /// Gives the group `id` a new title and note; `None` if they are the same.
    pub fn plan_retitle_group(
        &self,
        id: &str,
        title: &str,
        note: Option<&str>,
    ) -> Result<Option<Edit>, EditError> {
        let group = self.require_group(id)?;
        if group.title == title && group.note.as_deref() == note {
            return Ok(None);
        }
        self.change_group(id, |group| {
            group.title = title.to_owned();
            group.note = note.map(str::to_owned);
        })
        .map(Some)
    }

    /// Moves every placed node of the group `id`, inner groups included, by `by`.
    pub fn plan_move_group(&self, id: &str, by: CanvasVec) -> Result<Edit, EditError> {
        self.require_group(id)?;
        let moves: Vec<_> = self
            .group_nodes(id)
            .into_iter()
            .filter_map(|node| {
                let at = self.position(&node)?;
                Some((node, at + by))
            })
            .collect();
        self.plan_move(&moves)
    }

    /// The edit that takes `nodes` out of their groups and dissolves the groups left with
    /// nothing, as needed before the nodes are removed; `None` if none of them is grouped.
    pub(crate) fn plan_leave_groups(&self, nodes: &BTreeSet<NodeId>) -> Option<Edit> {
        if !nodes.iter().any(|node| self.group_of(node).is_some()) {
            return None;
        }
        let mut after = self.groups().to_vec();
        prune_groups(&mut after, |node| !nodes.contains(node));
        Some(Edit::SetGroups {
            before: self.groups().to_vec(),
            after,
        })
    }

    fn require_group(&self, id: &str) -> Result<&NodeGroup, EditError> {
        self.group(id).ok_or_else(|| EditError::UnknownGroup {
            group: id.to_owned(),
        })
    }

    fn change_group(
        &self,
        id: &str,
        change: impl FnOnce(&mut NodeGroup),
    ) -> Result<Edit, EditError> {
        let mut after = self.groups().to_vec();
        if let Some(group) = after.iter_mut().find(|group| group.id == id) {
            change(group);
        }
        self.set_groups_edit(after)
    }

    fn set_groups_edit(&self, after: Vec<NodeGroup>) -> Result<Edit, EditError> {
        check_groups(&after).map_err(|detail| EditError::InvalidGroups { detail })?;
        Ok(Edit::SetGroups {
            before: self.groups().to_vec(),
            after,
        })
    }

    /// The innermost group that is or holds every one of `containers` (`None`: the top).
    fn common_container(&self, containers: &[Option<&str>]) -> Option<String> {
        let chains: Vec<Vec<&str>> = containers
            .iter()
            .map(|container| match container {
                Some(id) => {
                    let mut chain: Vec<&str> = self
                        .group_chain(id)
                        .into_iter()
                        .map(|group| group.id.as_str())
                        .collect();
                    chain.reverse();
                    chain
                }
                None => Vec::new(),
            })
            .collect();
        let first = chains.first()?;
        let mut common: Option<&str> = None;
        for (depth, id) in first.iter().enumerate() {
            if chains.iter().all(|chain| chain.get(depth) == Some(id)) {
                common = Some(id);
            } else {
                break;
            }
        }
        common.map(str::to_owned)
    }
}
