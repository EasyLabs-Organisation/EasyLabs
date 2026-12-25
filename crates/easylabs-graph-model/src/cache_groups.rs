//! The boxes of the collapsed groups in the [`GeometryCache`].
//!
//! A group that is collapsed, and not inside another collapsed group, is one box: a title
//! bar and rows below it, as at a node. Every node in it takes the shape of the box, so that
//! drawing, the selection frame, the keyboard and the overview see the same; its own shape
//! is kept beside it for the moment the group opens. A wire that crosses the edge of the box
//! ends there, in one row for each output that is read across the edge. A wire that stays
//! inside has no shape.

use crate::fast_hash::{FastMap, FastSet};
use crate::{
    CanvasPoint, CanvasRect, CanvasVec, GeometryCache, GraphDoc, NodeGeometry, NodeMetrics,
};
use easylabs_ir::{NodeId, PortRef};

/// The rows a box has at least: one for what is in it, one for the number and the note.
const TEXT_ROWS: usize = 2;

/// Where the box of a collapsed group is on the canvas.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct GroupGeometry {
    /// The id of the group.
    pub id: String,
    /// The box.
    pub rect: CanvasRect,
    /// The title bar, the top of the box.
    pub header: CanvasRect,
    /// Its placed nodes, inner groups included, in the order of the node list.
    pub members: Vec<NodeId>,
    /// The outputs outside that its nodes read, each with the place on the left edge where
    /// its wires end, top to bottom.
    pub inputs: Vec<(PortRef, CanvasPoint)>,
    /// The outputs of its nodes that are read outside, each with the place on the right edge
    /// where its wires begin, top to bottom.
    pub outputs: Vec<(PortRef, CanvasPoint)>,
}

impl GroupGeometry {
    /// Where the wires from `source` go into the box.
    pub fn input(&self, source: &PortRef) -> Option<CanvasPoint> {
        find(&self.inputs, source)
    }

    /// Where the wires from `source`, an output of a node in the box, leave it.
    pub fn output(&self, source: &PortRef) -> Option<CanvasPoint> {
        find(&self.outputs, source)
    }
}

fn find(rows: &[(PortRef, CanvasPoint)], source: &PortRef) -> Option<CanvasPoint> {
    rows.iter()
        .find(|(found, _)| found == source)
        .map(|(_, at)| *at)
}

/// The outputs read across one edge of a box, each with the height of the highest port it
/// has at the nodes of the group.
#[derive(Default)]
struct Crossing {
    found: Vec<(PortRef, f32)>,
    row_of: FastMap<PortRef, usize>,
}

impl Crossing {
    fn add(&mut self, source: &PortRef, y: f32) {
        match self.row_of.get(source) {
            Some(row) => {
                if let Some((_, highest)) = self.found.get_mut(*row) {
                    *highest = highest.min(y);
                }
            }
            None => {
                self.row_of.insert(source.clone(), self.found.len());
                self.found.push((source.clone(), y));
            }
        }
    }

    /// From top to bottom, so that wires cross as little as in the open group.
    fn sorted(mut self) -> Vec<(PortRef, f32)> {
        self.found.sort_by(|a, b| a.1.total_cmp(&b.1));
        self.found
    }
}

/// What crosses the edges of a box.
#[derive(Default)]
struct Edges {
    into: Crossing,
    out: Crossing,
}

/// The box around the middle of `content`, what its nodes take up. The first wire into it
/// (without one, the first out of it) keeps the height of its own port, as long as the box
/// stays within the height of the nodes. Only the nodes of the group decide where it is:
/// otherwise the box would slip away under the pointer that drags it.
fn box_around(
    content: CanvasRect,
    width: f32,
    into: Vec<(PortRef, f32)>,
    out: Vec<(PortRef, f32)>,
    metrics: &NodeMetrics,
) -> GroupGeometry {
    let rows = into.len().max(out.len()).max(TEXT_ROWS);
    let height = metrics.header_height + rows as f32 * metrics.row_height;
    let (highest, lowest) = (content.min.y, content.max.y - height);
    let first = into.first().or(out.first()).map(|(_, y)| *y);
    let top = first
        .map_or(highest, |y| {
            y - metrics.header_height - 0.5 * metrics.row_height
        })
        // A box higher than its nodes covers all of their height.
        .max(highest.min(lowest))
        .min(highest.max(lowest));
    let left = content.min.x + (content.width() - width) / 2.0;
    let at = CanvasPoint::new(left, top);
    let row_y = |row: usize| top + metrics.header_height + (row as f32 + 0.5) * metrics.row_height;
    let on_edge = |sources: Vec<(PortRef, f32)>, x: f32| {
        sources
            .into_iter()
            .enumerate()
            .map(|(row, (source, _))| (source, CanvasPoint::new(x, row_y(row))))
            .collect()
    };
    GroupGeometry {
        rect: CanvasRect::from_min_size(at, CanvasVec::new(width, height)),
        header: CanvasRect::from_min_size(at, CanvasVec::new(width, metrics.header_height)),
        inputs: on_edge(into, left),
        outputs: on_edge(out, left + width),
        ..GroupGeometry::default()
    }
}

impl GeometryCache {
    /// The boxes of the collapsed groups, in the order of the groups of the document. A
    /// group inside another collapsed group and one without a placed node have none.
    pub fn groups(&self) -> &[GroupGeometry] {
        &self.boxes
    }

    /// The box of the collapsed group `id`.
    pub fn group(&self, id: &str) -> Option<&GroupGeometry> {
        self.boxes.iter().find(|group| group.id == id)
    }

    /// The box of the collapsed group `node` is in.
    pub fn box_of(&self, node: &NodeId) -> Option<&GroupGeometry> {
        self.boxes.get(*self.box_index.get(node)?)
    }

    /// Whether `node` is in a collapsed group, which is drawn in its place.
    pub fn is_hidden(&self, node: &NodeId) -> bool {
        self.box_index.contains_key(node)
    }

    /// Whether a wire from `source` to `reader` stays inside one collapsed group.
    pub(crate) fn within_one_box(&self, source: &NodeId, reader: Option<&NodeId>) -> bool {
        let index = |node: &NodeId| self.box_index.get(node);
        index(source).is_some_and(|found| reader.and_then(index) == Some(found))
    }

    /// Reports the width the drawing layer measured for the title and the texts of the group
    /// `id`. Its box, if it has one, is computed anew at the next sync if the width changed.
    pub fn set_group_width(&mut self, id: &str, width: f32) {
        if self.group_widths.get(id) != Some(&width) {
            self.group_widths.insert(id.to_owned(), width);
            self.group_pending.insert(id.to_owned());
        }
    }

    /// The width the drawing layer reported for a group, if any.
    pub fn group_width_of(&self, id: &str) -> Option<f32> {
        self.group_widths.get(id).copied()
    }

    /// The places the nodes in collapsed groups take when their groups open.
    pub(crate) fn hidden_places(&self) -> Vec<CanvasRect> {
        if self.boxes.is_empty() {
            return Vec::new();
        }
        self.nodes
            .values()
            .filter_map(|cached| cached.own.as_ref().map(|own| own.rect))
            .collect()
    }

    /// Brings the boxes up to date once the nodes in `dirty` have their own shapes. With
    /// `regroup` it finds out anew which nodes are in which box; otherwise only the boxes of
    /// dirty nodes and those with a new width are computed. Every node whose shape changed
    /// with its box is added to `dirty`. Returns whether wires may have gained or lost their
    /// shape.
    pub(crate) fn sync_boxes(
        &mut self,
        doc: &GraphDoc,
        regroup: bool,
        dirty: &mut FastSet<NodeId>,
    ) -> bool {
        let measured = std::mem::take(&mut self.group_pending);
        let mut rewire = false;
        if regroup {
            let before = std::mem::take(&mut self.box_index);
            rewire = !before.is_empty();
            for node in before.into_keys() {
                self.show_own(&node);
                dirty.insert(node);
            }
            self.find_boxes(doc);
            rewire |= !self.boxes.is_empty();
        }
        let wanted: Vec<bool> = self
            .boxes
            .iter()
            .map(|group| {
                regroup
                    || measured.contains(&group.id)
                    || group.members.iter().any(|node| dirty.contains(node))
            })
            .collect();
        if !wanted.contains(&true) {
            return rewire;
        }
        let edges = self.crossings(doc, &wanted);
        for (index, (edges, wanted)) in edges.into_iter().zip(wanted).enumerate() {
            if wanted {
                self.compute_box(doc, index, edges, dirty);
            }
        }
        rewire
    }

    /// Finds the outermost collapsed groups and the nodes in them.
    fn find_boxes(&mut self, doc: &GraphDoc) {
        self.boxes.clear();
        self.group_widths.retain(|id, _| doc.group(id).is_some());
        for group in doc.groups() {
            if !group.collapsed || doc.group_hidden_by(&group.id).is_some() {
                continue;
            }
            let nodes = doc.group_nodes(&group.id);
            let members: Vec<NodeId> = nodes
                .iter()
                .filter(|node| self.cached_node(node).is_some())
                .cloned()
                .collect();
            if members.is_empty() {
                continue;
            }
            let index = self.boxes.len();
            self.box_index
                .extend(nodes.into_iter().map(|node| (node, index)));
            self.boxes.push(GroupGeometry {
                id: group.id.clone(),
                members,
                ..GroupGeometry::default()
            });
        }
    }

    /// What is read across the edges of the `wanted` boxes; the others stay empty.
    fn crossings(&self, doc: &GraphDoc, wanted: &[bool]) -> Vec<Edges> {
        let mut edges: Vec<Edges> = wanted.iter().map(|_| Edges::default()).collect();
        let index = |node: &NodeId| self.box_index.get(node).copied();
        let asked = |index: Option<usize>| {
            index.filter(|index| wanted.get(*index).copied().unwrap_or(false))
        };
        let mut leaves = |source: &PortRef, writer: Option<usize>| {
            if let Some(found) = asked(writer).and_then(|index| edges.get_mut(index))
                && let Some(cached) = self.cached_node(&source.node)
            {
                let own = cached.own_shape();
                let at = own.output(&source.port).unwrap_or(own.header.center());
                found.out.add(source, at.y);
            }
        };
        let graph = doc.graph();
        for source in graph.nodes.iter().flat_map(|node| {
            let reader = index(&node.id);
            node.inputs
                .values()
                .filter(move |source| index(&source.node) != reader)
        }) {
            leaves(source, index(&source.node));
        }
        for source in &graph.outputs {
            leaves(source, index(&source.node));
        }
        for node in &graph.nodes {
            let Some(reader) = asked(index(&node.id)) else {
                continue;
            };
            let (Some(cached), Some(found)) = (self.cached_node(&node.id), edges.get_mut(reader))
            else {
                continue;
            };
            let own = cached.own_shape();
            for (input, source) in &node.inputs {
                if index(&source.node) != Some(reader) && doc.contains(&source.node) {
                    let at = own.input(input).unwrap_or(own.header.center());
                    found.into.add(source, at.y);
                }
            }
        }
        edges
    }

    /// Computes the box `index` and gives its shape to the nodes in it.
    fn compute_box(
        &mut self,
        doc: &GraphDoc,
        index: usize,
        edges: Edges,
        dirty: &mut FastSet<NodeId>,
    ) {
        let Some(group) = self.boxes.get_mut(index).map(std::mem::take) else {
            return;
        };
        let content = group
            .members
            .iter()
            .filter_map(|node| self.cached_node(node).map(|cached| cached.own_shape().rect))
            .reduce(|all, rect| all.union(rect));
        let Some(content) = content else {
            return;
        };
        let width = self
            .group_width_of(&group.id)
            .filter(|width| width.is_finite())
            .map_or(self.metrics.min_width, |width| {
                width.max(self.metrics.min_width)
            });
        let (into, out) = (edges.into.sorted(), edges.out.sorted());
        let group = GroupGeometry {
            id: group.id,
            members: group.members,
            ..box_around(content, width, into, out, &self.metrics)
        };
        for id in &group.members {
            if let Some(shape) = self.shape_in(doc, &group, id) {
                self.show_as(id, shape);
            }
            dirty.insert(id.clone());
        }
        if let Some(place) = self.boxes.get_mut(index) {
            *place = group;
        }
    }

    /// The shape of the box `group` for the node `id` in it: its ports are where their wires
    /// cross the edge, all others at the height of the title.
    fn shape_in(&self, doc: &GraphDoc, group: &GroupGeometry, id: &NodeId) -> Option<NodeGeometry> {
        let own = self.cached_node(id)?.own_shape();
        let node = doc.node(id)?;
        let (rect, middle) = (group.rect, group.header.center().y);
        let input = |name: &str| {
            let source = node.inputs.get(name)?;
            group.input(source)
        };
        let output = |port: &str| {
            let source = PortRef {
                node: id.clone(),
                port: port.to_owned(),
            };
            group.output(&source)
        };
        Some(NodeGeometry {
            rect,
            header: group.header,
            inputs: own
                .inputs
                .iter()
                .map(|(name, _)| {
                    let at = input(name).unwrap_or(CanvasPoint::new(rect.min.x, middle));
                    (name.clone(), at)
                })
                .collect(),
            outputs: own
                .outputs
                .iter()
                .map(|(port, _)| {
                    let at = output(port).unwrap_or(CanvasPoint::new(rect.max.x, middle));
                    (port.clone(), at)
                })
                .collect(),
            footer: None,
        })
    }

    /// Gives a node the shape of its box and keeps its own beside it.
    fn show_as(&mut self, id: &NodeId, shape: NodeGeometry) {
        self.reshape(id, |cached| {
            let before = std::mem::replace(&mut cached.geometry, shape);
            if cached.own.is_none() {
                cached.own = Some(Box::new(before));
            }
        });
    }

    /// Gives a node its own shape back.
    fn show_own(&mut self, id: &NodeId) {
        self.reshape(id, |cached| {
            if let Some(own) = cached.own.take() {
                cached.geometry = *own;
            }
        });
    }
}
