//! Applying the edits that change only the layout: the groups and the flow direction.

use crate::groups::member_index;
use crate::{EditError, FlowDirection, FlowState, GraphDoc, NodeGroup, check_groups};
use easylabs_ir::NodeId;
use std::collections::BTreeMap;

impl GraphDoc {
    /// [`Edit::SetGroups`](crate::Edit::SetGroups): checked, then the whole list replaced.
    pub(crate) fn set_groups(
        &mut self,
        before: &[NodeGroup],
        after: &[NodeGroup],
        stamp: u64,
    ) -> Result<(), EditError> {
        if self.layout.groups != before {
            return Err(EditError::Stale {
                detail: "the groups have changed".to_owned(),
            });
        }
        check_groups(after).map_err(|detail| EditError::InvalidGroups { detail })?;
        if let Some(node) = after
            .iter()
            .flat_map(|group| group.members.iter())
            .find(|node| !self.contains(node))
        {
            return Err(EditError::InvalidGroups {
                detail: format!("there is no node \"{node}\" to group"),
            });
        }
        self.layout.groups = after.to_vec();
        self.member_of = member_index(after);
        self.changes.groups = stamp;
        Ok(())
    }

    /// [`Edit::SwitchFlow`](crate::Edit::SwitchFlow): checked, then the places replaced.
    /// Every node counts as changed.
    pub(crate) fn switch_flow(
        &mut self,
        from: &FlowState,
        to: &FlowState,
        stamp: u64,
    ) -> Result<(), EditError> {
        if self.flow_state() != *from {
            return Err(EditError::Stale {
                detail: "the places or the flow direction have changed".to_owned(),
            });
        }
        if to.others.contains_key(&to.flow) {
            return Err(EditError::Stale {
                detail: "the places of the new direction are stored twice".to_owned(),
            });
        }
        let finite = |place: &[f32; 2]| place.iter().all(|value| value.is_finite());
        if let Some((node, _)) = to
            .places
            .positions
            .iter()
            .find(|(node, place)| !self.contains(node) || !finite(place))
        {
            return Err(if self.contains(node) {
                EditError::NotFinite {
                    what: format!("the place of node \"{node}\""),
                }
            } else {
                EditError::UnknownNode { node: node.clone() }
            });
        }
        if to
            .places
            .output_anchor
            .as_ref()
            .is_some_and(|at| !finite(at))
        {
            return Err(EditError::NotFinite {
                what: "the place of the model output".to_owned(),
            });
        }
        self.layout.flow = to.flow;
        self.layout.positions = to.places.positions.clone();
        self.layout.output_anchor = to.places.output_anchor;
        self.layout.other_flows = to.others.clone();
        for node in &self.graph.nodes {
            self.changes.node.insert(node.id.clone(), stamp);
        }
        self.changes.anchor = stamp;
        Ok(())
    }

    /// [`Edit::SetStoredPlaces`](crate::Edit::SetStoredPlaces): checked, then the stored
    /// places of the node replaced. Nothing is drawn from them, so no part of the
    /// document counts as changed.
    pub(crate) fn set_stored_places(
        &mut self,
        node: &NodeId,
        before: &BTreeMap<FlowDirection, [f32; 2]>,
        after: &BTreeMap<FlowDirection, [f32; 2]>,
    ) -> Result<(), EditError> {
        if !self.contains(node) {
            return Err(EditError::UnknownNode { node: node.clone() });
        }
        if self.stored_places(node) != *before {
            return Err(EditError::Stale {
                detail: format!("the stored places of node \"{node}\" have changed"),
            });
        }
        if after.contains_key(&self.layout.flow) {
            return Err(EditError::Stale {
                detail: "a place of the current direction is not stored".to_owned(),
            });
        }
        if !after.values().flatten().all(|value| value.is_finite()) {
            return Err(EditError::NotFinite {
                what: format!("a stored place of node \"{node}\""),
            });
        }
        for stored in self.layout.other_flows.values_mut() {
            stored.positions.remove(node);
        }
        for (flow, at) in after {
            self.layout
                .other_flows
                .entry(*flow)
                .or_default()
                .positions
                .insert(node.clone(), *at);
        }
        Ok(())
    }

    /// Whether `node` lies in a group; a grouped node cannot be removed before it leaves its
    /// group.
    pub(crate) fn require_ungrouped(&self, node: &easylabs_ir::NodeId) -> Result<(), EditError> {
        match self.group_of(node) {
            Some(group) => Err(EditError::Stale {
                detail: format!("node \"{node}\" still lies in group \"{}\"", group.id),
            }),
            None => Ok(()),
        }
    }
}
