//! The wires of the [`GeometryCache`]: their geometry, their pieces in the wire grid, and
//! which wires end at which node.

use crate::fast_hash::FastSet;
use crate::{
    CanvasPoint, CanvasRect, GeometryCache, GraphDoc, Lane, WIRE_SAMPLES, WireEnd, WireId,
    WireShape, runs_back, wire_bounds_in, wire_path_in,
};
use easylabs_ir::{NodeId, PortRef};

/// Where a wire runs.
#[derive(Debug, Clone, PartialEq)]
pub struct WireGeometry {
    /// The output port it starts at.
    pub from: CanvasPoint,
    /// The input port or output slot it ends at.
    pub to: CanvasPoint,
    /// The lane it takes, if it runs back.
    pub lane: Option<Lane>,
    /// A rectangle that holds the whole wire.
    pub bounds: CanvasRect,
    /// The output it reads.
    pub source: PortRef,
}

/// The key under which piece `piece` of the wire in slab slot `wire` is in the wire grid.
/// It cannot overflow: a slab of wires, each far larger than [`WIRE_SAMPLES`] bytes, has
/// fewer than `usize::MAX / WIRE_SAMPLES` slots.
pub(crate) fn piece_key(wire: usize, piece: usize) -> usize {
    wire * WIRE_SAMPLES + piece
}

#[derive(Debug, Clone)]
pub(crate) struct CachedWire {
    pub(crate) id: WireId,
    pub(crate) geometry: WireGeometry,
    /// The polyline of [`wire_path_in`], whose pieces are in the wire grid.
    pub(crate) path: [CanvasPoint; WIRE_SAMPLES + 1],
}

impl CachedWire {
    /// The box of piece `piece` of the path.
    pub(crate) fn piece_rect(&self, piece: usize) -> Option<CanvasRect> {
        let start = *self.path.get(piece)?;
        let end = *self.path.get(piece + 1)?;
        Some(CanvasRect::from_corners(start, end))
    }
}

impl GeometryCache {
    /// The shape the wires are cut into for hit tests and culling.
    pub fn wire_shape(&self) -> WireShape {
        self.wire_shape
    }

    /// Changes the shape of the wires; every wire is cut anew at once, so that hit tests
    /// answer where the wires are drawn.
    pub fn set_wire_shape(&mut self, shape: WireShape) {
        if self.wire_shape == shape {
            return;
        }
        self.wire_shape = shape;
        let wires: Vec<(WireId, PortRef)> = self
            .wires
            .values()
            .map(|cached| (cached.id.clone(), cached.geometry.source.clone()))
            .collect();
        for (id, source) in wires {
            self.rebuild_wire(id, source);
        }
    }

    /// The wires with a geometry that start or end at `node`.
    pub fn wires_at(&self, node: &NodeId) -> &[WireId] {
        self.wires_at.get(node).map_or(&[], Vec::as_slice)
    }

    /// Brings every wire of `doc` up to date: drops the gone ones and rebuilds the new ones
    /// and those at a dirty node.
    pub(crate) fn rebuild_all_wires(
        &mut self,
        doc: &GraphDoc,
        dirty: &FastSet<NodeId>,
        output_dirty: bool,
    ) {
        let current = doc.wires();
        let ids: FastSet<&WireId> = current.iter().map(|wire| &wire.id).collect();
        let gone: Vec<WireId> = self
            .wire_index
            .keys()
            .filter(|id| !ids.contains(id))
            .cloned()
            .collect();
        for id in gone {
            self.remove_wire(&id);
        }
        for wire in current {
            let fresh = match self.wire(&wire.id) {
                None => true,
                Some(cached) => {
                    cached.source != wire.from
                        || dirty.contains(&wire.from.node)
                        || match &wire.id.0 {
                            WireEnd::Input { node, .. } => dirty.contains(node),
                            WireEnd::GraphOutput { .. } => output_dirty,
                        }
                }
            };
            if fresh {
                self.rebuild_wire(wire.id, wire.from);
            }
        }
    }

    /// The cached wires at the nodes in `dirty`, and the wires into the model output node
    /// if that moved.
    pub(crate) fn wires_touching(
        &self,
        doc: &GraphDoc,
        dirty: &FastSet<NodeId>,
        output_dirty: bool,
    ) -> Vec<WireId> {
        let mut touched: Vec<WireId> = dirty
            .iter()
            .filter_map(|node| self.wires_at.get(node))
            .flatten()
            .cloned()
            .collect();
        if output_dirty {
            touched.extend(
                (0..doc.graph().outputs.len())
                    .map(|position| WireId(WireEnd::GraphOutput { position })),
            );
        }
        touched.sort_unstable();
        touched.dedup();
        touched
    }

    fn remove_wire(&mut self, id: &WireId) {
        let Some(slot) = self.wire_index.remove(id) else {
            return;
        };
        let Some(old) = self.wires.remove(slot) else {
            return;
        };
        for piece in 0..WIRE_SAMPLES {
            if let Some(rect) = old.piece_rect(piece) {
                self.wire_grid.remove(&piece_key(slot, piece), rect);
            }
        }
        for node in wire_nodes(id, &old.geometry.source) {
            if let Some(list) = self.wires_at.get_mut(node) {
                list.retain(|wire| wire != id);
                if list.is_empty() {
                    self.wires_at.remove(node);
                }
            }
        }
    }

    /// Computes the wire `id` from `source` anew; it has no geometry if an end has no place
    /// or if it stays inside one collapsed group.
    pub(crate) fn rebuild_wire(&mut self, id: WireId, source: PortRef) {
        self.remove_wire(&id);
        if self.within_one_box(&source.node, id.0.node()) {
            return;
        }
        let Some(from) = self.output_point(&source) else {
            return;
        };
        let to = match &id.0 {
            WireEnd::Input { node, .. } if self.is_hidden(node) => {
                self.box_of(node).and_then(|group| group.input(&source))
            }
            WireEnd::Input { node, input } => self.cached_node(node).map(|cached| {
                let geometry = &cached.geometry;
                geometry.input(input).unwrap_or_else(|| {
                    CanvasPoint::new(geometry.rect.min.x, geometry.header.center().y)
                })
            }),
            WireEnd::GraphOutput { position } => self.slot_position(*position),
        };
        let Some(to) = to else {
            return;
        };
        for node in wire_nodes(&id, &source) {
            self.wires_at
                .entry(node.clone())
                .or_default()
                .push(id.clone());
        }
        let lane = self.lane_of((&source, from), (&id.0, to));
        let cached = CachedWire {
            id: id.clone(),
            geometry: WireGeometry {
                from,
                to,
                lane,
                bounds: wire_bounds_in(self.wire_shape, from, to, lane),
                source,
            },
            path: wire_path_in(self.wire_shape, from, to, lane),
        };
        let rects: Vec<(usize, CanvasRect)> = (0..WIRE_SAMPLES)
            .filter_map(|piece| Some((piece, cached.piece_rect(piece)?)))
            .collect();
        let slot = self.wires.insert(cached);
        for (piece, rect) in rects {
            self.wire_grid.insert(piece_key(slot, piece), rect);
        }
        self.wire_index.insert(id, slot);
    }

    /// The lane of a wire from the output `source` at `from` to `end` at `to`, if it runs back:
    /// beside the boxes of the two nodes, or of the collapsed groups they are in.
    pub fn lane_of(
        &self,
        (source, from): (&PortRef, CanvasPoint),
        (end, to): (&WireEnd, CanvasPoint),
    ) -> Option<Lane> {
        if !runs_back(self.wire_shape, from, to) {
            return None;
        }
        let writer = &self.cached_node(&source.node)?.geometry;
        // Counted from below: the first found from the end.
        let output = match self.box_of(&source.node) {
            Some(group) => {
                let mut rows = group.outputs.iter().rev();
                rows.position(|(port, _)| port == source)
            }
            None => {
                let mut rows = writer.outputs.iter().rev();
                rows.position(|(port, _)| *port == source.port)
            }
        };
        let (target, input) = match end {
            WireEnd::Input { node, input } => {
                let reader = &self.cached_node(node)?.geometry;
                let row = match self.box_of(node) {
                    Some(group) => group.inputs.iter().position(|(port, _)| port == source),
                    None => reader.inputs.iter().position(|(name, _)| name == input),
                };
                (&reader.rect, row)
            }
            WireEnd::GraphOutput { position } => (&self.output.as_ref()?.rect, Some(*position)),
        };
        Some(Lane::between(
            (&writer.rect, output.unwrap_or(0)),
            (target, input.unwrap_or(0)),
        ))
    }

    /// Where a wire from `source` starts: the output port, or the middle of the right edge
    /// of the title bar for an output the block does not have; from a node in a collapsed
    /// group, the edge of its box.
    fn output_point(&self, source: &PortRef) -> Option<CanvasPoint> {
        if let Some(group) = self.box_of(&source.node) {
            return group.output(source);
        }
        let geometry = &self.cached_node(&source.node)?.geometry;
        Some(
            geometry.output(&source.port).unwrap_or_else(|| {
                CanvasPoint::new(geometry.rect.max.x, geometry.header.center().y)
            }),
        )
    }
}

/// The nodes at the ends of a wire: its source and, for an input, the node that reads.
fn wire_nodes<'a>(id: &'a WireId, source: &'a PortRef) -> impl Iterator<Item = &'a NodeId> {
    let reader = match &id.0 {
        WireEnd::Input { node, .. } if *node != source.node => Some(node),
        _ => None,
    };
    std::iter::once(&source.node).chain(reader)
}
