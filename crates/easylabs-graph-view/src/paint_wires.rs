//! The wires: how they look by state, and the shapes or live values written at them.
//!
//! A wire with a problem is never shown by colour alone: it is drawn dashed, and its text
//! is framed in the danger colour.

use crate::scene::Scene;
use crate::text_cache::TextCache;
use crate::wire_path::{display_path, halfway};
use crate::{FlowDirection, shape_text};
use easylabs_graph_model::{
    DetailLevel, Focus, Gesture, HitTarget, PortAddr, WireEnd, WireGeometry, WireId,
};
use easylabs_ir::NodeId;
use easylabs_theme::Role;
use egui::{Align2, Color32, Pos2, Shape, Stroke, StrokeKind, Vec2};

/// How a wire looks.
#[derive(Debug, Clone, Copy)]
struct WireLook {
    color: Color32,
    width: f32,
    dashed: bool,
    /// The wire is in focus, under the pointer, or at a selected node or the node in focus.
    highlighted: bool,
    /// The wire itself is in focus or under the pointer.
    direct: bool,
    problem: bool,
    warning: bool,
}

fn look_of(scene: &Scene<'_>, id: &WireId, source: &NodeId) -> WireLook {
    let problem = match &id.0 {
        WireEnd::Input { node, input } => scene.annotations.is_some_and(|annotations| {
            !annotations
                .problems_of_port(&PortAddr::Input {
                    node: node.clone(),
                    input: input.clone(),
                })
                .is_empty()
        }),
        WireEnd::GraphOutput { .. } => false,
    };
    let warning = scene.settings.live_metrics
        && scene
            .decor
            .wire_metrics
            .get(id)
            .is_some_and(|metric| metric.warning);
    let direct = scene.state.focus == Focus::Wire(id.clone())
        || scene.hover.as_ref() == Some(&HitTarget::Wire(id.clone()));
    let highlighted =
        direct || scene.is_marked(source) || id.0.node().is_some_and(|node| scene.is_marked(node));
    let role = if problem {
        Role::WireInvalid
    } else if warning {
        Role::Warning
    } else if highlighted {
        Role::WireSelected
    } else {
        Role::Wire
    };
    let mut width = scene.line(scene.config.wire_width);
    if highlighted || warning {
        width += scene.theme.metrics().hairline / 2.0;
    }
    WireLook {
        color: scene.color(role),
        width,
        dashed: problem,
        highlighted,
        direct,
        problem,
        warning,
    }
}

/// A text to write at a wire once every wire is drawn.
pub(crate) struct WireLabel {
    at: Pos2,
    text: String,
    look: WireLook,
    stale: bool,
    /// The ends of the wire in the window.
    ends: (Pos2, Pos2),
    /// The wire runs back beside the nodes.
    in_a_lane: bool,
}

/// Draws a path with `stroke`, dashed if asked.
pub(crate) fn stroke_path(scene: &Scene<'_>, path: Vec<Pos2>, stroke: Stroke, dashed: bool) {
    if dashed {
        let dash = scene.scaled(scene.theme.metrics().gap_s).max(2.0);
        let gap = dash / 2.0;
        scene
            .painter
            .extend(Shape::dashed_line(&path, stroke, dash, gap));
    } else {
        scene.painter.add(Shape::line(path, stroke));
    }
}

/// Draws every wire in sight and returns the texts to write at them and how many wires
/// were drawn.
pub(crate) fn paint_wires(scene: &Scene<'_>) -> (Vec<WireLabel>, usize) {
    let mut labels = Vec::new();
    let mut drawn = 0;
    let radius = scene.scaled(scene.theme.metrics().radius_l);
    let metrics = scene.theme.metrics();
    // A wire being taken from its end is drawn by the overlay, following the pointer.
    let detached = match &scene.state.gesture {
        Gesture::WireDrag {
            detached: Some(end),
            ..
        } => Some(end),
        _ => None,
    };
    let mut wires = scene.cache.visible_wires(scene.visible);
    let in_a_lane = |id: &WireId| scene.cache.wire(id).is_some_and(|wire| wire.lane.is_some());
    if !scene.groups.boxes.is_empty() || wires.iter().any(in_a_lane) {
        // Wires from one source lie on each other in a lane and on their way into a collapsed
        // group: the one that is marked or has a problem goes on top.
        wires.sort_by_cached_key(|id| {
            let look = scene
                .cache
                .wire(id)
                .map(|wire| look_of(scene, id, &wire.source.node));
            look.map(|look| (look.problem || look.warning, look.highlighted, look.direct))
        });
    }
    for id in wires {
        if detached == Some(&id.0) {
            continue;
        }
        let Some(geometry) = scene.cache.wire(&id) else {
            continue;
        };
        let look = look_of(scene, &id, &geometry.source.node);
        let path = display_path(
            &scene.projection,
            scene.settings,
            (geometry.from, geometry.to),
            geometry.lane,
            radius,
        );
        if scene.shows_focus(&Focus::Wire(id.clone())) {
            let halo = Stroke::new(
                look.width + 2.0 * metrics.focus_width,
                scene.color(Role::FocusRing),
            );
            scene.painter.add(Shape::line(path.clone(), halo));
        }
        let stroke = Stroke::new(look.width, look.color);
        if let Some(label) = label_of(scene, &id, geometry, look, &path) {
            labels.push(label);
        }
        stroke_path(scene, path, stroke, look.dashed);
        drawn += 1;
    }
    (labels, drawn)
}

/// The text at a wire, if the settings and the zoom ask for one.
fn label_of(
    scene: &Scene<'_>,
    id: &WireId,
    geometry: &WireGeometry,
    look: WireLook,
    path: &[Pos2],
) -> Option<WireLabel> {
    let readable = scene.detail != DetailLevel::BlocksOnly;
    let metric = scene
        .settings
        .live_metrics
        .then(|| scene.decor.wire_metrics.get(id))
        .flatten();
    let (text, stale) = if let Some(metric) = metric {
        if !(readable || look.direct) {
            return None;
        }
        (metric.text.clone(), false)
    } else {
        let marked = readable && look.highlighted;
        let wanted = match scene.settings.shape_labels {
            crate::ShapeLabels::Never => false,
            crate::ShapeLabels::Pointed => look.direct || marked,
            crate::ShapeLabels::Always => {
                look.direct || marked || (readable && scene.config.shows_shape_labels(scene.zoom()))
            }
        };
        if !wanted {
            return None;
        }
        let annotations = scene.annotations?;
        let shape = annotations.shape_of(&geometry.source)?;
        let stale = !annotations.is_current(scene.doc);
        (shape_text(shape, scene.settings.notation), stale)
    };
    Some(WireLabel {
        at: halfway(path)?,
        text,
        look,
        stale,
        ends: (*path.first()?, *path.last()?),
        in_a_lane: geometry.lane.is_some(),
    })
}

/// Whether the text of `label` fits into `rect` on its wire without covering a node: along
/// the flow there must be room for it between the port markers; on a wire that runs back
/// beside the nodes there is, unless one of them stands there. A text at the wire in focus or
/// under the pointer is written anyway.
fn fits(scene: &Scene<'_>, rect: egui::Rect, label: &WireLabel) -> bool {
    let (from, to) = label.ends;
    let (length, room) = match scene.settings.flow {
        FlowDirection::LeftToRight => (rect.width(), to.x - from.x),
        FlowDirection::TopToBottom => (rect.height(), to.y - from.y),
    };
    if label.in_a_lane {
        let place = scene.projection.rect_to_canvas(rect);
        return length <= -room && scene.cache.nodes_in_rect(place).is_empty();
    }
    let markers =
        2.0 * scene.scaled(scene.cache.metrics().port_radius + scene.theme.metrics().gap_xs);
    length <= room - markers
}

/// Writes the texts at the wires, above everything else of the graph.
pub(crate) fn paint_labels(scene: &Scene<'_>, text: &mut TextCache, labels: Vec<WireLabel>) {
    let metrics = scene.theme.metrics();
    let fonts = scene.theme.fonts();
    let font = scene.font(
        fonts.small,
        true,
        fonts.small * scene.config.lod_shape_labels,
    );
    for label in labels {
        let galley = text.galley(&scene.ctx, &label.text, &font, None);
        let padding = Vec2::new(
            scene.scaled(metrics.gap_s).max(metrics.gap_xs),
            scene.scaled(metrics.gap_xs / 2.0).max(1.0),
        );
        let rect = Align2::CENTER_CENTER
            .anchor_size(label.at, galley.size())
            .expand2(padding);
        if !label.look.direct && !fits(scene, rect, &label) {
            continue;
        }
        let (border, color) = if label.look.problem {
            (Role::Danger, Role::Danger)
        } else if label.look.warning {
            (Role::Warning, Role::Warning)
        } else if label.look.highlighted {
            (Role::WireSelected, Role::WireSelected)
        } else if label.stale {
            // Readable like any shape; the dashed edge and the note on the canvas say that it
            // belongs to an older state, without hanging on a colour.
            (Role::BorderStrong, Role::TextMuted)
        } else {
            (Role::BorderStrong, Role::TextMuted)
        };
        let width = if label.look.problem || label.look.warning {
            metrics.stroke
        } else {
            metrics.hairline
        };
        let edge = Stroke::new(width, scene.color(border));
        let stale =
            label.stale && !label.look.problem && !label.look.warning && !label.look.highlighted;
        scene.painter.rect(
            rect,
            scene.theme.corner(rect.height() / 2.0),
            scene.color(Role::CanvasBg),
            if stale { Stroke::NONE } else { edge },
            StrokeKind::Inside,
        );
        if stale {
            let corners = [
                rect.left_top(),
                rect.right_top(),
                rect.right_bottom(),
                rect.left_bottom(),
                rect.left_top(),
            ];
            stroke_path(scene, corners.to_vec(), edge, true);
        }
        let at = Align2::CENTER_CENTER
            .anchor_size(rect.center(), galley.size())
            .min;
        scene.painter.galley(at, galley, scene.color(color));
    }
}
