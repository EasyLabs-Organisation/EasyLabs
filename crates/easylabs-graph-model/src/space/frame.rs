//! One frame of the view in space: what is drawn, in which order, and what lies under a
//! point.
//!
//! **What is drawn.** Of all boxes whose middle lands in or near the view, at most
//! [`BOX_LIMIT`] are drawn: those nearest the middle of the view (the box with the focus is
//! always among them). A frame says how many it drew of how many there are, so that the
//! view can say so. Wires are drawn between drawn boxes only, at most [`WIRE_LIMIT`] (the
//! wires of the focused box first); labels at most for [`LABEL_LIMIT`] boxes.
//!
//! **Order.** Every box has the same footprint and stands on the ground in a grid, so two
//! boxes that overlap on the screen are always told apart by a vertical plane between them,
//! and the one nearer the viewer is the one whose footprint middle is nearer. Items are
//! therefore sorted by the depth of their place on the ground, farthest first: boxes by the
//! middle of their footprint, wires and hull edges by their middle. Of a box only the faces
//! that face the viewer are drawn; they never overlap each other.

use super::camera::{OrbitCamera, SpaceProjection};
use super::layout::{FOOTPRINT, MAX_HEIGHT, SpaceLayout, SpaceNode, Vec3};
use crate::{ScreenPoint, ScreenRect};
use std::cmp::Ordering;

/// The most boxes one frame draws.
pub const BOX_LIMIT: usize = 1_500;
/// The most wires one frame draws.
pub const WIRE_LIMIT: usize = 3_000;
/// The most boxes of one frame that carry a label (the focused one always does).
pub const LABEL_LIMIT: usize = 120;
/// The most group hulls one frame draws.
const HULL_LIMIT: usize = 200;
/// A face is drawn only if it faces the viewer at least this much (the cosine of the angle
/// between its normal and the direction toward the viewer).
const FACING: f32 = 1e-4;

/// A side of a box.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FaceSide {
    /// The top.
    Top,
    /// The bottom, seen only from below.
    Bottom,
    /// The side toward the later layers.
    FlowOut,
    /// The side toward the earlier layers.
    FlowIn,
    /// The side toward the higher places of the layer.
    SidePlus,
    /// The side toward the lower places of the layer.
    SideMinus,
}

impl FaceSide {
    /// Every side.
    pub const ALL: [FaceSide; 6] = [
        Self::Top,
        Self::Bottom,
        Self::FlowOut,
        Self::FlowIn,
        Self::SidePlus,
        Self::SideMinus,
    ];

    /// The outward normal.
    pub fn normal(self) -> Vec3 {
        match self {
            Self::Top => Vec3::new(0.0, 1.0, 0.0),
            Self::Bottom => Vec3::new(0.0, -1.0, 0.0),
            Self::FlowOut => Vec3::new(1.0, 0.0, 0.0),
            Self::FlowIn => Vec3::new(-1.0, 0.0, 0.0),
            Self::SidePlus => Vec3::new(0.0, 0.0, 1.0),
            Self::SideMinus => Vec3::new(0.0, 0.0, -1.0),
        }
    }

    /// The four corners of this side of the box from `low` to `high`, in order around it.
    pub fn corners(self, low: Vec3, high: Vec3) -> [Vec3; 4] {
        let (l, h) = (low, high);
        match self {
            Self::Top => [
                Vec3::new(l.x, h.y, l.z),
                Vec3::new(l.x, h.y, h.z),
                Vec3::new(h.x, h.y, h.z),
                Vec3::new(h.x, h.y, l.z),
            ],
            Self::Bottom => [
                Vec3::new(l.x, l.y, l.z),
                Vec3::new(h.x, l.y, l.z),
                Vec3::new(h.x, l.y, h.z),
                Vec3::new(l.x, l.y, h.z),
            ],
            Self::FlowOut => [
                Vec3::new(h.x, l.y, l.z),
                Vec3::new(h.x, h.y, l.z),
                Vec3::new(h.x, h.y, h.z),
                Vec3::new(h.x, l.y, h.z),
            ],
            Self::FlowIn => [
                Vec3::new(l.x, l.y, h.z),
                Vec3::new(l.x, h.y, h.z),
                Vec3::new(l.x, h.y, l.z),
                Vec3::new(l.x, l.y, l.z),
            ],
            Self::SidePlus => [
                Vec3::new(l.x, l.y, h.z),
                Vec3::new(h.x, l.y, h.z),
                Vec3::new(h.x, h.y, h.z),
                Vec3::new(l.x, h.y, h.z),
            ],
            Self::SideMinus => [
                Vec3::new(l.x, l.y, l.z),
                Vec3::new(l.x, h.y, l.z),
                Vec3::new(h.x, h.y, l.z),
                Vec3::new(h.x, l.y, l.z),
            ],
        }
    }
}

/// One face of a drawn box, on the screen.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DrawnFace {
    /// Which side.
    pub side: FaceSide,
    /// Its corners on the screen, in order around it.
    pub corners: [ScreenPoint; 4],
}

impl DrawnFace {
    /// Whether `point` lies on the face (its edges included).
    pub fn contains(&self, point: ScreenPoint) -> bool {
        let mut positive = false;
        let mut negative = false;
        let mut area = 0.0f32;
        for index in 0..4 {
            let a = self.corners[index];
            let b = self.corners[(index + 1) % 4];
            let cross = (b.x - a.x) * (point.y - a.y) - (b.y - a.y) * (point.x - a.x);
            positive |= cross > 0.0;
            negative |= cross < 0.0;
            area += a.x * b.y - b.x * a.y;
        }
        area.abs() > 1e-6 && !(positive && negative)
    }
}

/// One drawn box.
#[derive(Debug, Clone, PartialEq)]
pub struct DrawnBox {
    /// The index of its node in [`SpaceLayout::nodes`].
    pub node: usize,
    /// The depth of the middle of its footprint (larger: farther).
    pub depth: f32,
    /// The faces toward the viewer, at most three.
    pub faces: Vec<DrawnFace>,
    /// Where its label goes: the middle of its top on the screen.
    pub label_at: ScreenPoint,
    /// Whether it carries a label in this frame.
    pub labeled: bool,
    /// Whether its node is selected.
    pub selected: bool,
    /// Whether its node has the focus.
    pub current: bool,
}

impl DrawnBox {
    /// The rectangle around its faces on the screen.
    pub fn bounds(&self) -> Option<ScreenRect> {
        ScreenRect::around(self.faces.iter().flat_map(|face| face.corners))
    }
}

/// One thing to draw.
#[derive(Debug, Clone, PartialEq)]
pub enum SpaceItem {
    /// A box.
    Box(DrawnBox),
    /// A wire, as a straight line.
    Wire {
        /// The index in [`SpaceLayout::wires`].
        wire: usize,
        /// Where it leaves its writer.
        from: ScreenPoint,
        /// Where it reaches its reader.
        to: ScreenPoint,
        /// The depth of its middle on the ground.
        depth: f32,
        /// Whether it touches the focused node.
        current: bool,
    },
    /// One of the twelve edges of the hull of a group.
    HullEdge {
        /// The index in [`SpaceLayout::groups`].
        group: usize,
        /// One end.
        from: ScreenPoint,
        /// The other end.
        to: ScreenPoint,
        /// The depth of its middle on the ground.
        depth: f32,
    },
}

impl SpaceItem {
    /// The depth the item is sorted by.
    pub fn depth(&self) -> f32 {
        match self {
            Self::Box(drawn) => drawn.depth,
            Self::Wire { depth, .. } | Self::HullEdge { depth, .. } => *depth,
        }
    }

    fn rank(&self) -> (u8, usize) {
        match self {
            Self::HullEdge { group, .. } => (0, *group),
            Self::Wire { wire, .. } => (1, *wire),
            Self::Box(drawn) => (2, drawn.node),
        }
    }
}

/// What one frame draws, from back to front.
#[derive(Debug, Clone, PartialEq)]
pub struct SpaceFrame {
    /// The projection of the frame.
    pub projection: SpaceProjection,
    /// Everything to draw, farthest first.
    pub items: Vec<SpaceItem>,
    /// Where the title of each drawn hull goes, by index in [`SpaceLayout::groups`].
    pub hull_labels: Vec<(usize, ScreenPoint)>,
    /// How many boxes are drawn.
    pub shown: usize,
    /// How many boxes the graph has.
    pub total: usize,
    /// Whether boxes in or near the view were left out because of [`BOX_LIMIT`].
    pub capped: bool,
    /// How many wires are drawn.
    pub wires_shown: usize,
}

impl SpaceFrame {
    /// The frame of `layout` seen by `camera` in `viewport`, with the nodes at the indices
    /// `selected` drawn as selected and `current` (if any) as the one with the focus, and
    /// at most `box_limit` boxes and `wire_limit` wires.
    pub fn build(
        layout: &SpaceLayout,
        camera: &OrbitCamera,
        viewport: ScreenRect,
        selected: &[usize],
        current: Option<usize>,
        box_limit: usize,
        wire_limit: usize,
    ) -> Self {
        let projection = SpaceProjection::new(camera, layout.center, layout.radius, viewport);
        let total = layout.nodes.len();
        let middle = viewport.center();
        // A box is at most this far, on the screen, from where its middle lands.
        let margin = (FOOTPRINT * 1.5 + MAX_HEIGHT) * projection.scale();
        let reach = viewport.expand(margin.min(1e7));
        let mut near: Vec<(f32, usize)> = Vec::new();
        for (index, node) in layout.nodes.iter().enumerate() {
            let (at, _) = projection.project(node.center());
            if reach.contains(at) {
                near.push((distance_squared(at, middle), index));
            }
        }
        let capped = near.len() > box_limit;
        if capped {
            keep_nearest(&mut near, box_limit);
            if let Some(focus) = current
                && !near.iter().any(|(_, index)| *index == focus)
                && let Some((_, last)) = near.iter_mut().max_by(|a, b| by_distance(a, b))
            {
                // The focused box is in reach (or it would not matter): it replaces the
                // farthest box kept.
                let (at, _) = projection.project(layout.nodes[focus].center());
                if reach.contains(at) {
                    *last = focus;
                }
            }
        }
        let labeled: Vec<usize> = {
            let mut by_nearness = near.clone();
            keep_nearest(&mut by_nearness, LABEL_LIMIT);
            by_nearness.into_iter().map(|(_, index)| index).collect()
        };
        let mut drawn = vec![false; total];
        for (_, index) in &near {
            drawn[*index] = true;
        }
        let mut is_selected = vec![false; total];
        for index in selected {
            if let Some(flag) = is_selected.get_mut(*index) {
                *flag = true;
            }
        }
        let mut is_labeled = vec![false; total];
        for index in labeled {
            is_labeled[index] = true;
        }
        let toward = projection.toward_viewer();
        let mut items = Vec::with_capacity(near.len() * 2);
        for (_, index) in &near {
            let node = &layout.nodes[*index];
            items.push(SpaceItem::Box(drawn_box(
                &projection,
                toward,
                node,
                *index,
                is_selected[*index],
                current == Some(*index),
                is_labeled[*index] || current == Some(*index),
            )));
        }

        let mut wires: Vec<usize> = (0..layout.wires.len())
            .filter(|wire| {
                let wire = layout.wires[*wire];
                drawn[wire.from] && drawn[wire.to]
            })
            .collect();
        if wires.len() > wire_limit {
            // The wires of the focused box first, then in the order of the flow.
            let touches = |wire: &usize| {
                let wire = layout.wires[*wire];
                current.is_some_and(|focus| wire.from == focus || wire.to == focus)
            };
            wires.sort_by_key(|wire| (!touches(wire), *wire));
            wires.truncate(wire_limit);
        }
        let wires_shown = wires.len();
        for wire in wires {
            let link = layout.wires[wire];
            let (writer, reader) = (&layout.nodes[link.from], &layout.nodes[link.to]);
            let start = Vec3::new(
                writer.ground.x + FOOTPRINT * 0.5,
                writer.height * 0.5,
                writer.ground.z,
            );
            let end = Vec3::new(
                reader.ground.x - FOOTPRINT * 0.5,
                reader.height * 0.5,
                reader.ground.z,
            );
            let (from, _) = projection.project(start);
            let (to, _) = projection.project(end);
            let middle = start.midpoint(end);
            items.push(SpaceItem::Wire {
                wire,
                from,
                to,
                depth: projection.depth(Vec3::new(middle.x, 0.0, middle.z)),
                current: current.is_some_and(|focus| link.from == focus || link.to == focus),
            });
        }

        let mut hull_labels = Vec::new();
        for (group, hull) in layout.groups.iter().enumerate().take(HULL_LIMIT) {
            let edges = hull_edges(hull.min, hull.max);
            let ends: Vec<_> = edges
                .iter()
                .map(|(a, b)| (projection.project(*a).0, projection.project(*b).0))
                .collect();
            let around = ScreenRect::around(ends.iter().flat_map(|(a, b)| [*a, *b]));
            if !around.is_some_and(|rect| rect.intersects(&viewport)) {
                continue;
            }
            for ((a, b), (from, to)) in edges.iter().zip(ends) {
                let middle = a.midpoint(*b);
                items.push(SpaceItem::HullEdge {
                    group,
                    from,
                    to,
                    depth: projection.depth(Vec3::new(middle.x, 0.0, middle.z)),
                });
            }
            let top = [
                Vec3::new(hull.min.x, hull.max.y, hull.min.z),
                Vec3::new(hull.min.x, hull.max.y, hull.max.z),
                Vec3::new(hull.max.x, hull.max.y, hull.min.z),
                Vec3::new(hull.max.x, hull.max.y, hull.max.z),
            ];
            // The title stands at the middle of the long top edge (along the flow) that lies
            // higher on the screen: above the boxes, and in the middle of what the hull spans,
            // so that nested hulls do not put their titles at the same corner.
            let highest = [(0, 2), (1, 3)]
                .iter()
                .map(|(a, b)| projection.project(top[*a].midpoint(top[*b])).0)
                .min_by(|a, b| a.y.total_cmp(&b.y).then(a.x.total_cmp(&b.x)));
            if let Some(at) = highest {
                hull_labels.push((group, at));
            }
        }

        items.sort_by(|a, b| {
            b.depth()
                .total_cmp(&a.depth())
                .then_with(|| a.rank().cmp(&b.rank()))
        });
        Self {
            projection,
            items,
            hull_labels,
            shown: near.len(),
            total,
            capped,
            wires_shown,
        }
    }

    /// The node (index in [`SpaceLayout::nodes`]) of the front box under `point`, if any.
    pub fn hit_test(&self, point: ScreenPoint) -> Option<usize> {
        if !point.is_finite() {
            return None;
        }
        self.items.iter().rev().find_map(|item| match item {
            SpaceItem::Box(drawn) if drawn.faces.iter().any(|face| face.contains(point)) => {
                Some(drawn.node)
            }
            _ => None,
        })
    }

    /// The drawn box of the node at `index` in [`SpaceLayout::nodes`], if it is drawn.
    pub fn drawn(&self, index: usize) -> Option<&DrawnBox> {
        self.boxes().find(|drawn| drawn.node == index)
    }

    /// Every drawn box, from back to front.
    pub fn boxes(&self) -> impl Iterator<Item = &DrawnBox> {
        self.items.iter().filter_map(|item| match item {
            SpaceItem::Box(drawn) => Some(drawn),
            _ => None,
        })
    }
}

fn drawn_box(
    projection: &SpaceProjection,
    toward: Vec3,
    node: &SpaceNode,
    index: usize,
    selected: bool,
    current: bool,
    labeled: bool,
) -> DrawnBox {
    let (low, high) = (node.min(), node.max());
    let faces = FaceSide::ALL
        .iter()
        .filter(|side| side.normal().dot(toward) > FACING)
        .map(|side| DrawnFace {
            side: *side,
            corners: side
                .corners(low, high)
                .map(|corner| projection.project(corner).0),
        })
        .collect();
    let top = Vec3::new(node.ground.x, node.height, node.ground.z);
    DrawnBox {
        node: index,
        depth: projection.depth(node.ground),
        faces,
        label_at: projection.project(top).0,
        labeled,
        selected,
        current,
    }
}

/// The twelve edges of the box from `low` to `high`.
fn hull_edges(low: Vec3, high: Vec3) -> [(Vec3, Vec3); 12] {
    let corner = |x: bool, y: bool, z: bool| {
        Vec3::new(
            if x { high.x } else { low.x },
            if y { high.y } else { low.y },
            if z { high.z } else { low.z },
        )
    };
    [
        (corner(false, false, false), corner(true, false, false)),
        (corner(false, true, false), corner(true, true, false)),
        (corner(false, false, true), corner(true, false, true)),
        (corner(false, true, true), corner(true, true, true)),
        (corner(false, false, false), corner(false, true, false)),
        (corner(true, false, false), corner(true, true, false)),
        (corner(false, false, true), corner(false, true, true)),
        (corner(true, false, true), corner(true, true, true)),
        (corner(false, false, false), corner(false, false, true)),
        (corner(true, false, false), corner(true, false, true)),
        (corner(false, true, false), corner(false, true, true)),
        (corner(true, true, false), corner(true, true, true)),
    ]
}

fn distance_squared(a: ScreenPoint, b: ScreenPoint) -> f32 {
    let (dx, dy) = (a.x - b.x, a.y - b.y);
    dx * dx + dy * dy
}

fn by_distance(a: &(f32, usize), b: &(f32, usize)) -> Ordering {
    a.0.total_cmp(&b.0).then(a.1.cmp(&b.1))
}

/// Keeps the `limit` entries nearest the middle, in no particular order.
fn keep_nearest(entries: &mut Vec<(f32, usize)>, limit: usize) {
    if entries.len() <= limit {
        return;
    }
    if limit == 0 {
        entries.clear();
        return;
    }
    entries.select_nth_unstable_by(limit - 1, by_distance);
    entries.truncate(limit);
}
