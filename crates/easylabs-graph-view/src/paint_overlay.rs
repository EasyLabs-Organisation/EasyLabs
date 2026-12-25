//! What is drawn below and above the graph: the grid, the selection frame, a wire being
//! drawn with the verdict at its end, the choice of connecting by keyboard, the focus
//! rings and the note on stale shapes.
//!
//! A refused drop is never shown by colour alone: the ring at the end is drawn dashed and
//! the reason stands below the node.

use crate::GridStyle;
use crate::groups::problems_in;
use crate::paint_nodes::{paint_badge, problems_at};
use crate::paint_ports::ring_around;
use crate::paint_wires::stroke_path;
use crate::scene::Scene;
use crate::text_cache::TextCache;
use crate::wire_path::display_path;
use easylabs_egui_kit::focus::paint_ring;
use easylabs_graph_model::{
    Arg, CanvasPoint, CanvasRect, ConnectPreview, ConnectRefusal, Focus, Gesture, Msg, PortAddr,
    WireEnd,
};
use easylabs_theme::Role;
use egui::{Align2, Color32, Pos2, Rect, Shape, Stroke, StrokeKind, Vec2};

/// The end a dragged wire is over and whether it may end there.
pub(crate) type DropVerdict = (WireEnd, Result<ConnectPreview, ConnectRefusal>);

/// The most grid marks drawn along one side; the grid gets coarser beyond.
const MAX_MARKS: f32 = 400.0;

/// The background of the canvas and its grid.
pub(crate) fn paint_background(scene: &Scene<'_>) {
    scene
        .painter
        .rect_filled(scene.rect, 0.0, scene.color(Role::CanvasBg));
    if scene.settings.grid == GridStyle::Off {
        return;
    }
    let m = scene.theme.metrics();
    let mut step = scene.scaled(scene.config.grid_step);
    if !(step.is_finite() && step > 0.0) {
        return;
    }
    let longest = scene.rect.width().max(scene.rect.height());
    while step < m.gap_m || longest / step > MAX_MARKS {
        step *= 2.0;
    }
    let origin = scene.projection.to_display(CanvasPoint::new(0.0, 0.0));
    let marks = |from: f32, to: f32, zero: f32| {
        let first = ((from - zero) / step).ceil() as i64;
        let last = ((to - zero) / step).floor() as i64;
        (first..=last).map(move |index| (index, zero + index as f32 * step))
    };
    let rect = scene.rect;
    let minor = scene.color(Role::CanvasGrid);
    match scene.settings.grid {
        GridStyle::Dots => {
            let size = Vec2::splat(m.hairline * 2.0);
            for (_, x) in marks(rect.min.x, rect.max.x, origin.x) {
                for (_, y) in marks(rect.min.y, rect.max.y, origin.y) {
                    let dot = Rect::from_center_size(Pos2::new(x, y), size);
                    scene.painter.rect_filled(dot, m.hairline, minor);
                }
            }
        }
        GridStyle::Lines => {
            let major = scene.color(Role::Border);
            let stroke = |index: i64| {
                let color = if index % 5 == 0 { major } else { minor };
                Stroke::new(m.hairline, color)
            };
            for (index, x) in marks(rect.min.x, rect.max.x, origin.x) {
                let line = [Pos2::new(x, rect.min.y), Pos2::new(x, rect.max.y)];
                scene.painter.line_segment(line, stroke(index));
            }
            for (index, y) in marks(rect.min.y, rect.max.y, origin.y) {
                let line = [Pos2::new(rect.min.x, y), Pos2::new(rect.max.x, y)];
                scene.painter.line_segment(line, stroke(index));
            }
        }
        GridStyle::Off => {}
    }
}

/// The selection frame while it is drawn.
pub(crate) fn paint_box_select(scene: &Scene<'_>) {
    let Gesture::BoxSelect { start, current, .. } = &scene.state.gesture else {
        return;
    };
    let m = scene.theme.metrics();
    let frame = scene
        .projection
        .rect_to_display(CanvasRect::from_corners(*start, *current));
    scene.painter.rect(
        frame,
        0.0,
        scene.color(Role::SelectionBg).gamma_multiply(0.5),
        Stroke::new(m.stroke, scene.color(Role::Accent)),
        StrokeKind::Inside,
    );
}

/// Where an end of a wire is on the canvas.
fn end_position(scene: &Scene<'_>, end: &WireEnd) -> Option<CanvasPoint> {
    match end {
        WireEnd::Input { node, input } => scene.cache.port_position(&PortAddr::Input {
            node: node.clone(),
            input: input.clone(),
        }),
        WireEnd::GraphOutput { position } => scene.cache.slot_position(*position),
    }
}

/// The box an end of a wire belongs to: its node or the model output, as drawn.
fn box_of_end(scene: &Scene<'_>, end: &WireEnd) -> Option<Rect> {
    match end {
        WireEnd::Input { node, .. } => node_place(scene, node),
        WireEnd::GraphOutput { .. } => {
            let output = scene.cache.output_node()?;
            Some(scene.projection.rect_to_display(output.rect))
        }
    }
}

/// A ring around a port marker at `at`, dashed if asked.
fn port_ring(scene: &Scene<'_>, at: Pos2, color: Color32, dashed: bool) {
    let m = scene.theme.metrics();
    let (radius, width) = ring_around(scene, m.strong_stroke, m.focus_gap);
    let stroke = Stroke::new(width, color);
    if dashed {
        let points: Vec<Pos2> = (0..=24)
            .map(|step| {
                let angle = step as f32 / 24.0 * std::f32::consts::TAU;
                at + radius * Vec2::angled(angle)
            })
            .collect();
        let dash = (radius * std::f32::consts::TAU / 12.0).max(1.0);
        scene
            .painter
            .extend(Shape::dashed_line(&points, stroke, dash / 2.0, dash / 2.0));
    } else {
        scene.painter.circle_stroke(at, radius, stroke);
    }
}

/// A short text in a pill with its left upper corner at `wished`. At the edge of the canvas
/// it moves back into sight.
fn hint(scene: &Scene<'_>, text: &mut TextCache, words: &str, wished: Pos2, role: Role) {
    let m = scene.theme.metrics();
    let font = egui::FontId::proportional(scene.theme.fonts().small);
    let galley = text.galley(&scene.ctx, words, &font, None);
    let size = galley.size() + 2.0 * Vec2::new(m.gap_s, m.gap_xs);
    let room = scene.rect.shrink(m.gap_xs);
    let rect = Rect::from_min_size(wished.min(room.max - size).max(room.min), size);
    scene.painter.rect(
        rect,
        scene.theme.corner(m.radius_s),
        scene.color(Role::RaisedBg),
        Stroke::new(m.hairline, scene.color(role)),
        StrokeKind::Inside,
    );
    let place = Align2::CENTER_CENTER.anchor_size(rect.center(), galley.size());
    scene
        .painter
        .galley(place.min, galley, scene.color(Role::Text));
}

/// The wire being drawn from an output, and at its end the verdict of the model.
pub(crate) fn paint_dragged_wire(
    scene: &Scene<'_>,
    text: &mut TextCache,
    verdict: Option<&DropVerdict>,
) {
    let Gesture::WireDrag { from, current, .. } = &scene.state.gesture else {
        return;
    };
    let start = PortAddr::Output {
        node: from.node.clone(),
        port: from.port.clone(),
    };
    let Some(start) = scene.cache.port_position(&start) else {
        return;
    };
    let target = verdict.and_then(|(end, found)| Some((end_position(scene, end)?, end, found)));
    let end = target.map_or(*current, |(at, _, _)| at);
    // Over an end it runs as it will once it is let go.
    let lane = target.and_then(|(at, end, _)| scene.cache.lane_of((from, start), (end, at)));
    let radius = scene.scaled(scene.theme.metrics().radius_l);
    let path = display_path(
        &scene.projection,
        scene.settings,
        (start, end),
        lane,
        radius,
    );
    let width = scene.line(scene.config.wire_width);
    let refused = matches!(target, Some((_, _, Err(_))));
    let color = scene.color(if refused {
        Role::WireInvalid
    } else {
        Role::WireSelected
    });
    stroke_path(scene, path, Stroke::new(width, color), refused);
    let Some((at, end, found)) = target else {
        return;
    };
    let at = scene.projection.to_display(at);
    let (words, role) = match found {
        Ok(ConnectPreview {
            replaces: Some(source),
            ..
        }) => {
            let source = Arg::Text(format!("{}.{}", source.node, source.port));
            let message = Msg::new("graph_view.drop.replaces").with("source", source);
            (scene.texts.render(&message), Role::Warning)
        }
        Ok(_) => (scene.texts.text("graph_view.drop.connect"), Role::Success),
        Err(refusal) => (scene.texts.render(&refusal.message()), Role::Danger),
    };
    port_ring(scene, at, scene.color(role), refused);
    let reach = scene.scaled(scene.cache.metrics().port_hit_radius);
    let marker = Rect::from_center_size(at, Vec2::splat(2.0 * reach));
    // Below the box the wire goes to, the words cover no name of a port.
    let above = box_of_end(scene, end).unwrap_or(marker);
    let below = above.left_bottom() + Vec2::new(0.0, scene.theme.metrics().gap_s);
    hint(scene, text, &words, below, role);
}

/// The end chosen while connecting by keyboard, with a dashed wire to it.
pub(crate) fn paint_connect_preview(scene: &Scene<'_>) {
    let Some(session) = &scene.state.connect else {
        return;
    };
    let Some(candidate) = session.current() else {
        return;
    };
    let start = PortAddr::Output {
        node: session.from.node.clone(),
        port: session.from.port.clone(),
    };
    let (Some(start), Some(end)) = (
        scene.cache.port_position(&start),
        end_position(scene, &candidate.to),
    ) else {
        return;
    };
    let lane = scene
        .cache
        .lane_of((&session.from, start), (&candidate.to, end));
    let radius = scene.scaled(scene.theme.metrics().radius_l);
    let path = display_path(
        &scene.projection,
        scene.settings,
        (start, end),
        lane,
        radius,
    );
    let stroke = Stroke::new(
        scene.line(scene.config.wire_width),
        scene.color(Role::Accent),
    );
    stroke_path(scene, path, stroke, true);
    port_ring(
        scene,
        scene.projection.to_display(end),
        scene.color(Role::Accent),
        false,
    );
}

/// The rectangle a node is drawn in, or the box of the collapsed group that hides it.
fn node_place(scene: &Scene<'_>, node: &easylabs_ir::NodeId) -> Option<Rect> {
    if let Some(group_box) = scene.groups.box_of(node) {
        return Some(group_box.rect);
    }
    let shape = scene.cache.node(node)?;
    Some(scene.projection.rect_to_display(shape.rect))
}

/// Draws the number of problems at the box `rect`, in which `node` is drawn, once more: above
/// the focus ring, which runs through its place.
fn badge_above(scene: &Scene<'_>, text: &mut TextCache, node: &easylabs_ir::NodeId, rect: Rect) {
    let problems = match scene.groups.box_of(node) {
        Some(group_box) => problems_in(scene, group_box).len(),
        None => problems_at(scene, node).len(),
    };
    if problems > 0 {
        paint_badge(scene, text, rect, problems);
    }
}

/// The focus ring, while the canvas holds the keyboard focus and the person uses the keyboard. A
/// wire draws its own.
pub(crate) fn paint_focus(scene: &Scene<'_>, text: &mut TextCache) {
    if !scene.ring {
        return;
    }
    let m = scene.theme.metrics();
    let ring = |at: Pos2| {
        let (radius, width) = ring_around(scene, m.focus_width, m.focus_gap);
        let stroke = Stroke::new(width, scene.color(Role::FocusRing));
        scene.painter.circle_stroke(at, radius, stroke);
    };
    match &scene.state.focus {
        Focus::None => {
            let inset = m.focus_width + m.focus_gap + m.hairline;
            paint_ring(&scene.painter, &scene.theme, scene.rect.shrink(inset));
        }
        Focus::Node(node) => {
            if let Some(rect) = node_place(scene, node) {
                let outline = m.hairline + m.strong_stroke;
                paint_ring(&scene.painter, &scene.theme, rect.expand(outline));
                badge_above(scene, text, node, rect);
            }
        }
        Focus::Port(port) => {
            if let Some(group_box) = scene.groups.box_of(port.node()) {
                paint_ring(&scene.painter, &scene.theme, group_box.rect);
                badge_above(scene, text, port.node(), group_box.rect);
            } else if let Some(at) = scene.cache.port_position(port) {
                ring(scene.projection.to_display(at));
            }
        }
        Focus::OutputSlot(position) => {
            if let Some(at) = scene.cache.slot_position(*position) {
                ring(scene.projection.to_display(at));
            }
        }
        Focus::Wire(_) => {}
    }
}

/// A note in the upper left corner while the shapes and problems are from an older graph.
pub(crate) fn paint_stale_note(scene: &Scene<'_>, text: &mut TextCache) {
    let Some(annotations) = scene.annotations else {
        return;
    };
    if annotations.is_current(scene.doc) {
        return;
    }
    let words = scene.texts.render(&Msg::new("graph.annotations.stale"));
    let corner = scene.rect.min + Vec2::splat(scene.theme.metrics().gap_s);
    hint(scene, text, &words, corner, Role::Info);
}
