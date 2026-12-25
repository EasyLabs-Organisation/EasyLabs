//! The view on the canvas: how canvas points map to the window.

use crate::{CanvasPoint, CanvasRect, SavedView, ScreenPoint, ScreenRect, ScreenVec, ZoomRange};

/// Maps the canvas to the window: `screen = canvas × zoom + pan`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ViewTransform {
    /// Where the canvas origin lies in the window.
    pub pan: ScreenVec,
    /// Logical pixels per canvas unit.
    pub zoom: f32,
}

impl Default for ViewTransform {
    /// Canvas origin at the window origin, zoom 1.
    fn default() -> Self {
        Self {
            pan: ScreenVec::new(0.0, 0.0),
            zoom: 1.0,
        }
    }
}

impl ViewTransform {
    /// Where the canvas point appears in the window.
    pub fn to_screen(&self, point: CanvasPoint) -> ScreenPoint {
        ScreenPoint::new(
            point.x * self.zoom + self.pan.x,
            point.y * self.zoom + self.pan.y,
        )
    }

    /// Which canvas point appears at the window point.
    pub fn to_canvas(&self, point: ScreenPoint) -> CanvasPoint {
        CanvasPoint::new(
            (point.x - self.pan.x) / self.zoom,
            (point.y - self.pan.y) / self.zoom,
        )
    }

    /// The canvas rectangle in the window.
    pub fn rect_to_screen(&self, rect: CanvasRect) -> ScreenRect {
        ScreenRect::from_corners(self.to_screen(rect.min), self.to_screen(rect.max))
    }

    /// The window rectangle on the canvas, for example the visible part of the canvas.
    pub fn rect_to_canvas(&self, rect: ScreenRect) -> CanvasRect {
        CanvasRect::from_corners(self.to_canvas(rect.min), self.to_canvas(rect.max))
    }

    /// A length in the window as a length on the canvas, for example a hit tolerance.
    pub fn length_to_canvas(&self, length: f32) -> f32 {
        length / self.zoom
    }

    /// The view moved by `offset` in the window.
    pub fn panned(self, offset: ScreenVec) -> Self {
        Self {
            pan: self.pan + offset,
            ..self
        }
    }

    /// The view zoomed by `factor` about `anchor`: the canvas point under the anchor stays
    /// under it. The zoom stays in `range`. A factor that is not a finite number larger
    /// than 0 changes nothing.
    pub fn zoom_about(self, anchor: ScreenPoint, factor: f32, range: ZoomRange) -> Self {
        if !(factor.is_finite() && factor > 0.0) {
            return self;
        }
        let under = self.to_canvas(anchor);
        let zoom = range.clamp(self.zoom * factor);
        Self {
            pan: ScreenVec::new(anchor.x - under.x * zoom, anchor.y - under.y * zoom),
            zoom,
        }
    }

    /// The view that shows all of `content` in `viewport`, `margin` pixels from its edges,
    /// centred, as large as `range` allows. Content too large for the smallest zoom is shown
    /// from its beginning at `start` on, see [`ViewTransform::beginning`].
    pub fn fit(
        content: CanvasRect,
        start: CanvasPoint,
        viewport: ScreenRect,
        margin: f32,
        range: ZoomRange,
    ) -> Self {
        let width = (viewport.width() - 2.0 * margin).max(1.0);
        let height = (viewport.height() - 2.0 * margin).max(1.0);
        let fit_width = width / content.width().max(f32::MIN_POSITIVE);
        let fit_height = height / content.height().max(f32::MIN_POSITIVE);
        let zoom = range.clamp(fit_width.min(fit_height));
        Self::beginning(content, start, viewport, margin, zoom)
    }

    /// The view at `zoom` that shows the beginning of `content` in `viewport`, `margin`
    /// pixels from its edges. In a direction with room for all of it, the content is centred.
    /// Where it is longer, it starts at the edge along the flow (x), and across the flow the
    /// height of `start`, the point it begins at, comes to the middle as far as the content
    /// reaches.
    pub fn beginning(
        content: CanvasRect,
        start: CanvasPoint,
        viewport: ScreenRect,
        margin: f32,
        zoom: f32,
    ) -> Self {
        let room = viewport.expand(-margin);
        let (low, high) = (content.min, content.max);
        Self {
            pan: ScreenVec::new(
                pan_along((low.x, high.x), low.x, (room.min.x, room.max.x), zoom),
                pan_along((low.y, high.y), start.y, (room.min.y, room.max.y), zoom),
            ),
            zoom,
        }
    }

    /// The view as it is saved in the layout: the canvas point in the middle of `viewport`
    /// and the zoom.
    pub fn to_saved(&self, viewport: ScreenRect) -> SavedView {
        SavedView {
            center: self.to_canvas(viewport.center()).to_array(),
            zoom: self.zoom,
        }
    }

    /// The saved view in `viewport`, its zoom moved into `range`.
    pub fn from_saved(saved: &SavedView, viewport: ScreenRect, range: ZoomRange) -> Self {
        let zoom = range.clamp(saved.zoom);
        let middle = viewport.center();
        let center = CanvasPoint::from_array(saved.center);
        Self {
            pan: ScreenVec::new(middle.x - center.x * zoom, middle.y - center.y * zoom),
            zoom,
        }
    }
}

/// The pan of one axis at `zoom` for content from `content.0` to `content.1` in the room from
/// `room.0` to `room.1`: centred if all of it fits, else with `at` in the middle, but
/// without leaving room free beyond an end of the content.
fn pan_along(content: (f32, f32), at: f32, room: (f32, f32), zoom: f32) -> f32 {
    let middle = (room.0 + room.1) / 2.0;
    let first = room.0 - content.0 * zoom;
    let last = room.1 - content.1 * zoom;
    if last >= first {
        middle - (content.0 + content.1) / 2.0 * zoom
    } else {
        (middle - at * zoom).max(last).min(first)
    }
}
