//! The ports of a node with their names, and the fixed node "Model output" with its places.
//!
//! A port is never told apart by colour alone: an input from the data is a square, a wired
//! port a filled circle, an open one an empty circle, and a port with a problem has a ring.

use crate::paint_nodes::{
    paint_box, paint_title, paint_title_alone, put, title_inset, title_right,
};
use crate::scene::Scene;
use crate::text_cache::TextCache;
use crate::{CanvasTexts, FlowDirection};
use easylabs_graph_model::{
    Annotations, Arg, BlockPorts, DetailLevel, Focus, HitTarget, Msg, NodeGeometry, OutputGeometry,
    PortAddr,
};
use easylabs_ir::{Node, NodeId};
use easylabs_theme::Role;
use egui::{Align2, Pos2, Rect, Stroke, StrokeKind, Vec2};

/// The name written next to an input.
pub(crate) fn input_label(texts: &CanvasTexts, name: &str, from_batch: bool) -> String {
    if from_batch {
        texts.render(
            &Msg::new("graph_view.port.from_data").with("field", Arg::Text(name.to_owned())),
        )
    } else {
        name.to_owned()
    }
}

/// A port marker: a square for an input from the data, a filled circle when wired, an
/// empty one when open; a ring in the danger colour at a problem.
fn paint_marker(
    scene: &Scene<'_>,
    at: Pos2,
    batch: bool,
    wired: bool,
    problem: bool,
    hovered: bool,
) {
    let m = scene.theme.metrics();
    let mut radius = scene
        .scaled(scene.cache.metrics().port_radius)
        .max(m.hairline * 2.0);
    if hovered {
        radius *= 1.25;
    }
    let edge = Stroke::new(scene.line(m.stroke), scene.color(Role::NodeBg));
    if batch {
        let square = Rect::from_center_size(at, Vec2::splat(2.0 * radius));
        scene.painter.rect(
            square,
            0.0,
            scene.color(Role::PortBatch),
            edge,
            StrokeKind::Outside,
        );
    } else if wired {
        scene
            .painter
            .circle(at, radius, scene.color(Role::PortWired), edge);
    } else {
        let open = Stroke::new(scene.line(m.stroke), scene.color(Role::PortOpen));
        scene
            .painter
            .circle(at, radius, scene.color(Role::CanvasBg), open);
    }
    if problem {
        let (ring, width) = ring_around(scene, m.strong_stroke, m.strong_stroke / 2.0);
        let ring = ring.max(radius + width / 2.0);
        scene
            .painter
            .circle_stroke(at, ring, Stroke::new(width, scene.color(Role::Danger)));
    }
}

/// How far from the middle of its marker the name of a port begins. From left to right the
/// names stand in line with the title of their node.
fn name_distance(scene: &Scene<'_>) -> f32 {
    let m = scene.theme.metrics();
    let beside = scene.cache.metrics().port_radius + m.gap_xs;
    scene.scaled(match scene.settings.flow {
        FlowDirection::LeftToRight => beside.max(title_inset(m)),
        FlowDirection::TopToBottom => beside,
    })
}

/// The radius and the width of a ring around the marker of a port: `width` wide and `gap` away
/// from the marker. Where the ring would cover the name of the port, it comes closer to the
/// marker, and where that is not enough, it gets thinner.
pub(crate) fn ring_around(scene: &Scene<'_>, width: f32, gap: f32) -> (f32, f32) {
    let marker = scene.scaled(scene.cache.metrics().port_radius);
    if scene.detail != DetailLevel::Full {
        return (marker + gap + width / 2.0, width);
    }
    let hairline = scene.theme.metrics().hairline;
    let room = name_distance(scene) - hairline - marker;
    let width = width.min(room.max(hairline));
    let gap = gap.min(room - width).max(0.0);
    (marker + gap + width / 2.0, width)
}

/// Where the name of a port goes: inside the node, beside or below the marker.
fn label_place(scene: &Scene<'_>, at: Pos2, input: bool) -> (Pos2, Align2) {
    let gap = name_distance(scene);
    match (scene.settings.flow, input) {
        (FlowDirection::LeftToRight, true) => (at + Vec2::new(gap, 0.0), Align2::LEFT_CENTER),
        (FlowDirection::LeftToRight, false) => (at - Vec2::new(gap, 0.0), Align2::RIGHT_CENTER),
        (FlowDirection::TopToBottom, true) => (at + Vec2::new(0.0, gap), Align2::CENTER_TOP),
        (FlowDirection::TopToBottom, false) => (at - Vec2::new(0.0, gap), Align2::CENTER_BOTTOM),
    }
}

/// How wide the names of the ports in one row may be, given the widths they want. From left
/// to right an input and an output share the width of the node; from top to bottom every
/// port has its own row.
fn label_rooms(scene: &Scene<'_>, rect: Rect, input: f32, output: f32) -> (f32, f32) {
    let m = scene.theme.metrics();
    match scene.settings.flow {
        FlowDirection::TopToBottom => {
            let room = scene
                .scaled(scene.cache.metrics().row_height - m.gap_s)
                .max(1.0);
            (room, room)
        }
        FlowDirection::LeftToRight => {
            let sides = 2.0 * name_distance(scene);
            let total = (rect.width() - sides - scene.scaled(m.gap_s)).max(1.0);
            if input + output <= total {
                (total, total)
            } else {
                let output = output.min(total / 2.0);
                ((total - output).max(1.0), output.max(1.0))
            }
        }
    }
}

/// Whether a node shows the names of its ports. One input and one output are told apart by
/// their sides, so their names wait until someone points at the node, works on it, draws a
/// wire that could end there, or has to know which of them has a problem.
fn shows_names(scene: &Scene<'_>, node: &NodeId, shape: &NodeGeometry) -> bool {
    let several = shape.inputs.len() > 1 || shape.outputs.len() > 1;
    let problem = |annotations: &Annotations| {
        let mut ports = annotations.port_problems.keys();
        ports.any(|port| port.node() == node)
    };
    several
        || scene.points_at(node)
        || scene.is_marked(node)
        || scene.is_connecting()
        || scene.annotations.is_some_and(problem)
}

/// The ports of a node, with their names where they help ([`shows_names`]). The node is as wide
/// as the names need, shown or not, so that nothing moves when they come.
pub(crate) fn paint_ports(
    scene: &Scene<'_>,
    text: &mut TextCache,
    node: &Node,
    shape: &NodeGeometry,
    ports: &BlockPorts,
) {
    let names = scene.detail == DetailLevel::Full && shows_names(scene, &node.id, shape);
    let font = scene.font(scene.theme.fonts().small, false, 0.0);
    let rect = scene.projection.rect_to_display(shape.rect);
    let problem_at = |port: &PortAddr| {
        scene
            .annotations
            .is_some_and(|annotations| !annotations.problems_of_port(port).is_empty())
    };
    // The outputs that are read, from the wires the cache knows at this node: no search
    // through the whole graph for every node drawn.
    let read: Vec<&str> = scene
        .cache
        .wires_at(&node.id)
        .iter()
        .filter_map(|wire| scene.cache.wire(wire))
        .filter(|wire| wire.source.node == node.id)
        .map(|wire| wire.source.port.as_str())
        .collect();
    for row in 0..shape.inputs.len().max(shape.outputs.len()) {
        let input = shape.inputs.get(row).map(|(name, at)| {
            let batch = ports.input(name).is_some_and(|input| input.from_batch);
            let port = PortAddr::Input {
                node: node.id.clone(),
                input: name.clone(),
            };
            let at = scene.projection.to_display(*at);
            let hovered = scene.hover.as_ref() == Some(&HitTarget::InputPort(port.clone()));
            let wired = node.inputs.contains_key(name);
            paint_marker(scene, at, batch, wired, problem_at(&port), hovered);
            (input_label(scene.texts, name, batch), at)
        });
        let output = shape.outputs.get(row).map(|(name, at)| {
            let port = PortAddr::Output {
                node: node.id.clone(),
                port: name.clone(),
            };
            let at = scene.projection.to_display(*at);
            let hovered = scene.hover.as_ref() == Some(&HitTarget::OutputPort(port.clone()));
            paint_marker(
                scene,
                at,
                false,
                read.contains(&name.as_str()),
                problem_at(&port),
                hovered,
            );
            (name.clone(), at)
        });
        if !names {
            continue;
        }
        let mut want = |label: Option<&(String, Pos2)>| {
            label.map_or(0.0, |(label, _)| text.width(&scene.ctx, label, &font))
        };
        let (input_width, output_width) = (want(input.as_ref()), want(output.as_ref()));
        let (input_room, output_room) = label_rooms(scene, rect, input_width, output_width);
        let named = [
            input.map(|(label, at)| (label, at, input_room, true)),
            output.map(|(label, at)| (label, at, output_room, false)),
        ];
        for (label, at, room, is_input) in named.into_iter().flatten() {
            let galley = text.galley(&scene.ctx, &label, &font, Some(room));
            let (place, align) = label_place(scene, at, is_input);
            put(scene, galley, place, align, Role::TextMuted);
        }
    }
}

/// Whether the places of the model output are numbered. A single output needs no number until
/// someone works on it or draws a wire that could end there.
fn shows_numbers(scene: &Scene<'_>) -> bool {
    let pointed = matches!(
        scene.hover,
        Some(HitTarget::OutputNode | HitTarget::OutputSlot(_))
    );
    scene.doc.graph().outputs.len() > 1
        || pointed
        || matches!(scene.state.focus, Focus::OutputSlot(_))
        || scene.is_connecting()
}

/// The fixed node "Model output" with its places.
pub(crate) fn paint_output_node(scene: &Scene<'_>, text: &mut TextCache, output: &OutputGeometry) {
    let rect = scene.projection.rect_to_display(output.rect);
    let left_to_right = scene.settings.flow == FlowDirection::LeftToRight;
    let blocks_only = scene.detail == DetailLevel::BlocksOnly;
    let header =
        (left_to_right && !blocks_only).then(|| scene.projection.rect_to_display(output.header));
    paint_box(scene, rect, header, false);
    let title = scene.texts.text("graph_view.output_node.title");
    if blocks_only {
        paint_title_alone(scene, text, rect, &title);
        return;
    }
    let row_y = header.map_or(rect.center().y, |header| header.center().y);
    paint_title(scene, text, rect, row_y, &title, title_right(scene, rect));
    let wired = scene.doc.graph().outputs.len();
    let font = scene.font(scene.theme.fonts().small, false, 0.0);
    let numbers = scene.detail == DetailLevel::Full && shows_numbers(scene);
    for (position, at) in output.slots.iter().enumerate() {
        let at = scene.projection.to_display(*at);
        let hovered = scene.hover.as_ref() == Some(&HitTarget::OutputSlot(position));
        paint_marker(scene, at, false, position < wired, false, hovered);
        if numbers {
            let label = if position < wired {
                (position + 1).to_string()
            } else {
                scene.texts.text("graph_view.slot.free")
            };
            let galley = text.galley(&scene.ctx, &label, &font, None);
            let (place, align) = label_place(scene, at, true);
            put(scene, galley, place, align, Role::TextMuted);
        }
    }
}
