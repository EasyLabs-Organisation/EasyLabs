//! The nodes: box, stripe of the category, title, name, tag, the small distribution, selection
//! and problems. Their ports are drawn by [`crate::paint_ports`].
//!
//! The title of a node is what people look for: whatever does not fit beside the whole title is
//! left out, and the title is cut only where nothing else is in its row. Where several nodes have
//! the same title, the name of the node in the graph comes next, before a tag or a distribution. A
//! long name loses its middle, not its end.
//!
//! A problem is never shown by colour alone: the node gets a frame, a sign with the number
//! of problems and the first problem as text below it. A node has one frame: that of its
//! problem, or else the one that says it is chosen. The tint of its title strip says so in
//! either case.

use crate::paint_ports::{input_label, paint_output_node, paint_ports};
use crate::scene::Scene;
use crate::text_cache::{BlockWidth, TextCache};
use crate::{BlockLook, CanvasTexts, FlowDirection, NodeNames, ViewSettings};
use easylabs_egui_kit::{KitTheme, Metrics, edge_stripe};
use easylabs_graph_model::{Arg, BlockPorts, DetailLevel, Msg, NodeGeometry, ProblemRef};
use easylabs_ir::{Node, NodeId};
use easylabs_theme::Role;
use egui::{Align2, Context, CornerRadius, FontId, Galley, Pos2, Rect, Stroke, StrokeKind, Vec2};
use std::sync::Arc;

/// What node widths are measured with.
pub(crate) struct Measure<'a> {
    /// The context, for laying out texts.
    pub(crate) ctx: &'a Context,
    /// The look in force.
    pub(crate) theme: &'a KitTheme,
    /// The texts.
    pub(crate) texts: &'a CanvasTexts,
    /// The settings of the view.
    pub(crate) settings: &'a ViewSettings,
}

impl Measure<'_> {
    /// The width the texts of a block need in each of its nodes at zoom 1, from left to right.
    pub(crate) fn block(
        &self,
        text: &mut TextCache,
        look: Option<&BlockLook>,
        ports: &BlockPorts,
        port_radius: f32,
    ) -> BlockWidth {
        let (ctx, texts) = (self.ctx, self.texts);
        let m = self.theme.metrics();
        let fonts = self.theme.fonts();
        let body = FontId::proportional(fonts.body);
        let small = FontId::proportional(fonts.small);
        let mut title_row = title_inset(m) + m.gap_s + text.width(ctx, &ports.title, &body);
        let look = look.filter(|_| self.settings.block_tags);
        if let Some(tag) = look.and_then(|look| look.tag.key()) {
            let tag = texts.text(tag);
            let tag = text.width(ctx, &tag, &FontId::monospace(fonts.small));
            title_row += m.gap_m + tag + 2.0 * m.gap_xs;
        }
        let rows = ports.inputs.len().max(ports.outputs.len());
        let side = (port_radius + m.gap_s).max(title_inset(m));
        let mut widest: f32 = 0.0;
        for row in 0..rows {
            let input = ports.inputs.get(row).map_or(0.0, |input| {
                let label = input_label(texts, &input.name, input.from_batch);
                text.width(ctx, &label, &small)
            });
            let output = ports
                .outputs
                .get(row)
                .map_or(0.0, |output| text.width(ctx, output, &small));
            let need = 2.0 * side + input + output + m.gap_m;
            widest = widest.max(need);
        }
        BlockWidth {
            title_row,
            ports: widest,
        }
    }

    /// The room the name of a node needs behind its title at zoom 1.
    pub(crate) fn name(&self, text: &mut TextCache, name: &str) -> f32 {
        let font = FontId::proportional(self.theme.fonts().small);
        self.theme.metrics().gap_m + text.width(self.ctx, name, &font)
    }

    /// The width of the model output node at zoom 1.
    pub(crate) fn output(&self, text: &mut TextCache) -> f32 {
        let m = self.theme.metrics();
        let title = self.texts.text("graph_view.output_node.title");
        let font = FontId::proportional(self.theme.fonts().body);
        let width = text.width(self.ctx, &title, &font);
        (width + title_inset(m) + m.gap_s).ceil()
    }
}

/// The problems at a node and at its ports.
pub(crate) fn problems_at<'a>(scene: &Scene<'a>, node: &NodeId) -> Vec<&'a ProblemRef> {
    let Some(annotations) = scene.annotations else {
        return Vec::new();
    };
    let mut found: Vec<&ProblemRef> = annotations.problems_of_node(node).iter().collect();
    found.extend(
        annotations
            .port_problems
            .iter()
            .filter(|(port, _)| port.node() == node)
            .flat_map(|(_, problems)| problems),
    );
    found.sort_by_key(|problem| problem.index);
    found.dedup_by_key(|problem| problem.index);
    found
}

/// Draws every node in sight and the model output node; returns how many nodes were drawn.
pub(crate) fn paint_nodes(scene: &Scene<'_>, text: &mut TextCache) -> usize {
    let mut drawn = 0;
    for id in scene.cache.visible_nodes(scene.nodes_visible) {
        if scene.is_hidden(&id) {
            continue;
        }
        if let (Some(node), Some(shape)) = (scene.doc.node(&id), scene.cache.node(&id)) {
            paint_node(scene, text, node, shape);
            drawn += 1;
        }
    }
    if let Some(output) = scene.cache.output_node()
        && scene.in_sight(&output.rect)
    {
        paint_output_node(scene, text, output);
    }
    drawn
}

/// Only the top corners of `corner`.
fn top_corners(corner: CornerRadius) -> CornerRadius {
    CornerRadius {
        sw: 0,
        se: 0,
        ..corner
    }
}

/// The box of a node with its title strip. The strip of a node that is `chosen` is tinted, or all
/// of the box where it has none.
pub(crate) fn paint_box(scene: &Scene<'_>, rect: Rect, header: Option<Rect>, chosen: bool) {
    let m = scene.theme.metrics();
    let corner = scene.theme.corner(scene.scaled(m.radius_m));
    scene.painter.rect(
        rect,
        corner,
        scene.color(Role::NodeBg),
        Stroke::new(m.hairline, scene.color(Role::NodeBorder)),
        StrokeKind::Inside,
    );
    if let Some(header) = header {
        scene.painter.rect_filled(
            header.shrink(m.hairline),
            top_corners(corner),
            scene.color(Role::NodeHeaderBg),
        );
    }
    if chosen {
        let (place, corner) = match header {
            Some(header) => (header, top_corners(corner)),
            None => (rect, corner),
        };
        scene.painter.rect_filled(
            place.shrink(m.hairline),
            corner,
            scene.color(Role::SelectionBg),
        );
    }
}

/// The frame around the box `rect` of what is chosen.
fn paint_chosen(scene: &Scene<'_>, rect: Rect) {
    let m = scene.theme.metrics();
    let corner = scene.theme.corner(scene.scaled(m.radius_m) + m.hairline);
    scene.painter.rect_stroke(
        rect.expand(m.hairline),
        corner,
        Stroke::new(m.strong_stroke, scene.color(Role::NodeSelected)),
        StrokeKind::Outside,
    );
}

/// The stripe of the category at the left edge of a node.
fn paint_stripe(scene: &Scene<'_>, rect: Rect, look: Option<&BlockLook>) {
    let m = scene.theme.metrics();
    let series = scene.theme.plot_series();
    let Some(color) = series.get(look.map_or(0, |look| look.category) % series.len().max(1)) else {
        return;
    };
    let corner = scene.theme.corner(scene.scaled(m.radius_m));
    let width = scene.scaled(m.stripe_width).max(m.hairline);
    edge_stripe(&scene.painter, rect, corner, width, *color);
}

/// A text at `at`, aligned by `align`.
pub(crate) fn put(
    scene: &Scene<'_>,
    galley: Arc<Galley>,
    at: Pos2,
    align: Align2,
    role: Role,
) -> Rect {
    let rect = align.anchor_size(at, galley.size());
    scene.painter.galley(rect.min, galley, scene.color(role));
    rect
}

/// How far from the left edge of a node its texts begin at zoom 1.
pub(crate) fn title_inset(metrics: &Metrics) -> f32 {
    metrics.stripe_width + metrics.gap_s
}

/// Where the name begins in the title row of a node.
fn title_left(scene: &Scene<'_>, rect: Rect) -> f32 {
    rect.min.x + scene.scaled(title_inset(scene.theme.metrics()))
}

/// Where the title row of a node ends.
pub(crate) fn title_right(scene: &Scene<'_>, rect: Rect) -> f32 {
    rect.max.x - scene.scaled(scene.theme.metrics().gap_s)
}

/// A tag that ends at `right` in the row centred on `row_y`. It is left out where it would
/// come too close to what already stands there up to `taken`. Returns where the room left of
/// the tag ends.
pub(crate) fn paint_tag(
    scene: &Scene<'_>,
    text: &mut TextCache,
    tag: &str,
    right: f32,
    row_y: f32,
    taken: f32,
) -> f32 {
    let m = scene.theme.metrics();
    let font = scene.font(scene.theme.fonts().small, true, 0.0);
    let galley = text.galley(&scene.ctx, tag, &font, None);
    let size = galley.size() + Vec2::splat(2.0 * scene.scaled(m.gap_xs));
    let pill = Rect::from_min_size(Pos2::new(right - size.x, row_y - size.y / 2.0), size);
    let room_ends = pill.min.x - scene.scaled(m.gap_s);
    if room_ends < taken {
        return right;
    }
    scene.painter.rect_stroke(
        pill,
        scene.theme.corner(scene.scaled(m.radius_s)),
        Stroke::new(m.hairline, scene.color(Role::BorderStrong)),
        StrokeKind::Inside,
    );
    put(
        scene,
        galley,
        pill.center(),
        Align2::CENTER_CENTER,
        Role::TextMuted,
    );
    room_ends
}

/// The title of a node in the row centred on `row_y`, cut where the room ends at `right`.
pub(crate) fn paint_title(
    scene: &Scene<'_>,
    text: &mut TextCache,
    rect: Rect,
    row_y: f32,
    title: &str,
    right: f32,
) {
    let left = title_left(scene, rect);
    let font = scene.font(scene.theme.fonts().body, false, 0.0);
    let galley = text.galley(&scene.ctx, title, &font, Some((right - left).max(1.0)));
    put(
        scene,
        galley,
        Pos2::new(left, row_y),
        Align2::LEFT_CENTER,
        Role::Text,
    );
}

/// The title in the middle of a node of which nothing else is written: the view is zoomed
/// out so far that only the boxes are drawn.
pub(crate) fn paint_title_alone(scene: &Scene<'_>, text: &mut TextCache, rect: Rect, title: &str) {
    let fonts = scene.theme.fonts();
    let font = scene.font(fonts.body, false, fonts.small);
    let room = rect.width() - 2.0 * scene.scaled(scene.theme.metrics().gap_s);
    let galley = text.galley(&scene.ctx, title, &font, Some(room.max(1.0)));
    put(
        scene,
        galley,
        rect.center(),
        Align2::CENTER_CENTER,
        Role::Text,
    );
}

/// The name of `node` in the graph where it stands behind its `title`.
fn name_behind<'a>(scene: &Scene<'_>, node: &'a Node, title: &str) -> Option<&'a str> {
    let wanted = match scene.settings.node_names {
        NodeNames::Always => true,
        NodeNames::Chosen => scene.is_marked(&node.id) || scene.decor.named.contains(&node.id),
    };
    (wanted && scene.shared_titles.contains(title)).then(|| node.id.as_str())
}

/// The values of the small distribution of a node; none if it is not known or not asked for.
fn distribution_of<'a>(scene: &Scene<'a>, node: &NodeId) -> &'a [f32] {
    match scene.decor.distributions.get(node) {
        Some(values) if scene.settings.node_distribution => values,
        _ => &[],
    }
}

/// The width of a bar of a small distribution, and the way from one bar to the next.
fn bar_and_step(scene: &Scene<'_>) -> (f32, f32) {
    let m = scene.theme.metrics();
    let bar = scene.scaled(m.gap_xs * 0.75).max(1.0);
    (bar, bar + scene.scaled(m.hairline).max(0.5))
}

/// The room the small distribution of `values` takes, with the gap to the name before it.
fn distribution_room(scene: &Scene<'_>, values: &[f32]) -> f32 {
    if values.is_empty() {
        return 0.0;
    }
    let (_, step) = bar_and_step(scene);
    step * values.len() as f32 + scene.scaled(scene.theme.metrics().gap_s)
}

/// The small distribution of `values`, ending at `right` in the row centred on `row_y`.
fn paint_distribution(scene: &Scene<'_>, values: &[f32], right: f32, row_y: f32) {
    let height = scene.scaled(scene.config.metrics.header_height / 2.0);
    let (bar, step) = bar_and_step(scene);
    let left = right - step * values.len() as f32;
    let bottom = row_y + height / 2.0;
    for (index, value) in values.iter().enumerate() {
        let tall = height * value.clamp(0.0, 1.0);
        let x = left + index as f32 * step;
        let shape = Rect::from_min_max(Pos2::new(x, bottom - tall), Pos2::new(x + bar, bottom));
        scene
            .painter
            .rect_filled(shape, 0.0, scene.color(Role::Accent));
    }
}

/// The title row of a node, centred on `row_y`: its title, its name in the graph where another
/// node has the same title, the small distribution of its values and the tag of its block. The
/// title wins, then the name: what does not fit beside them is left out, the tag first, since a
/// distribution is drawn only where someone asked for it.
fn paint_title_row(
    scene: &Scene<'_>,
    text: &mut TextCache,
    rect: Rect,
    row_y: f32,
    node: &Node,
    title: &str,
) {
    let fonts = scene.theme.fonts();
    let font = scene.font(fonts.body, false, 0.0);
    let title_ends = title_left(scene, rect) + text.width(&scene.ctx, title, &font);
    let mut right = title_right(scene, rect);
    let small = scene.font(fonts.small, false, 0.0);
    let name_from = title_ends + scene.scaled(scene.theme.metrics().gap_s);
    let name = name_behind(scene, node, title).and_then(|name| {
        let width = text.width(&scene.ctx, name, &small);
        // In less room than this not one of its letters could be read.
        let least = width.min(1.5 * small.size);
        let ends = (name_from + width).min(right);
        (name_from + least <= right).then_some((name, ends))
    });
    let taken = name.map_or(title_ends, |(_, ends)| ends);
    let values = distribution_of(scene, &node.id);
    let bars = distribution_room(scene, values);
    let look = scene.decor.looks.get(&node.block);
    let look = look.filter(|_| scene.settings.block_tags);
    if let Some(tag) = look.and_then(|look| look.tag.key()) {
        let tag = scene.texts.text(tag);
        right = paint_tag(scene, text, &tag, right, row_y, taken + bars);
    }
    if bars > 0.0 && taken + bars <= right {
        paint_distribution(scene, values, right, row_y);
        right -= bars;
    }
    if let Some((name, _)) = name {
        let galley = text.name(&scene.ctx, name, &small, right - name_from);
        let at = Pos2::new(name_from, row_y);
        put(scene, galley, at, Align2::LEFT_CENTER, Role::TextMuted);
    }
    paint_title(scene, text, rect, row_y, title, right);
}

/// One node.
fn paint_node(scene: &Scene<'_>, text: &mut TextCache, node: &Node, shape: &NodeGeometry) {
    let rect = scene.projection.rect_to_display(shape.rect);
    let chosen = scene.state.selection.contains(&node.id);
    let ports = scene.catalog.ports_of(node, scene.doc.graph());
    let look = scene.decor.looks.get(&node.block);
    let left_to_right = scene.settings.flow == FlowDirection::LeftToRight;
    let blocks_only = scene.detail == DetailLevel::BlocksOnly;
    let header =
        (left_to_right && !blocks_only).then(|| scene.projection.rect_to_display(shape.header));
    let problems = problems_at(scene, &node.id);
    paint_box(scene, rect, header, chosen);
    paint_stripe(scene, rect, look);
    paint_frame(scene, rect, chosen, &problems);
    if blocks_only {
        paint_title_alone(scene, text, rect, &ports.title);
    } else {
        let row_y = header.map_or(rect.center().y, |header| header.center().y);
        paint_title_row(scene, text, rect, row_y, node, &ports.title);
        paint_ports(scene, text, node, shape, &ports);
    }
    let footer = shape
        .footer
        .map(|footer| scene.projection.rect_to_display(footer));
    paint_problems(scene, text, rect, footer, &problems);
}

/// The sign at the upper right corner of the box `rect` with the number of its problems.
pub(crate) fn paint_badge(scene: &Scene<'_>, text: &mut TextCache, rect: Rect, problems: usize) {
    let m = scene.theme.metrics();
    let fonts = scene.theme.fonts();
    let count = i64::try_from(problems).unwrap_or(i64::MAX);
    let sign = scene
        .texts
        .render(&Msg::new("graph_view.problem.sign").with("count", Arg::Int(count)));
    let font = scene.font(
        fonts.small,
        false,
        fonts.small * scene.config.lod_shape_labels,
    );
    let galley = text.galley(&scene.ctx, &sign, &font, None);
    let pad = Vec2::new(m.gap_xs, m.hairline);
    let badge = Rect::from_center_size(rect.right_top(), galley.size() + 2.0 * pad);
    scene.painter.rect_filled(
        badge,
        scene.theme.corner(badge.height() / 2.0),
        scene.color(Role::Danger),
    );
    put(
        scene,
        galley,
        badge.center(),
        Align2::CENTER_CENTER,
        Role::CanvasBg,
    );
}

/// The frame around the box `rect` of what has `problems`, or else of what is `chosen`. Painted
/// before the ports: they lie on it.
pub(crate) fn paint_frame(scene: &Scene<'_>, rect: Rect, chosen: bool, problems: &[&ProblemRef]) {
    if problems.is_empty() {
        if chosen {
            paint_chosen(scene, rect);
        }
        return;
    }
    let m = scene.theme.metrics();
    scene.painter.rect_stroke(
        rect,
        scene.theme.corner(scene.scaled(m.radius_m)),
        Stroke::new(m.strong_stroke, scene.color(Role::Danger)),
        StrokeKind::Inside,
    );
}

/// Sign and first text of the problems at a box. The text goes into `footer`, the row the node
/// keeps for it, or else below the box.
pub(crate) fn paint_problems(
    scene: &Scene<'_>,
    text: &mut TextCache,
    rect: Rect,
    footer: Option<Rect>,
    problems: &[&ProblemRef],
) {
    let Some(first) = problems.first() else {
        return;
    };
    let m = scene.theme.metrics();
    let fonts = scene.theme.fonts();
    paint_badge(scene, text, rect, problems.len());
    if scene.detail == DetailLevel::BlocksOnly {
        return;
    }
    let mut line = scene.texts.render(&first.what);
    if problems.len() > 1 {
        let more = u64::try_from(problems.len() - 1).unwrap_or(u64::MAX);
        let rest = scene
            .texts
            .render(&Msg::new("graph_view.problem.more").with("count", Arg::Count(more)));
        line = scene.texts.join([line, rest]);
    }
    let font = scene.font(fonts.small, false, 0.0);
    if let Some(footer) = footer {
        let pad = scene.scaled(title_inset(m));
        let room = (footer.width() - pad - scene.scaled(m.gap_s)).max(1.0);
        let galley = text.galley(&scene.ctx, &line, &font, Some(room));
        let at = Pos2::new(footer.min.x + pad, footer.center().y);
        put(scene, galley, at, Align2::LEFT_CENTER, Role::Danger);
        return;
    }
    let galley = text.galley(&scene.ctx, &line, &font, Some(rect.width().max(1.0)));
    let below = scene.scaled(scene.cache.metrics().port_radius + m.gap_xs);
    let at = Pos2::new(rect.min.x, rect.max.y + below);
    let area = Rect::from_min_size(at, galley.size()).expand(m.hairline);
    scene
        .painter
        .rect_filled(area, 0.0, scene.color(Role::CanvasBg));
    put(scene, galley, at, Align2::LEFT_TOP, Role::Danger);
}
