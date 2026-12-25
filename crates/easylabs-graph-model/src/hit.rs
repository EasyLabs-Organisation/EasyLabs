//! What is under a point, and what lies in a rectangle.

use crate::cache::Slot;
use crate::wire::distance_to_segment;
use crate::{CanvasPoint, CanvasRect, GeometryCache, PortAddr, WIRE_SAMPLES, WireId};
use easylabs_ir::NodeId;

/// What the pointer is over, in the order in which hits win: ports first (they are small
/// and sit on the edges of nodes), then title bars, then the rest of nodes, then wires.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HitTarget {
    /// An output port of a node.
    OutputPort(PortAddr),
    /// An input port of a node, also one fed from the data.
    InputPort(PortAddr),
    /// A slot of the model output node; the one after the last graph output is free.
    OutputSlot(usize),
    /// The title bar of a node.
    NodeHeader(NodeId),
    /// The rest of a node.
    NodeBody(NodeId),
    /// The model output node outside its slots.
    OutputNode,
    /// A wire.
    Wire(WireId),
    /// Nothing.
    Empty,
}

/// A port found during a hit test, by indices, so that nothing is cloned for candidates
/// that lose.
#[derive(Debug, Clone, Copy)]
enum PortHit {
    Input { node: usize, index: usize },
    Output { node: usize, index: usize },
    Slot(usize),
}

/// The best candidates of one hit test.
#[derive(Default)]
struct Best {
    /// (distance, drawing order, port); the output node is drawn last.
    port: Option<(f32, usize, PortHit)>,
    /// (drawing order, node slot).
    node: Option<(usize, usize)>,
    /// (distance, wire slot).
    wire: Option<(f32, usize)>,
}

impl GeometryCache {
    /// What lies at `point`.
    ///
    /// Ports answer within `metrics.port_hit_radius` of their centre, which is larger than
    /// their drawn radius; of several, the nearest wins. Of overlapping nodes, the one drawn
    /// last (later in the node list) wins; the model output node is drawn above all. Wires
    /// answer within `tolerance` canvas units of the curve (a tolerance on the screen
    /// divided by the zoom). A node in a collapsed group answers nothing, nor do its ports.
    pub fn hit_test(&self, point: CanvasPoint, tolerance: f32) -> HitTarget {
        let tolerance = if tolerance.is_finite() {
            tolerance.max(0.0)
        } else {
            0.0
        };
        let reach = self.metrics.port_hit_radius.max(tolerance);
        let area = CanvasRect::from_corners(point, point).expand(reach);
        let mut best = Best::default();
        self.grid.for_each(area, |slot| match *slot {
            Slot::Node(index) => self.offer_node(point, index, &mut best),
            Slot::Output => self.offer_slots(point, &mut best),
        });
        if let Some((_, _, port)) = best.port
            && let Some(target) = self.port_target(port)
        {
            return target;
        }
        if self
            .output
            .as_ref()
            .is_some_and(|output| output.rect.contains(point))
        {
            return HitTarget::OutputNode;
        }
        if let Some(cached) = best.node.and_then(|(_, slot)| self.nodes.get(slot)) {
            return if cached.geometry.header.contains(point) {
                HitTarget::NodeHeader(cached.id.clone())
            } else {
                HitTarget::NodeBody(cached.id.clone())
            };
        }
        // Wires lose to everything else, so they are looked at only now.
        self.wire_grid.for_each(area, |key| {
            self.offer_piece(
                point,
                tolerance,
                key / WIRE_SAMPLES,
                key % WIRE_SAMPLES,
                &mut best,
            );
        });
        best.wire
            .and_then(|(_, slot)| self.wires.get(slot))
            .map_or(HitTarget::Empty, |cached| {
                HitTarget::Wire(cached.id.clone())
            })
    }

    fn offer_port(&self, best: &mut Best, distance: f32, order: usize, port: PortHit) {
        let better = best
            .port
            .as_ref()
            .is_none_or(|(near, top, _)| distance < *near || (distance == *near && order > *top));
        if distance <= self.metrics.port_hit_radius && better {
            best.port = Some((distance, order, port));
        }
    }

    fn offer_node(&self, point: CanvasPoint, index: usize, best: &mut Best) {
        let Some(cached) = self.nodes.get(index) else {
            return;
        };
        // A node in a collapsed group cannot be seen, so it answers nothing; the box in its
        // place belongs to the drawing layer.
        if cached.own.is_some() || !cached.grid_rect.contains(point) {
            return;
        }
        let geometry = &cached.geometry;
        for (port, (_, at)) in geometry.inputs.iter().enumerate() {
            let hit = PortHit::Input {
                node: index,
                index: port,
            };
            self.offer_port(best, at.distance(point), cached.order, hit);
        }
        for (port, (_, at)) in geometry.outputs.iter().enumerate() {
            let hit = PortHit::Output {
                node: index,
                index: port,
            };
            self.offer_port(best, at.distance(point), cached.order, hit);
        }
        if geometry.rect.contains(point) && best.node.is_none_or(|(top, _)| cached.order > top) {
            best.node = Some((cached.order, index));
        }
    }

    fn offer_slots(&self, point: CanvasPoint, best: &mut Best) {
        let slots = self
            .output
            .iter()
            .flat_map(|output| output.slots.iter().enumerate());
        for (slot, at) in slots {
            self.offer_port(best, at.distance(point), usize::MAX, PortHit::Slot(slot));
        }
    }

    fn offer_piece(
        &self,
        point: CanvasPoint,
        tolerance: f32,
        wire: usize,
        piece: usize,
        best: &mut Best,
    ) {
        let Some(cached) = self.wires.get(wire) else {
            return;
        };
        let (Some(&start), Some(&end)) = (cached.path.get(piece), cached.path.get(piece + 1))
        else {
            return;
        };
        if !CanvasRect::from_corners(start, end)
            .expand(tolerance)
            .contains(point)
        {
            return;
        }
        let distance = distance_to_segment(point, start, end);
        if distance > tolerance {
            return;
        }
        let better = match best.wire {
            None => true,
            Some((near, other)) => {
                distance < near
                    || (distance == near
                        && other != wire
                        && self
                            .wires
                            .get(other)
                            .is_none_or(|other| cached.id < other.id))
            }
        };
        if better {
            best.wire = Some((distance, wire));
        }
    }

    fn port_target(&self, port: PortHit) -> Option<HitTarget> {
        Some(match port {
            PortHit::Input { node, index } => {
                let cached = self.nodes.get(node)?;
                let (input, _) = cached.geometry.inputs.get(index)?;
                HitTarget::InputPort(PortAddr::Input {
                    node: cached.id.clone(),
                    input: input.clone(),
                })
            }
            PortHit::Output { node, index } => {
                let cached = self.nodes.get(node)?;
                let (port, _) = cached.geometry.outputs.get(index)?;
                HitTarget::OutputPort(PortAddr::Output {
                    node: cached.id.clone(),
                    port: port.clone(),
                })
            }
            PortHit::Slot(slot) => HitTarget::OutputSlot(slot),
        })
    }

    /// The nodes whose box touches `rect`, in the order of the node list; for a node in a
    /// collapsed group that is the box of the group. Used for the selection frame.
    pub fn nodes_in_rect(&self, rect: CanvasRect) -> Vec<NodeId> {
        let mut found: Vec<(usize, usize)> = Vec::new();
        self.grid.for_each(rect, |slot| {
            if let Slot::Node(index) = *slot
                && let Some(cached) = self.nodes.get(index)
                && cached.geometry.rect.intersects(&rect)
            {
                found.push((cached.order, index));
            }
        });
        found.sort_unstable();
        found.dedup();
        found
            .into_iter()
            .filter_map(|(_, index)| self.nodes.get(index).map(|cached| cached.id.clone()))
            .collect()
    }

    /// The nodes to draw for the visible part of the canvas, in drawing order. The same as
    /// [`GeometryCache::nodes_in_rect`]; nodes outside are not drawn and cost nothing.
    pub fn visible_nodes(&self, viewport: CanvasRect) -> Vec<NodeId> {
        self.nodes_in_rect(viewport)
    }

    /// The wires that may cross the visible part of the canvas: a piece of their path
    /// touches it ([`path_touches`](crate::path_touches)).
    pub fn visible_wires(&self, viewport: CanvasRect) -> Vec<WireId> {
        let mut found: Vec<usize> = Vec::new();
        // The grid holds each piece under its box and visits only boxes that touch.
        self.wire_grid
            .for_each(viewport, |key| found.push(key / WIRE_SAMPLES));
        found.sort_unstable();
        found.dedup();
        found
            .into_iter()
            .filter_map(|wire| self.wires.get(wire).map(|cached| cached.id.clone()))
            .collect()
    }
}
