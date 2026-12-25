//! The geometry of every node and wire of a document, rebuilt only where it changed.

use crate::cache_wires::CachedWire;
use crate::fast_hash::{FastMap, FastSet};
use crate::layout_rows::make_way;
use crate::slab::Slab;
use crate::{
    CanvasPoint, CanvasRect, GraphDoc, GroupGeometry, LayoutSpacing, MeasuredSizes, NodeGeometry,
    NodeMetrics, OutputGeometry, PortAddr, PortCatalog, SpatialGrid, WireGeometry, WireId,
    WireShape, layout_node_with_footer, layout_output_node,
};
use easylabs_ir::NodeId;

/// What the node grid of the cache holds: indices into its slab, so that a hit test
/// neither clones nor hashes ids.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Slot {
    /// A node, under its box grown by the hit radius of the ports.
    Node(usize),
    /// The model output node.
    Output,
}

#[derive(Debug, Clone)]
pub(crate) struct CachedNode {
    pub(crate) id: NodeId,
    /// The shape the node is seen in: its own, or that of the box of its collapsed group.
    pub(crate) geometry: NodeGeometry,
    /// Its own shape, while it is in a collapsed group.
    pub(crate) own: Option<Box<NodeGeometry>>,
    /// The place in the node list: later nodes are drawn on top.
    pub(crate) order: usize,
    /// The rectangle under which the node is in the grid: its box grown by the hit radius
    /// of the ports, which stick out of the box.
    pub(crate) grid_rect: CanvasRect,
}

impl CachedNode {
    /// The shape the node has while no collapsed group hides it.
    pub(crate) fn own_shape(&self) -> &NodeGeometry {
        self.own.as_deref().unwrap_or(&self.geometry)
    }
}

/// The geometry of a document: every placed node, the model output node, every wire whose
/// ends are placed, and a [`SpatialGrid`] over all of them.
///
/// [`GeometryCache::sync`] brings it up to the revision of the document and rebuilds only
/// the nodes that changed since the last sync, the wires at those nodes, and the model
/// output node. A node in a collapsed group has the shape of the box of that group
/// ([`GeometryCache::groups`]). Widths come from the drawing layer, which measures the texts, through
/// [`GeometryCache::set_width`]; the model itself measures no text. A node without a place
/// has no geometry.
#[derive(Debug, Clone)]
pub struct GeometryCache {
    pub(crate) metrics: NodeMetrics,
    synced: Option<crate::DocStamp>,
    widths: FastMap<NodeId, f32>,
    pending: FastSet<NodeId>,
    output_width: f32,
    output_pending: bool,
    node_index: FastMap<NodeId, usize>,
    pub(crate) nodes: Slab<CachedNode>,
    pub(crate) output: Option<OutputGeometry>,
    pub(crate) wire_index: FastMap<WireId, usize>,
    pub(crate) wires: Slab<CachedWire>,
    /// The cached wires at every node, at either end.
    pub(crate) wires_at: FastMap<NodeId, Vec<WireId>>,
    /// Nodes and the model output node.
    pub(crate) grid: SpatialGrid<Slot>,
    /// The straight pieces of the wires, by [`piece_key`](crate::cache_wires::piece_key). Apart from the nodes, so that a
    /// hit on a node does not look at wires.
    pub(crate) wire_grid: SpatialGrid<usize>,
    /// The shape the wires are cut into.
    pub(crate) wire_shape: WireShape,
    /// Rows below the ports for the text of a problem, per node; nodes without are absent.
    footers: FastMap<NodeId, usize>,
    /// The widest text at a wire that leaves each node, measured by the drawing layer.
    label_widths: FastMap<NodeId, f32>,
    /// The boxes of the outermost collapsed groups, in the order of the groups.
    pub(crate) boxes: Vec<GroupGeometry>,
    /// The box every node in a collapsed group is in, by its place in `boxes`.
    pub(crate) box_index: FastMap<NodeId, usize>,
    /// The widths of the texts of the groups, by the id of the group.
    pub(crate) group_widths: FastMap<String, f32>,
    /// The groups whose width changed since the last sync.
    pub(crate) group_pending: FastSet<String>,
    recomputed: u64,
}

impl GeometryCache {
    /// An empty cache for nodes of these sizes, with grid cells of `cell` canvas units
    /// ([`DEFAULT_CELL`](crate::DEFAULT_CELL) is a good choice).
    pub fn new(metrics: NodeMetrics, cell: f32) -> Self {
        Self {
            metrics,
            synced: None,
            widths: FastMap::default(),
            pending: FastSet::default(),
            output_width: 0.0,
            output_pending: false,
            node_index: FastMap::default(),
            nodes: Slab::default(),
            output: None,
            wire_index: FastMap::default(),
            wires: Slab::default(),
            wires_at: FastMap::default(),
            grid: SpatialGrid::new(cell),
            wire_grid: SpatialGrid::new(cell),
            wire_shape: WireShape::default(),
            footers: FastMap::default(),
            label_widths: FastMap::default(),
            boxes: Vec::new(),
            box_index: FastMap::default(),
            group_widths: FastMap::default(),
            group_pending: FastSet::default(),
            recomputed: 0,
        }
    }

    /// The sizes of a node.
    pub fn metrics(&self) -> &NodeMetrics {
        &self.metrics
    }

    /// The edge length of a cell of the grid.
    pub fn cell_size(&self) -> f32 {
        self.grid.cell_size()
    }

    /// Changes the sizes of a node. Every geometry is computed anew at the next sync; the
    /// cell size, the shape of the wires and the measured widths, footers and texts stay.
    pub fn set_metrics(&mut self, metrics: NodeMetrics) {
        if self.metrics == metrics {
            return;
        }
        let mut fresh = Self::new(metrics, self.cell_size());
        fresh.wire_shape = self.wire_shape;
        fresh.widths = std::mem::take(&mut self.widths);
        fresh.footers = std::mem::take(&mut self.footers);
        fresh.label_widths = std::mem::take(&mut self.label_widths);
        fresh.group_widths = std::mem::take(&mut self.group_widths);
        fresh.output_width = self.output_width;
        fresh.recomputed = self.recomputed;
        *self = fresh;
    }

    /// An empty cache with the same sizes, cell size and shape of the wires and everything
    /// the drawing layer measured (widths, footers, texts at the wires), but no geometry:
    /// what a worker thread needs to build the geometry of a document anew. Costs time in
    /// proportion to the measured nodes, far less than a copy of the cache.
    pub fn empty_like(&self) -> Self {
        let mut empty = Self::new(self.metrics, self.cell_size());
        empty.wire_shape = self.wire_shape;
        empty.widths = self.widths.clone();
        empty.footers = self.footers.clone();
        empty.label_widths = self.label_widths.clone();
        empty.group_widths = self.group_widths.clone();
        empty.output_width = self.output_width;
        empty.recomputed = self.recomputed;
        empty
    }

    /// Forgets every width the drawing layer reported for nodes and groups, for example when
    /// the nodes are drawn in another flow direction; every node that had one is rebuilt at
    /// the next sync.
    pub fn clear_widths(&mut self) {
        self.pending.extend(self.widths.keys().cloned());
        self.widths.clear();
        self.group_pending.extend(self.group_widths.keys().cloned());
        self.group_widths.clear();
    }

    /// The width the drawing layer reported for a node, if any.
    pub fn width_of(&self, node: &NodeId) -> Option<f32> {
        self.widths.get(node).copied()
    }

    /// Gives a node `rows` rows below its ports for the text of a problem (0 for none). The
    /// node is rebuilt at the next sync if the number changed.
    pub fn set_footer_rows(&mut self, node: &NodeId, rows: usize) {
        let before = self.footers.get(node).copied().unwrap_or(0);
        if before == rows {
            return;
        }
        if rows == 0 {
            self.footers.remove(node);
        } else {
            self.footers.insert(node.clone(), rows);
        }
        self.pending.insert(node.clone());
    }

    /// The rows below the ports of a node for the text of a problem.
    pub fn footer_rows(&self, node: &NodeId) -> usize {
        self.footers.get(node).copied().unwrap_or(0)
    }

    /// The nodes that have rows for a problem.
    pub fn nodes_with_footer(&self) -> impl Iterator<Item = &NodeId> {
        self.footers.keys()
    }

    /// Reports the widest text at a wire that leaves `node` (a tensor shape or a live
    /// value), in canvas units with its padding; 0 or less forgets it. Automatic
    /// arrangement leaves at least this much room after the node's layer
    /// ([`GeometryCache::measured_sizes`]). Changes no geometry.
    pub fn set_label_width(&mut self, node: &NodeId, width: f32) {
        if width.is_finite() && width > 0.0 {
            self.label_widths.insert(node.clone(), width);
        } else {
            self.label_widths.remove(node);
        }
    }

    /// Forgets every text width reported with [`GeometryCache::set_label_width`].
    pub fn clear_label_widths(&mut self) {
        self.label_widths.clear();
    }

    /// What the drawing layer measured, for [`auto_layout_sized`](crate::auto_layout_sized).
    pub fn measured_sizes(&self) -> MeasuredSizes {
        MeasuredSizes {
            widths: self
                .widths
                .iter()
                .map(|(node, width)| (node.clone(), *width))
                .collect(),
            footer_rows: self
                .footers
                .iter()
                .map(|(node, rows)| (node.clone(), *rows))
                .collect(),
            label_widths: self
                .label_widths
                .iter()
                .map(|(node, width)| (node.clone(), *width))
                .collect(),
        }
    }

    /// Reports the width the drawing layer measured for a node. The node is rebuilt at the
    /// next sync if the width changed.
    pub fn set_width(&mut self, node: &NodeId, width: f32) {
        if self.widths.get(node) != Some(&width) {
            self.widths.insert(node.clone(), width);
            self.pending.insert(node.clone());
        }
    }

    /// Reports the width the drawing layer measured for the model output node.
    pub fn set_output_width(&mut self, width: f32) {
        if self.output_width != width {
            self.output_width = width;
            self.output_pending = true;
        }
    }

    /// How many node geometries were computed since the cache was made. A sync after one
    /// moved node computes one.
    pub fn recomputed_nodes(&self) -> u64 {
        self.recomputed
    }

    /// The number of nodes with a geometry.
    pub fn node_count(&self) -> usize {
        self.nodes.len()
    }

    /// The number of wires with a geometry.
    pub fn wire_count(&self) -> usize {
        self.wires.len()
    }

    pub(crate) fn cached_node(&self, id: &NodeId) -> Option<&CachedNode> {
        self.nodes.get(*self.node_index.get(id)?)
    }

    /// The geometry of a node, if it has a place.
    pub fn node(&self, id: &NodeId) -> Option<&NodeGeometry> {
        self.cached_node(id).map(|cached| &cached.geometry)
    }

    /// The geometry of the model output node.
    pub fn output_node(&self) -> Option<&OutputGeometry> {
        self.output.as_ref()
    }

    /// The geometry of a wire, if both its ends have a place.
    pub fn wire(&self, id: &WireId) -> Option<&WireGeometry> {
        let slot = *self.wire_index.get(id)?;
        self.wires.get(slot).map(|cached| &cached.geometry)
    }

    /// The centre of a port.
    pub fn port_position(&self, port: &PortAddr) -> Option<CanvasPoint> {
        let geometry = self.node(port.node())?;
        match port {
            PortAddr::Input { input, .. } => geometry.input(input),
            PortAddr::Output { port, .. } => geometry.output(port),
        }
    }

    /// The centre of a slot of the model output node; the slot after the last graph output
    /// is the free one.
    pub fn slot_position(&self, position: usize) -> Option<CanvasPoint> {
        self.output.as_ref()?.slots.get(position).copied()
    }

    /// The rectangle around every node and the model output node.
    pub fn content_bounds(&self) -> Option<CanvasRect> {
        let nodes = self.nodes.values().map(|cached| cached.geometry.rect);
        let output = self.output.iter().map(|output| output.rect);
        nodes.chain(output).reduce(|all, rect| all.union(rect))
    }

    /// The middle of the node the graph begins with: the first one along the flow (x), of
    /// several the uppermost. Without a node, the model output node.
    pub fn beginning(&self) -> Option<CanvasPoint> {
        self.nodes
            .values()
            .map(|cached| cached.geometry.rect)
            .min_by(|a, b| {
                let along = a.min.x.total_cmp(&b.min.x);
                along.then(a.min.y.total_cmp(&b.min.y))
            })
            .or_else(|| self.output.as_ref().map(|output| output.rect))
            .map(|rect| rect.center())
    }

    /// Brings the cache up to the revision of `doc`. Synced with another document than
    /// before (also one at the same revision), it builds everything anew.
    pub fn sync(&mut self, doc: &GraphDoc, catalog: &PortCatalog) {
        if self.synced == Some(doc.stamp())
            && self.pending.is_empty()
            && self.group_pending.is_empty()
            && !self.output_pending
        {
            return;
        }
        let since = self
            .synced
            .filter(|synced| synced.doc == doc.id())
            .map(|synced| synced.revision);
        let changed = |stamp: u64| since.is_none_or(|since| stamp > since);
        if changed(doc.changes.structure) {
            self.drop_missing_nodes(doc);
        }
        let mut dirty: FastSet<NodeId> = FastSet::default();
        // A node that has a geometry for the first time brings wires that are not cached; one
        // that has none any more leaves its box.
        let mut appeared = false;
        for (order, node) in doc.graph().nodes.iter().enumerate() {
            let stamp = doc.changes.node.get(&node.id).copied().unwrap_or(0);
            let slot = self.node_index.get(&node.id).copied();
            let needs = changed(stamp) || self.pending.contains(&node.id) || slot.is_none();
            if needs {
                self.rebuild_node(doc, catalog, order, &node.id);
                appeared |= slot.is_some() != self.node_index.contains_key(&node.id);
                dirty.insert(node.id.clone());
            } else if let Some(cached) = slot.and_then(|slot| self.nodes.get_mut(slot)) {
                cached.order = order;
            }
        }
        self.pending.clear();
        let output_dirty = changed(doc.changes.wiring)
            || changed(doc.changes.anchor)
            || self.output_pending
            || (doc.output_anchor().is_none() && !dirty.is_empty())
            || self.output.is_none();
        if output_dirty {
            self.rebuild_output(doc);
        }
        self.output_pending = false;
        let regroup = changed(doc.changes.groups)
            || changed(doc.changes.wiring)
            || changed(doc.changes.structure)
            || appeared;
        let rewire = self.sync_boxes(doc, regroup, &mut dirty);
        if changed(doc.changes.wiring) || appeared || rewire {
            self.rebuild_all_wires(doc, &dirty, output_dirty);
        } else if !dirty.is_empty() || output_dirty {
            for id in self.wires_touching(doc, &dirty, output_dirty) {
                if let Some(source) = self.wire(&id).map(|wire| wire.source.clone()) {
                    self.rebuild_wire(id, source);
                }
            }
        }
        self.synced = Some(doc.stamp());
    }

    fn drop_missing_nodes(&mut self, doc: &GraphDoc) {
        let missing: Vec<NodeId> = self
            .node_index
            .keys()
            .filter(|id| !doc.contains(id))
            .cloned()
            .collect();
        for id in missing {
            self.remove_node(&id);
            self.widths.remove(&id);
            self.footers.remove(&id);
            self.label_widths.remove(&id);
        }
    }

    fn remove_node(&mut self, id: &NodeId) {
        let Some(slot) = self.node_index.remove(id) else {
            return;
        };
        if let Some(old) = self.nodes.remove(slot) {
            self.grid.remove(&Slot::Node(slot), old.grid_rect);
        }
    }

    fn rebuild_node(&mut self, doc: &GraphDoc, catalog: &PortCatalog, order: usize, id: &NodeId) {
        self.remove_node(id);
        let (Some(node), Some(at)) = (doc.node(id), doc.position(id)) else {
            return;
        };
        let ports = catalog.ports_of(node, doc.graph());
        let width = self
            .widths
            .get(id)
            .copied()
            .unwrap_or(self.metrics.min_width);
        let footer = self.footer_rows(id);
        let geometry = layout_node_with_footer(&ports, at, width, footer, &self.metrics);
        let grid_rect = geometry.rect.expand(self.metrics.port_hit_radius);
        let slot = self.nodes.insert(CachedNode {
            id: id.clone(),
            geometry,
            own: None,
            order,
            grid_rect,
        });
        self.grid.insert(Slot::Node(slot), grid_rect);
        self.node_index.insert(id.clone(), slot);
        self.recomputed += 1;
    }

    /// Changes the shape of a node with `change` and moves it in the grid.
    pub(crate) fn reshape(&mut self, id: &NodeId, change: impl FnOnce(&mut CachedNode)) {
        let Some(slot) = self.node_index.get(id).copied() else {
            return;
        };
        let Some(cached) = self.nodes.get_mut(slot) else {
            return;
        };
        change(cached);
        let after = cached.geometry.rect.expand(self.metrics.port_hit_radius);
        let before = std::mem::replace(&mut cached.grid_rect, after);
        if before != after {
            self.grid.remove(&Slot::Node(slot), before);
            self.grid.insert(Slot::Node(slot), after);
        }
    }

    /// Where the model output node stands while the layout gives it no place: one column gap
    /// right of the node it reads and level with its port, so that the wire is straight; and
    /// where other nodes stand there, below them, so that the wire runs behind none. While it
    /// reads nothing it goes by the last node that nothing reads. Only the nodes themselves
    /// count, not the boxes of collapsed groups: it stays where it is when a group collapses.
    fn output_place(&self, doc: &GraphDoc) -> CanvasPoint {
        let graph = doc.graph();
        let own = |node: &NodeId| self.cached_node(node).map(CachedNode::own_shape);
        let read: Vec<(&NodeGeometry, &str)> = graph
            .outputs
            .iter()
            .filter_map(|port| Some((own(&port.node)?, port.port.as_str())))
            .collect();
        let last_unread = || {
            let inputs = graph.nodes.iter().flat_map(|node| node.inputs.values());
            let have_readers: FastSet<&NodeId> = inputs.map(|source| &source.node).collect();
            let nodes = graph.nodes.iter();
            nodes
                .filter(|node| !have_readers.contains(&node.id))
                .filter_map(|node| own(&node.id))
                .max_by(|a, b| {
                    let along = a.rect.max.x.total_cmp(&b.rect.max.x);
                    along.then(b.rect.min.y.total_cmp(&a.rect.min.y))
                })
                .map(|shape| (shape, None))
        };
        let all = || self.nodes.values().map(|cached| cached.own_shape().rect);
        let spacing = LayoutSpacing::default();
        let first = read.first().map(|(shape, port)| (*shape, Some(*port)));
        let Some((beside, port)) = first.or_else(last_unread) else {
            // No node at all, or nothing but nodes that read each other in a ring.
            let content = all().reduce(|all, rect| all.union(rect));
            return content.map_or(CanvasPoint::default(), |content| {
                CanvasPoint::new(content.max.x + spacing.column_gap, content.min.y)
            });
        };
        let first_slot = self.metrics.header_height + 0.5 * self.metrics.row_height;
        let top = port
            .and_then(|port| beside.output(port))
            .map_or(beside.rect.min.y, |at| at.y - first_slot);
        let right = read
            .iter()
            .map(|(shape, _)| shape.rect.max.x)
            .fold(beside.rect.max.x, f32::max);
        let wanted = CanvasPoint::new(right + spacing.column_gap, top);
        let count = graph.outputs.len();
        let wanted = layout_output_node(count, wanted, self.output_width, &self.metrics).rect;
        make_way(wanted, spacing.row_gap, all).min
    }

    fn rebuild_output(&mut self, doc: &GraphDoc) {
        if let Some(old) = self.output.take() {
            self.grid
                .remove(&Slot::Output, old.rect.expand(self.metrics.port_hit_radius));
        }
        let at = doc
            .output_anchor()
            .unwrap_or_else(|| self.output_place(doc));
        let output = layout_output_node(
            doc.graph().outputs.len(),
            at,
            self.output_width,
            &self.metrics,
        );
        self.grid.insert(
            Slot::Output,
            output.rect.expand(self.metrics.port_hit_radius),
        );
        self.output = Some(output);
    }
}
