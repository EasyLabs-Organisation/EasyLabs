//! The view: canvas and screen space, zoom about a point, fitting the content, settings.

mod common;

use common::space::*;
use easylabs_api::Generator;
use easylabs_graph_model::{
    CanvasPoint, CanvasRect, CanvasVec, ConfigError, DetailLevel, SavedView, ScreenPoint,
    ScreenRect, ScreenVec, ViewTransform, ZoomRange,
};

fn screen_rect(x: f32, y: f32, width: f32, height: f32) -> ScreenRect {
    ScreenRect::from_min_size(ScreenPoint::new(x, y), ScreenVec::new(width, height))
}

#[test]
fn to_canvas_undoes_to_screen() {
    let mut generator = Generator::new(4);
    for _ in 0..1000 {
        let view = ViewTransform {
            pan: ScreenVec::new(
                generator.uniform(-900.0, 900.0),
                generator.uniform(-900.0, 900.0),
            ),
            zoom: generator.uniform(0.25, 2.0),
        };
        let point = CanvasPoint::new(generator.uniform(-5e3, 5e3), generator.uniform(-5e3, 5e3));
        let back = view.to_canvas(view.to_screen(point));
        // Two roundings of f32 at the size of the screen coordinate, scaled back to the canvas.
        let tolerance = |canvas: f32, pan: f32| {
            4.0 * f32::EPSILON * (canvas.abs() + pan.abs() / view.zoom + 1.0)
        };
        assert!(
            (back.x - point.x).abs() <= tolerance(point.x, view.pan.x)
                && (back.y - point.y).abs() <= tolerance(point.y, view.pan.y),
            "{view:?} {point:?} {back:?}"
        );
    }
    // With a zoom that is a power of two the way back is exact.
    let view = ViewTransform {
        pan: ScreenVec::new(12.5, -3.0),
        zoom: 0.5,
    };
    let point = CanvasPoint::new(101.25, -7.0);
    assert_eq!(view.to_canvas(view.to_screen(point)), point);
}

#[test]
fn rectangles_map_corner_by_corner() {
    let view = ViewTransform {
        pan: ScreenVec::new(10.0, 20.0),
        zoom: 2.0,
    };
    let rect = CanvasRect::from_min_size(CanvasPoint::new(1.0, 2.0), CanvasVec::new(3.0, 4.0));
    let screen = view.rect_to_screen(rect);
    assert_eq!(screen.min, ScreenPoint::new(12.0, 24.0));
    assert_eq!(screen.max, ScreenPoint::new(18.0, 32.0));
    assert_eq!(view.rect_to_canvas(screen), rect);
}

#[test]
fn zooming_keeps_the_point_under_the_pointer_and_the_range() {
    let range = ZoomRange::new(0.25, 2.0).unwrap();
    let mut view = ViewTransform {
        pan: ScreenVec::new(40.0, -15.0),
        zoom: 1.0,
    };
    let anchor = ScreenPoint::new(300.0, 200.0);
    let under = view.to_canvas(anchor);
    for factor in [1.1, 1.1, 1.1, 0.5, 3.0, 10.0, 0.01, 0.9] {
        view = view.zoom_about(anchor, factor, range);
        assert!(
            view.zoom >= range.min && view.zoom <= range.max,
            "{}",
            view.zoom
        );
        let still = view.to_screen(under);
        assert!(
            close(still.x, anchor.x) && close(still.y, anchor.y),
            "{still:?}"
        );
    }
    assert_eq!(view.zoom_about(anchor, 100.0, range).zoom, 2.0);
    assert_eq!(view.zoom_about(anchor, 1e-6, range).zoom, 0.25);
    let unchanged = view.zoom_about(anchor, f32::NAN, range);
    assert_eq!(unchanged, view);
    assert_eq!(view.zoom_about(anchor, -2.0, range), view);
}

#[test]
fn fitting_encloses_the_content_with_its_margin() {
    let range = ZoomRange::new(0.25, 2.0).unwrap();
    let viewport = screen_rect(100.0, 50.0, 800.0, 600.0);
    let margin = 24.0;
    let inner = viewport.expand(-margin);
    for (width, height) in [(1000.0, 300.0), (300.0, 1000.0), (700.0, 500.0)] {
        let content =
            CanvasRect::from_min_size(CanvasPoint::new(-50.0, 70.0), CanvasVec::new(width, height));
        let view = ViewTransform::fit(content, content.min, viewport, margin, range);
        let shown = view.rect_to_screen(content);
        let slack = 1e-3;
        assert!(shown.min.x >= inner.min.x - slack && shown.max.x <= inner.max.x + slack);
        assert!(shown.min.y >= inner.min.y - slack && shown.max.y <= inner.max.y + slack);
        // It fills one direction exactly and is centred.
        let fills = close(shown.width(), inner.width()) || close(shown.height(), inner.height());
        assert!(fills, "{shown:?}");
        assert!(close(shown.center().x, viewport.center().x));
        assert!(close(shown.center().y, viewport.center().y));
    }
    // Tiny content is not blown up beyond the range, a huge one not shrunk below it.
    let tiny = CanvasRect::from_min_size(CanvasPoint::new(0.0, 0.0), CanvasVec::new(10.0, 0.0));
    let view = ViewTransform::fit(tiny, tiny.min, viewport, margin, range);
    assert_eq!(view.zoom, 2.0);
    let huge = CanvasRect::from_min_size(CanvasPoint::new(0.0, 0.0), CanvasVec::new(1e6, 1e6));
    let view = ViewTransform::fit(huge, huge.min, viewport, margin, range);
    assert_eq!(view.zoom, 0.25);
}

#[test]
fn content_too_large_for_the_smallest_zoom_is_shown_from_its_beginning() {
    let range = ZoomRange::new(0.25, 2.0).unwrap();
    let viewport = screen_rect(100.0, 50.0, 800.0, 600.0);
    let margin = 24.0;
    let room = viewport.expand(-margin);
    // Long along the flow, with room across it: from the edge on, centred across.
    let size = CanvasVec::new(6000.0, 400.0);
    let long = CanvasRect::from_min_size(CanvasPoint::new(-50.0, 70.0), size);
    let first = CanvasPoint::new(30.0, 98.0);
    let view = ViewTransform::fit(long, first, viewport, margin, range);
    assert_eq!(view.zoom, 0.25);
    let shown = view.rect_to_screen(long);
    assert!(close(shown.min.x, room.min.x), "{shown:?}");
    assert!(close(shown.center().y, room.center().y), "{shown:?}");
    // Large both ways: what it begins with is in the middle of the height ...
    let size = CanvasVec::new(6000.0, 9000.0);
    let huge = CanvasRect::from_min_size(CanvasPoint::new(0.0, 0.0), size);
    let from = |y: f32| {
        let first = CanvasPoint::new(80.0, y);
        let view = ViewTransform::fit(huge, first, viewport, margin, range);
        (view.rect_to_screen(huge), view.to_screen(first))
    };
    let (shown, first) = from(4000.0);
    assert!(close(shown.min.x, room.min.x), "{shown:?}");
    assert!(close(first.y, room.center().y), "{first:?}");
    // ... unless that would leave room free above or below the content.
    let (shown, _) = from(28.0);
    assert!(close(shown.min.y, room.min.y), "{shown:?}");
    let (shown, _) = from(8980.0);
    assert!(close(shown.max.y, room.max.y), "{shown:?}");
}

#[test]
fn the_beginning_is_shown_at_the_zoom_that_is_asked_for() {
    let viewport = screen_rect(0.0, 0.0, 700.0, 500.0);
    let size = CanvasVec::new(4000.0, 56.0);
    let long = CanvasRect::from_min_size(CanvasPoint::new(0.0, 0.0), size);
    let view = ViewTransform::beginning(long, long.min, viewport, 32.0, 1.0);
    assert_eq!(view.zoom, 1.0);
    let shown = view.rect_to_screen(long);
    assert!(close(shown.min.x, 32.0), "{shown:?}");
    assert!(close(shown.center().y, 250.0), "{shown:?}");
    // A window with less room than its margins still begins at the beginning.
    let slit = screen_rect(0.0, 0.0, 700.0, 40.0);
    let view = ViewTransform::beginning(long, long.min, slit, 32.0, 1.0);
    assert!(close(view.to_screen(long.min).x, 32.0), "{view:?}");
    assert!(view.pan.y.is_finite(), "{view:?}");
}

#[test]
fn a_view_is_saved_by_its_centre() {
    let viewport = screen_rect(0.0, 0.0, 1280.0, 800.0);
    let view = ViewTransform {
        pan: ScreenVec::new(-310.0, 45.0),
        zoom: 0.75,
    };
    let saved = view.to_saved(viewport);
    assert_eq!(saved.zoom, 0.75);
    let restored = ViewTransform::from_saved(&saved, viewport, ZoomRange::default());
    assert!(close(restored.pan.x, view.pan.x) && close(restored.pan.y, view.pan.y));
    let odd = SavedView {
        center: [0.0, 0.0],
        zoom: 50.0,
    };
    assert_eq!(
        ViewTransform::from_saved(&odd, viewport, ZoomRange::default()).zoom,
        2.0
    );
}

#[test]
fn the_zoom_range_is_checked() {
    assert!(ZoomRange::new(0.25, 2.0).is_ok());
    assert!(matches!(
        ZoomRange::new(2.0, 0.25),
        Err(ConfigError::ZoomRange { .. })
    ));
    assert!(ZoomRange::new(0.0, 1.0).is_err());
    assert!(ZoomRange::new(0.5, f32::INFINITY).is_err());
    let default = ZoomRange::default();
    assert_eq!((default.min, default.max), (0.25, 2.0));
    assert_eq!(default.clamp(5.0), 2.0);
    assert_eq!(default.clamp(f32::NAN), 1.0);
}

#[test]
fn the_config_takes_its_sizes_from_the_tokens_and_has_the_planned_defaults() {
    let config = config();
    assert_eq!(config.metrics.min_width, 160.0);
    assert_eq!(config.metrics.port_hit_radius, 10.0);
    assert_eq!(config.grid_step, 16.0);
    assert_eq!(config.zoom, ZoomRange::default());
    assert_eq!(config.lod_hide_port_labels, 0.6);
    assert_eq!(config.lod_blocks_only, 0.35);
    assert_eq!(config.lod_shape_labels, 0.75);
    assert_eq!(config.readable_zoom, 0.7);
    assert!(config.history_limit > 0);
    assert!(config.validate().is_ok());

    assert_eq!(config.detail(1.0), DetailLevel::Full);
    assert_eq!(config.detail(0.5), DetailLevel::NoPortLabels);
    assert_eq!(config.detail(0.3), DetailLevel::BlocksOnly);
    assert!(config.shows_shape_labels(0.8));
    assert!(!config.shows_shape_labels(0.7));

    let mut broken = config.clone();
    broken.metrics.port_hit_radius = 1.0;
    assert!(matches!(
        broken.validate(),
        Err(ConfigError::HitRadius { .. })
    ));
    let mut broken = config.clone();
    broken.grid_step = 0.0;
    assert!(matches!(
        broken.validate(),
        Err(ConfigError::NotPositive { .. })
    ));
    assert_eq!(broken.validate().unwrap_err().code(), "EL-GRAPH-202");
}
