//! The overview map in the lower right corner: the whole graph small, with a frame around
//! the part on screen. A click or a drag on it moves the view there.
//!
//! The map shows the graph as the canvas draws it, so from top to bottom it is mirrored
//! like the canvas.

use crate::scene::Scene;
use crate::{FlowDirection, Projection, ViewSettings};
use easylabs_egui_kit::KitTheme;
use easylabs_graph_model::{CanvasPoint, CanvasRect, EditorState, GeometryCache, ScreenVec};
use easylabs_theme::Role;
use egui::{Pos2, Rect, Stroke, StrokeKind, Vec2};

/// The height of the map as a part of its width.
const ASPECT: f32 = 0.625;

/// Where the map is and how it maps the canvas.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Minimap {
    /// The map in the window.
    pub(crate) rect: Rect,
    flow: FlowDirection,
    scale: f32,
    offset: Vec2,
}

/// A canvas point as the canvas draws it at zoom 1: mirrored from top to bottom.
fn drawn(flow: FlowDirection, point: CanvasPoint) -> Pos2 {
    match flow {
        FlowDirection::LeftToRight => Pos2::new(point.x, point.y),
        FlowDirection::TopToBottom => Pos2::new(point.y, point.x),
    }
}

/// A canvas rectangle as the canvas draws it at zoom 1.
fn drawn_rect(flow: FlowDirection, rect: CanvasRect) -> Rect {
    Rect::from_two_pos(drawn(flow, rect.min), drawn(flow, rect.max))
}

impl Minimap {
    /// The map for the canvas `canvas`, if it is wanted and there is room for it. It covers
    /// at most half the canvas each way, so that a graph on a low canvas stays in sight.
    pub(crate) fn place(
        settings: &ViewSettings,
        theme: &KitTheme,
        canvas: Rect,
        cache: &GeometryCache,
        projection: &Projection,
    ) -> Option<Self> {
        let margin = theme.metrics().gap_m;
        let width = settings
            .minimap_width
            .min(canvas.width() / 2.0)
            .min(canvas.height() / 2.0 / ASPECT);
        let size = Vec2::new(width, width * ASPECT);
        if !settings.minimap || width < 4.0 * theme.metrics().min_interactive {
            return None;
        }
        let rect = Rect::from_min_size(canvas.max - size - Vec2::splat(margin), size);
        let flow = settings.flow;
        let seen = drawn_rect(flow, projection.rect_to_canvas(canvas));
        let shown = cache
            .content_bounds()
            .map_or(seen, |content| seen.union(drawn_rect(flow, content)));
        let inner = rect.shrink(theme.metrics().gap_s);
        let scale =
            (inner.width() / shown.width().max(1.0)).min(inner.height() / shown.height().max(1.0));
        let offset = inner.center().to_vec2() - shown.center().to_vec2() * scale;
        Some(Self {
            rect,
            flow,
            scale,
            offset,
        })
    }

    /// Where a canvas point is on the map.
    fn on_map(&self, point: CanvasPoint) -> Pos2 {
        drawn(self.flow, point) * self.scale + self.offset
    }

    /// Where a canvas rectangle is on the map.
    fn rect_on_map(&self, rect: CanvasRect) -> Rect {
        Rect::from_two_pos(self.on_map(rect.min), self.on_map(rect.max))
    }

    /// The canvas point under a point of the map.
    fn canvas_at(&self, point: Pos2) -> CanvasPoint {
        let drawn = (point - self.offset) / self.scale;
        match self.flow {
            FlowDirection::LeftToRight => CanvasPoint::new(drawn.x, drawn.y),
            FlowDirection::TopToBottom => CanvasPoint::new(drawn.y, drawn.x),
        }
    }

    /// Moves the view so that the canvas point under `point` of the map is in the middle of
    /// the canvas.
    pub(crate) fn center_view(&self, state: &mut EditorState, canvas: Rect, point: Pos2) {
        let target = self.canvas_at(point.clamp(self.rect.min, self.rect.max));
        let projection = Projection::new(self.flow, canvas, state.view);
        let middle = projection.model_of(canvas.center());
        let zoom = state.view.zoom;
        state.view.pan = ScreenVec::new(middle.x - target.x * zoom, middle.y - target.y * zoom);
    }

    /// Draws the map.
    pub(crate) fn paint(&self, scene: &Scene<'_>) {
        let (painter, theme, cache) = (&scene.painter, &scene.theme, scene.cache);
        let m = theme.metrics();
        painter.rect(
            self.rect,
            theme.corner(m.radius_s),
            theme.color(Role::RaisedBg),
            Stroke::new(m.hairline, theme.color(Role::BorderStrong)),
            StrokeKind::Inside,
        );
        let clipped = painter.with_clip_rect(self.rect.shrink(m.hairline));
        let series = theme.plot_series();
        let fill = series
            .first()
            .copied()
            .unwrap_or(theme.color(Role::NodeBorder));
        for node in &scene.doc.graph().nodes {
            if scene.is_hidden(&node.id) {
                continue;
            }
            if let Some(shape) = cache.node(&node.id) {
                clipped.rect_filled(self.rect_on_map(shape.rect), 0.0, fill);
            }
        }
        for group_box in &scene.groups.boxes {
            let rect = self.rect_on_map(scene.projection.rect_to_canvas(group_box.rect));
            clipped.rect_filled(rect, 0.0, theme.color(Role::NodeBorder));
        }
        if let Some(output) = cache.output_node() {
            clipped.rect_filled(
                self.rect_on_map(output.rect),
                0.0,
                theme.color(Role::BorderStrong),
            );
        }
        let seen = self.rect_on_map(scene.projection.rect_to_canvas(scene.rect));
        clipped.rect_stroke(
            seen,
            0.0,
            Stroke::new(m.stroke, theme.color(Role::Accent)),
            StrokeKind::Inside,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mirroring_swaps_the_axes_and_back() {
        let point = CanvasPoint::new(3.0, 7.0);
        assert_eq!(
            drawn(FlowDirection::TopToBottom, point),
            Pos2::new(7.0, 3.0)
        );
        let map = Minimap {
            rect: Rect::from_min_size(Pos2::ZERO, Vec2::new(100.0, 60.0)),
            flow: FlowDirection::TopToBottom,
            scale: 2.0,
            offset: Vec2::new(5.0, 5.0),
        };
        let back = map.canvas_at(map.on_map(point));
        assert!((back.x - point.x).abs() < 1e-4 && (back.y - point.y).abs() < 1e-4);
    }
}
