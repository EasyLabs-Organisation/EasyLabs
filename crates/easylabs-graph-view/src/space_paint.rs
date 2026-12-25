//! Drawing one frame of the view in space with egui's painter: the ground with the
//! direction of the flow, then boxes, wires and hull edges from back to front, then the
//! titles and the focus.
//!
//! Colours come only from the theme: a box takes the diagram colour of the category of its
//! block on its top and that colour mixed with the ground of the canvas on its sides, so the
//! faces stay apart in every theme. A box of unknown size takes the colour of a node body
//! (and is flat, which the legend says). The chosen box carries an outline, its title and a
//! ring; selection never shows by colour alone.
//!
//! Titles never cover each other: they are placed one by one, the chosen box first, then
//! from the front to the back; a box title that would cover one already placed is left
//! out, a hull title moves up until it is free.

use crate::CanvasDecor;
use crate::texts::CanvasTexts;
use easylabs_egui_kit::{KitTheme, focus};
use easylabs_graph_model::ScreenPoint;
use easylabs_graph_model::space::{
    DrawnBox, FOOTPRINT, FaceSide, SpaceFrame, SpaceItem, SpaceLayout, SpaceSize, Vec3,
};
use easylabs_theme::Role;
use egui::epaint::Galley;
use egui::{Align2, FontId, Painter, Pos2, Rect, Shape, Stroke, StrokeKind, Vec2};
use std::sync::Arc;

/// The most characters of a title on a box or hull; longer titles end in "…".
const TITLE_CHARS: usize = 28;
/// How often a hull title moves up to find a free place before it is left out.
const HULL_TITLE_TRIES: usize = 8;

/// What the painting left for the accessibility tree.
pub(crate) struct Painted {
    /// Where the boxes are drawn.
    pub(crate) scene: Rect,
    /// Where the title of each drawn hull stands, by index in the layout's groups.
    pub(crate) hull_titles: Vec<(usize, Rect)>,
}

/// A title laid out and given its place.
struct Placed {
    rect: Rect,
    galley: Arc<Galley>,
    role: Role,
}

/// Draws `frame` of `layout` into `scene`, with the ring of the keyboard focus around all of it
/// if `ring` is set.
#[allow(clippy::too_many_arguments)]
pub(crate) fn paint(
    painter: &Painter,
    theme: &KitTheme,
    layout: &SpaceLayout,
    frame: &SpaceFrame,
    texts: &CanvasTexts,
    decor: &CanvasDecor,
    scene: Rect,
    ring: bool,
) -> Painted {
    let metrics = theme.metrics();
    painter.rect_filled(scene, 0.0, theme.color(Role::CanvasBg));
    let flow = ground(painter, theme, layout, frame);
    let footprint = frame.projection.scale() * FOOTPRINT;
    // Edges of boxes only a few points wide would hide their colour, and wires between
    // them would cover the boxes; only the wires of the chosen box stay then.
    let edges = footprint >= metrics.gap_s;
    let mut chosen = None;
    for item in &frame.items {
        match item {
            SpaceItem::HullEdge { from, to, .. } => {
                painter.extend(Shape::dashed_line(
                    &[pos(*from), pos(*to)],
                    Stroke::new(metrics.stroke, theme.color(Role::BorderStrong)),
                    metrics.gap_s,
                    metrics.gap_xs,
                ));
            }
            SpaceItem::Wire {
                from, to, current, ..
            } if edges || *current => {
                let (role, width) = if *current {
                    (Role::WireSelected, metrics.strong_stroke)
                } else {
                    (Role::Wire, metrics.stroke)
                };
                wire(
                    painter,
                    pos(*from),
                    pos(*to),
                    Stroke::new(width, theme.color(role)),
                    metrics.gap_s,
                );
            }
            SpaceItem::Box(drawn) => {
                paint_box(painter, theme, layout, decor, drawn, edges);
                if drawn.current {
                    chosen = drawn.bounds().map(|bounds| {
                        Rect::from_min_max(
                            Pos2::new(bounds.min.x, bounds.min.y),
                            Pos2::new(bounds.max.x, bounds.max.y),
                        )
                    });
                }
            }
            SpaceItem::Wire { .. } => {}
        }
    }

    let mut placed: Vec<Placed> = Vec::new();
    let free = |placed: &[Placed], rect: Rect| {
        scene.contains_rect(rect) && !placed.iter().any(|other| other.rect.intersects(rect))
    };
    // The name of the flow at the end of its arrow, else below its middle.
    if let Some((start, end)) = flow {
        let galley = layout_title(
            painter,
            theme,
            &texts.text("graph_view.space.flow"),
            Role::TextMuted,
        );
        let gap = metrics.gap_s;
        let at_end = if end.x >= start.x {
            Align2::LEFT_CENTER.anchor_size(end + Vec2::new(gap, 0.0), title_size(theme, &galley))
        } else {
            Align2::RIGHT_CENTER.anchor_size(end - Vec2::new(gap, 0.0), title_size(theme, &galley))
        };
        let below = Align2::CENTER_TOP.anchor_size(
            start + (end - start) * 0.5 + Vec2::new(0.0, metrics.gap_xs),
            title_size(theme, &galley),
        );
        if let Some(rect) = [at_end, below]
            .into_iter()
            .find(|rect| free(&placed, *rect))
        {
            placed.push(Placed {
                rect,
                galley,
                role: Role::TextMuted,
            });
        }
    }
    // Box titles: the chosen box first, then from the front to the back.
    let titles_fit = footprint >= theme.fonts().small * 4.0;
    let mut candidates: Vec<&DrawnBox> = frame
        .boxes()
        .filter(|drawn| drawn.labeled && (titles_fit || drawn.current))
        .collect();
    candidates.reverse();
    candidates.sort_by_key(|drawn| !drawn.current);
    for drawn in candidates {
        let role = if drawn.current {
            Role::Text
        } else {
            Role::TextMuted
        };
        let galley = layout_title(painter, theme, &layout.nodes[drawn.node].title, role);
        // The title of the chosen block stands above the ring around the whole block, which
        // would run through a title just above the top face.
        let foot = match chosen {
            Some(block) if drawn.current => Pos2::new(
                pos(drawn.label_at).x,
                block.top() - 2.0 * metrics.focus_gap - metrics.focus_width - metrics.gap_xs,
            ),
            _ => pos(drawn.label_at) - Vec2::new(0.0, metrics.gap_xs),
        };
        let rect = Align2::CENTER_BOTTOM.anchor_size(foot, title_size(theme, &galley));
        if drawn.current || free(&placed, rect) {
            placed.push(Placed { rect, galley, role });
        }
    }
    // Hull titles move up until they are free.
    let mut hull_titles = Vec::new();
    for (group, at) in &frame.hull_labels {
        let galley = layout_title(
            painter,
            theme,
            &layout.groups[*group].title,
            Role::TextMuted,
        );
        let size = title_size(theme, &galley);
        let mut rect =
            Align2::CENTER_BOTTOM.anchor_size(pos(*at) - Vec2::new(0.0, metrics.gap_xs), size);
        let mut tries = 0;
        while !free(&placed, rect) && tries < HULL_TITLE_TRIES {
            rect = rect.translate(Vec2::new(0.0, -(size.y + metrics.gap_xs)));
            tries += 1;
        }
        if free(&placed, rect) {
            hull_titles.push((*group, rect));
            placed.push(Placed {
                rect,
                galley,
                role: Role::TextMuted,
            });
        }
    }
    for title in placed {
        draw_title(painter, theme, title);
    }
    if let Some(block) = chosen {
        focus::paint_ring(painter, theme, block.expand(metrics.focus_gap));
    }
    if ring {
        // The ring lies around what it is given; all of it has to be inside the view.
        let inset = metrics.focus_width + metrics.focus_gap + metrics.hairline;
        focus::paint_ring(painter, theme, scene.shrink(inset));
    }
    Painted { scene, hull_titles }
}

/// The ground under the boxes and an arrow along its front edge in the direction of the
/// flow: the order of the flow does not rest on depth alone. Returns where the arrow
/// starts and ends, if it is drawn.
fn ground(
    painter: &Painter,
    theme: &KitTheme,
    layout: &SpaceLayout,
    frame: &SpaceFrame,
) -> Option<(Pos2, Pos2)> {
    let first = layout.nodes.iter().map(|n| n.ground.x).reduce(f32::min)?;
    let last = layout.nodes.iter().map(|n| n.ground.x).reduce(f32::max)?;
    let low_z = layout
        .nodes
        .iter()
        .map(|n| n.ground.z)
        .fold(f32::MAX, f32::min);
    let high_z = layout
        .nodes
        .iter()
        .map(|n| n.ground.z)
        .fold(f32::MIN, f32::max);
    let margin = FOOTPRINT;
    let (x0, x1) = (first - margin, last + margin);
    let (z0, z1) = (low_z - margin, high_z + margin);
    let projection = &frame.projection;
    let corners = [
        Vec3::new(x0, 0.0, z0),
        Vec3::new(x1, 0.0, z0),
        Vec3::new(x1, 0.0, z1),
        Vec3::new(x0, 0.0, z1),
    ]
    .map(|corner| pos(projection.project(corner).0));
    let metrics = theme.metrics();
    let grid = theme.color(Role::CanvasGrid);
    painter.add(Shape::closed_line(
        corners.to_vec(),
        Stroke::new(metrics.hairline, grid),
    ));
    // The edge nearer the viewer carries the arrow.
    let front = if projection.toward_viewer().z >= 0.0 {
        z1
    } else {
        z0
    };
    let start = pos(projection.project(Vec3::new(x0, 0.0, front)).0);
    let end = pos(projection.project(Vec3::new(x1, 0.0, front)).0);
    if start.distance(end) <= metrics.gap_xl {
        return None;
    }
    let muted = theme.color(Role::TextMuted);
    wire(
        painter,
        start,
        end,
        Stroke::new(metrics.stroke, muted),
        metrics.gap_s,
    );
    Some((start, end))
}

/// One box: its faces toward the viewer, with an outline when it is selected.
fn paint_box(
    painter: &Painter,
    theme: &KitTheme,
    layout: &SpaceLayout,
    decor: &CanvasDecor,
    drawn: &DrawnBox,
    edges: bool,
) {
    let node = &layout.nodes[drawn.node];
    let metrics = theme.metrics();
    let ground = theme.color(Role::CanvasBg);
    let base = match node.size {
        SpaceSize::Known { .. } => {
            let series = theme.plot_series();
            let category = decor.looks.get(&node.block).map_or(0, |look| look.category);
            series
                .get(category % series.len().max(1))
                .copied()
                .unwrap_or_else(|| theme.color(Role::NodeBg))
        }
        // Without edges a box in the colour of a node body would vanish on the canvas.
        SpaceSize::Unchecked | SpaceSize::NoShape if edges => theme.color(Role::NodeBg),
        SpaceSize::Unchecked | SpaceSize::NoShape => theme.color(Role::NodeBorder),
    };
    let edge = if edges {
        Stroke::new(metrics.hairline, theme.color(Role::NodeBorder))
    } else {
        Stroke::NONE
    };
    for face in &drawn.faces {
        let fill = match face.side {
            FaceSide::Top => base,
            FaceSide::FlowOut | FaceSide::FlowIn => base.lerp_to_gamma(ground, 0.3),
            FaceSide::SidePlus | FaceSide::SideMinus => base.lerp_to_gamma(ground, 0.5),
            FaceSide::Bottom => base.lerp_to_gamma(ground, 0.6),
        };
        let points: Vec<Pos2> = face.corners.iter().map(|corner| pos(*corner)).collect();
        painter.add(Shape::convex_polygon(points, fill, edge));
    }
    if drawn.selected || drawn.current {
        let outline = Stroke::new(metrics.strong_stroke, theme.color(Role::NodeSelected));
        for face in &drawn.faces {
            let points: Vec<Pos2> = face.corners.iter().map(|corner| pos(*corner)).collect();
            painter.add(Shape::closed_line(points, outline));
        }
    }
}

/// A straight line from `from` to `to` with a small head at `to`.
fn wire(painter: &Painter, from: Pos2, to: Pos2, stroke: Stroke, head: f32) {
    painter.line_segment([from, to], stroke);
    let along = to - from;
    let length = along.length();
    if length <= head * 2.0 || !length.is_finite() {
        return;
    }
    let direction = along / length;
    let side = Vec2::new(-direction.y, direction.x) * head * 0.5;
    let back = to - direction * head;
    painter.add(Shape::convex_polygon(
        vec![to, back + side, back - side],
        stroke.color,
        Stroke::NONE,
    ));
}

/// A title as one line without hidden characters, cut at [`TITLE_CHARS`].
fn layout_title(painter: &Painter, theme: &KitTheme, text: &str, role: Role) -> Arc<Galley> {
    let clean = easylabs_egui_kit::display::one_line(text);
    let mut shown: String = clean.chars().take(TITLE_CHARS).collect();
    if clean.chars().count() > TITLE_CHARS {
        shown.push('\u{2026}');
    }
    painter.layout_no_wrap(
        shown,
        FontId::proportional(theme.fonts().small),
        theme.color(role),
    )
}

/// The room around a title: its text and a small margin.
fn title_padding(theme: &KitTheme) -> Vec2 {
    let metrics = theme.metrics();
    Vec2::new(metrics.gap_xs, metrics.hairline * 2.0)
}

fn title_size(theme: &KitTheme, galley: &Galley) -> Vec2 {
    galley.size() + title_padding(theme) * 2.0
}

/// A title on a quiet ground, so it stays readable over lines and boxes.
fn draw_title(painter: &Painter, theme: &KitTheme, title: Placed) {
    let metrics = theme.metrics();
    painter.rect(
        title.rect,
        theme.corner(metrics.radius_s),
        theme.color(Role::RaisedBg).gamma_multiply(0.92),
        Stroke::new(metrics.hairline, theme.color(Role::Border)),
        StrokeKind::Inside,
    );
    painter.galley(
        title.rect.min + title_padding(theme),
        title.galley,
        theme.color(title.role),
    );
}

fn pos(point: ScreenPoint) -> Pos2 {
    Pos2::new(point.x, point.y)
}
