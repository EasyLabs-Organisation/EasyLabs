//! Groups of nodes: an open group is a dashed frame with its title around its nodes and
//! inner groups; a collapsed group is one box over the place of its nodes, which are hidden.
//!
//! The groups live in the document ([`GraphDoc::groups`]). A collapsed box covers exactly
//! the place its nodes take, ports included, so the canvas can take every press inside it
//! for the group: what is drawn and what answers the pointer stay the same. The title band
//! of an open frame takes presses too: it drags the group with everything in it.

use crate::Projection;
use crate::group_texts::{blocks_in, number_and_note};
use crate::paint_nodes::{paint_box, paint_frame, paint_problems, paint_tag, problems_at, put};
use crate::scene::Scene;
use crate::text_cache::TextCache;
use easylabs_egui_kit::KitTheme;
use easylabs_graph_model::{Arg, DetailLevel, GeometryCache, GraphDoc, Msg, NodeGroup, ProblemRef};
use easylabs_ir::NodeId;
use easylabs_theme::Role;
use egui::{Align2, Pos2, Rect, Shape, Stroke, StrokeKind, Vec2};
use std::collections::HashMap;

/// A collapsed group as drawn.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct GroupBox {
    /// The place of the group in the list of the document.
    pub(crate) index: usize,
    /// The box in the window.
    pub(crate) rect: Rect,
    /// Its placed nodes, inner groups included, in the order of the node list.
    pub(crate) members: Vec<NodeId>,
}

/// An open group as drawn.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct GroupFrame {
    /// The place of the group in the list of the document.
    pub(crate) index: usize,
    /// The frame in the window, title band included.
    pub(crate) rect: Rect,
    /// The band with the title at the top of the frame.
    pub(crate) band: Rect,
    /// Its placed nodes, inner groups included, in the order of the node list.
    pub(crate) members: Vec<NodeId>,
}

/// Where the groups are in one frame.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct GroupLayout {
    /// The collapsed groups that are drawn (not inside another collapsed group).
    pub(crate) boxes: Vec<GroupBox>,
    /// The open groups that are drawn, outer ones first.
    pub(crate) frames: Vec<GroupFrame>,
}

impl GroupLayout {
    /// The collapsed group whose box holds `point`.
    pub(crate) fn box_at(&self, point: Pos2) -> Option<&GroupBox> {
        self.boxes
            .iter()
            .rev()
            .find(|group| group.rect.contains(point))
    }

    /// The open group whose title band holds `point`, the innermost first.
    pub(crate) fn band_at(&self, point: Pos2) -> Option<&GroupFrame> {
        self.frames
            .iter()
            .rev()
            .find(|frame| frame.band.contains(point))
    }

    /// The collapsed group that hides `node`.
    pub(crate) fn box_of(&self, node: &NodeId) -> Option<&GroupBox> {
        self.boxes.iter().find(|group| group.members.contains(node))
    }

    /// The drawn place of the group `index`, box or frame.
    pub(crate) fn rect_of(&self, index: usize) -> Option<Rect> {
        let boxed = self.boxes.iter().find(|found| found.index == index);
        let framed = self.frames.iter().find(|found| found.index == index);
        boxed
            .map(|found| found.rect)
            .or_else(|| framed.map(|found| found.rect))
    }
}

/// The room around the nodes of an open group, and the height of its title band, in canvas
/// units: the sizes of the design at zoom 1.
fn frame_room(theme: &KitTheme) -> (f32, f32) {
    let m = theme.metrics();
    (m.gap_l, theme.fonts().body * 1.4 + 2.0 * m.gap_xs)
}

/// Where the groups of `doc` are under `projection`: the boxes of the collapsed ones as
/// `cache` has them, and the frames around the nodes of the open ones. Groups inside a
/// collapsed group and groups without placed nodes are not drawn.
pub(crate) fn layout(
    doc: &GraphDoc,
    cache: &GeometryCache,
    theme: &KitTheme,
    projection: &Projection,
) -> GroupLayout {
    let mut found = GroupLayout::default();
    let groups = doc.groups();
    if groups.is_empty() {
        return found;
    }
    let (pad, band) = frame_room(theme);
    let (pad, band) = (pad * projection.zoom(), band * projection.zoom());
    let depth = |group: &NodeGroup| doc.group_chain(&group.id).len();
    let mut order: Vec<usize> = (0..groups.len())
        .filter(|index| doc.group_hidden_by(&groups[*index].id).is_none())
        .collect();
    // Inner groups first, so that every frame can hold the frames inside it.
    order.sort_by_key(|index| std::cmp::Reverse(depth(&groups[*index])));
    // In the window, so that the title band is on top in both flow directions.
    let mut drawn: HashMap<&str, Rect> = HashMap::new();
    let mut frames = Vec::new();
    for index in order {
        let group = &groups[index];
        if group.collapsed {
            if let Some(shape) = cache.group(&group.id) {
                let rect = projection.rect_to_display(shape.rect);
                drawn.insert(group.id.as_str(), rect);
                found.boxes.push(GroupBox {
                    index,
                    rect,
                    members: shape.members.clone(),
                });
            }
            continue;
        }
        let members: Vec<NodeId> = doc
            .group_nodes(&group.id)
            .into_iter()
            .filter(|node| cache.node(node).is_some())
            .collect();
        if members.is_empty() {
            continue;
        }
        let direct = group.members.iter().filter_map(|node| {
            cache
                .node(node)
                .map(|shape| projection.rect_to_display(shape.rect))
        });
        let inner = groups
            .iter()
            .filter(|child| child.parent.as_deref() == Some(group.id.as_str()))
            .filter_map(|child| drawn.get(child.id.as_str()).copied());
        let Some(content) = direct.chain(inner).reduce(|all, rect| all.union(rect)) else {
            continue;
        };
        let outer = Rect::from_min_max(
            content.min - Vec2::new(pad, pad + band),
            content.max + Vec2::splat(pad),
        );
        drawn.insert(group.id.as_str(), outer);
        frames.push(GroupFrame {
            index,
            rect: outer,
            band: Rect::from_min_size(outer.min, Vec2::new(outer.width(), band)),
            members,
        });
    }
    // Outer frames are drawn first, below the inner ones.
    frames.reverse();
    found.frames = frames;
    found
}

/// The frames of the open groups, behind the wires.
pub(crate) fn paint_frames(scene: &Scene<'_>, text: &mut TextCache) {
    let m = scene.theme.metrics();
    let fonts = scene.theme.fonts();
    for frame in &scene.groups.frames {
        let Some(group) = scene.doc.groups().get(frame.index) else {
            continue;
        };
        let rect = frame.rect;
        if !rect.intersects(scene.rect) {
            continue;
        }
        let corners = [
            rect.left_top(),
            rect.right_top(),
            rect.right_bottom(),
            rect.left_bottom(),
            rect.left_top(),
        ];
        let dash = scene.scaled(m.gap_s).max(2.0);
        let stroke = Stroke::new(m.stroke, scene.color(Role::BorderStrong));
        scene
            .painter
            .extend(Shape::dashed_line(&corners, stroke, dash, dash / 2.0));
        if scene.detail == DetailLevel::BlocksOnly && frame.band.height() < fonts.small {
            continue;
        }
        let pad = scene.scaled(m.gap_l);
        let font = scene.font(fonts.body, false, 0.0);
        let room = (rect.width() - 2.0 * pad).max(1.0);
        let title = text.galley(&scene.ctx, &group.title, &font, Some(room));
        let at = Pos2::new(rect.min.x + pad, frame.band.center().y);
        let title_rect = Align2::LEFT_CENTER.anchor_size(at, title.size());
        scene
            .painter
            .galley(title_rect.min, title, scene.color(Role::Text));
        if let Some(note) = &group.note {
            let small = scene.font(fonts.small, false, 0.0);
            let galley = text.galley(&scene.ctx, note, &small, None);
            let right = Pos2::new(rect.max.x - pad, title_rect.center().y);
            let place = Align2::RIGHT_CENTER.anchor_size(right, galley.size());
            if place.min.x > title_rect.max.x {
                scene
                    .painter
                    .galley(place.min, galley, scene.color(Role::TextMuted));
            }
        }
    }
}

/// The name of a collapsed group for people: title, state and number of nodes.
pub(crate) fn box_name(title: &str, members: usize) -> Msg {
    let count = u64::try_from(members).unwrap_or(u64::MAX);
    Msg::new("graph_view.group.collapsed")
        .with("title", Arg::Text(title.to_owned()))
        .with("count", Arg::Count(count))
}

/// The name of an open group for people: title and number of nodes.
pub(crate) fn frame_name(title: &str, members: usize) -> Msg {
    let count = u64::try_from(members).unwrap_or(u64::MAX);
    Msg::new("graph_view.group.open")
        .with("title", Arg::Text(title.to_owned()))
        .with("count", Arg::Count(count))
}

/// The boxes of the collapsed groups, above the nodes.
pub(crate) fn paint_boxes(scene: &Scene<'_>, text: &mut TextCache) {
    let m = scene.theme.metrics();
    let fonts = scene.theme.fonts();
    for group_box in &scene.groups.boxes {
        let Some(group) = scene.doc.groups().get(group_box.index) else {
            continue;
        };
        let rect = group_box.rect;
        if !rect.intersects(scene.rect) {
            continue;
        }
        let step = scene.scaled(m.gap_xs);
        let corner = scene.theme.corner(scene.scaled(m.radius_m));
        for behind in [2.0, 1.0] {
            scene.painter.rect(
                rect.translate(Vec2::splat(step * behind)),
                corner,
                scene.color(Role::NodeBg),
                Stroke::new(m.hairline, scene.color(Role::NodeBorder)),
                StrokeKind::Inside,
            );
        }
        let blocks_only = scene.detail == DetailLevel::BlocksOnly;
        // The sizes of the design in both flow directions: the text runs from left to right.
        let header_height = scene.scaled(scene.config.metrics.header_height);
        let row_height = scene.scaled(scene.config.metrics.row_height);
        let header = (!blocks_only)
            .then(|| Rect::from_min_size(rect.min, Vec2::new(rect.width(), header_height)));
        let mut members = group_box.members.iter();
        let chosen = members.any(|member| scene.state.selection.contains(member));
        paint_box(scene, rect, header, chosen);
        let pad = scene.scaled(m.gap_s);
        let row_y = header.map_or(rect.center().y, |header| header.center().y);
        let left = rect.min.x + pad;
        let font = scene.font(
            fonts.body,
            false,
            if blocks_only { fonts.small } else { 0.0 },
        );
        let mut right = rect.max.x - pad;
        if scene.settings.block_tags && !blocks_only {
            // As at a node: the name wins over the tag.
            let tag = scene.texts.text("graph_view.tag.group");
            let name_ends = left + text.width(&scene.ctx, &group.title, &font);
            right = paint_tag(scene, text, &tag, right, row_y, name_ends);
        }
        let title = text.galley(
            &scene.ctx,
            &group.title,
            &font,
            Some((right - left).max(1.0)),
        );
        let at = Align2::LEFT_CENTER
            .anchor_size(Pos2::new(left, row_y), title.size())
            .min;
        scene.painter.galley(at, title, scene.color(Role::Text));
        if let Some(header) = header {
            let blocks = blocks_in(scene.doc, scene.catalog, scene.texts, &group_box.members);
            let number = number_and_note(scene.texts, group, group_box.members.len());
            let small = scene.font(fonts.small, false, 0.0);
            let room = (rect.width() - 2.0 * pad).max(1.0);
            let rows = [(blocks, Role::Text), (number, Role::TextMuted)];
            for (row, (words, role)) in rows.into_iter().enumerate() {
                let middle = header.max.y + (row as f32 + 0.5) * row_height;
                let galley = text.galley(&scene.ctx, &words, &small, Some(room));
                put(
                    scene,
                    galley,
                    Pos2::new(left, middle),
                    Align2::LEFT_CENTER,
                    role,
                );
            }
        }
        let problems = problems_in(scene, group_box);
        paint_frame(scene, rect, chosen, &problems);
        paint_problems(scene, text, rect, None, &problems);
    }
}

/// The problems of the nodes in a collapsed group. One shared by several of them counts once.
pub(crate) fn problems_in<'a>(scene: &Scene<'a>, group_box: &GroupBox) -> Vec<&'a ProblemRef> {
    let mut problems: Vec<_> = group_box
        .members
        .iter()
        .flat_map(|member| problems_at(scene, member))
        .collect();
    problems.sort_by_key(|problem| problem.index);
    problems.dedup_by_key(|problem| problem.index);
    problems
}
