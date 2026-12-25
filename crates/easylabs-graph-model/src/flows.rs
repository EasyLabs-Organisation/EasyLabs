//! The places of the nodes per flow direction.
//!
//! The canvas can draw the data flowing from left to right or from top to bottom. A good
//! arrangement for one direction is a poor one for the other, so the layout keeps one set
//! of places per direction: the places of the current direction in
//! [`GraphLayout::positions`](crate::GraphLayout::positions), the others in
//! [`GraphLayout::other_flows`](crate::GraphLayout::other_flows). Switching the direction is
//! one [`Edit::SwitchFlow`](crate::Edit::SwitchFlow) and can be undone.

use crate::{
    CanvasPoint, CanvasRect, CanvasVec, Edit, GraphDoc, LayoutSpacing, MeasuredSizes, NodeMetrics,
    PortCatalog, auto_layout_sized, layout_node,
};
use easylabs_ir::NodeId;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Which way the data flows on the canvas.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize, Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum FlowDirection {
    /// From left to right: inputs on the left edge of a node, outputs on the right.
    #[default]
    LeftToRight,
    /// From top to bottom: inputs on the top edge of a node, outputs at the bottom.
    TopToBottom,
}

/// The places of the nodes and of the model output node for one flow direction.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StoredPlaces {
    /// The top left corner of every placed node, in canvas units.
    #[serde(default)]
    pub positions: BTreeMap<NodeId, [f32; 2]>,
    /// The top left corner of the model output node, if it was placed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output_anchor: Option<[f32; 2]>,
}

/// Everything of the layout that a switch of the flow direction changes: the direction, its
/// places and the stored places of the other directions.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct FlowState {
    /// The direction.
    pub flow: FlowDirection,
    /// The places in this direction.
    pub places: StoredPlaces,
    /// The stored places of the other directions.
    pub others: BTreeMap<FlowDirection, StoredPlaces>,
}

impl GraphDoc {
    /// The flow direction the places of the nodes are for.
    pub fn flow(&self) -> FlowDirection {
        self.layout.flow
    }

    /// The places `node` has stored for the other flow directions.
    pub fn stored_places(&self, node: &NodeId) -> BTreeMap<FlowDirection, [f32; 2]> {
        self.layout
            .other_flows
            .iter()
            .filter_map(|(flow, stored)| stored.positions.get(node).map(|at| (*flow, *at)))
            .collect()
    }

    /// The current state of the places, as [`Edit::SwitchFlow`] expects it.
    pub fn flow_state(&self) -> FlowState {
        FlowState {
            flow: self.layout.flow,
            places: StoredPlaces {
                positions: self.layout.positions.clone(),
                output_anchor: self.layout.output_anchor,
            },
            others: self.layout.other_flows.clone(),
        }
    }

    /// Switches the places to the flow direction `to`; `None` if the document is in that
    /// direction already.
    ///
    /// The places of the current direction are kept for a switch back. The places of `to`
    /// are the stored ones; nodes without a stored place (all of them when `to` was never
    /// used) get one from [`auto_layout_sized`] with `metrics`, the sizes of a node in `to`,
    /// and `sizes`; added to stored places they stand as a block one column gap to the right
    /// of the stored ones.
    pub fn plan_switch_flow(
        &self,
        to: FlowDirection,
        catalog: &PortCatalog,
        metrics: &NodeMetrics,
        spacing: &LayoutSpacing,
        sizes: &MeasuredSizes,
    ) -> Option<Edit> {
        if to == self.layout.flow {
            return None;
        }
        let before = self.flow_state();
        let stored = before.others.get(&to).cloned().unwrap_or_default();
        let mut positions: BTreeMap<NodeId, [f32; 2]> = stored
            .positions
            .iter()
            .filter(|(node, place)| self.contains(node) && place.iter().all(|v| v.is_finite()))
            .map(|(node, place)| (node.clone(), *place))
            .collect();
        let rect_of = |node: &NodeId, at: CanvasPoint| {
            let ports = self
                .node(node)
                .map(|found| catalog.ports_of(found, self.graph()));
            ports.map(|ports| layout_node(&ports, at, metrics.min_width, metrics).rect)
        };
        let stored_bounds = positions
            .iter()
            .filter_map(|(node, place)| rect_of(node, CanvasPoint::from_array(*place)))
            .reduce(|all, rect| all.union(rect));
        let missing: Vec<&NodeId> = self
            .graph()
            .nodes
            .iter()
            .map(|node| &node.id)
            .filter(|node| !positions.contains_key(*node))
            .collect();
        if !missing.is_empty() {
            let arranged = auto_layout_sized(self.graph(), catalog, metrics, spacing, sizes);
            let picked: Vec<(&NodeId, CanvasPoint)> = missing
                .iter()
                .filter_map(|node| Some((*node, *arranged.get(*node)?)))
                .collect();
            let block = CanvasRect::around(picked.iter().map(|(_, at)| *at));
            let offset = match (stored_bounds, block) {
                (Some(content), Some(block)) => CanvasVec::new(
                    content.max.x + spacing.column_gap - block.min.x,
                    content.min.y - block.min.y,
                ),
                _ => CanvasVec::default(),
            };
            for (node, at) in picked {
                positions.insert(node.clone(), (at + offset).to_array());
            }
        }
        let mut others = before.others.clone();
        others.remove(&to);
        if !before.places.positions.is_empty() || before.places.output_anchor.is_some() {
            others.insert(before.flow, before.places.clone());
        }
        let after = FlowState {
            flow: to,
            places: StoredPlaces {
                positions,
                output_anchor: stored.output_anchor,
            },
            others,
        };
        Some(Edit::SwitchFlow {
            from: Box::new(before),
            to: Box::new(after),
        })
    }
}
