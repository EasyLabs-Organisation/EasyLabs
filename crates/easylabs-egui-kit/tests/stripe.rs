//! The coloured stripe at the left edge of a box follows the round corners of the box, and so
//! does the filled part of a track; the slanted stripes of a bar stay between its round ends.

use easylabs_egui_kit::testing::harness_with_theme;
use easylabs_egui_kit::{edge_stripe, progress_bar, track_fill};
use easylabs_theme::{Scale, ThemeKind};
use egui::accesskit::Role;
use egui::epaint::RectShape;
use egui::{Color32, CornerRadius, Pos2, Rect, Shape, pos2, vec2};
use egui_kittest::kittest::Queryable as _;
use std::f32::consts::FRAC_1_SQRT_2;

/// A colour nothing else is drawn in.
const COLOR: Color32 = Color32::from_rgb(255, 0, 200);

/// The outline of the stripe of `width` in the box `rect` whose corners are round by `radius`.
fn stripe(rect: Rect, radius: u8, width: f32) -> Vec<Pos2> {
    let harness = harness_with_theme(
        ThemeKind::Dark,
        Scale::default(),
        [400.0, 200.0],
        (),
        move |ui, ()| {
            let corner = CornerRadius::same(radius);
            edge_stripe(ui.painter(), rect, corner, width, COLOR);
        },
    );
    harness
        .output()
        .shapes
        .iter()
        .find_map(|clipped| match &clipped.shape {
            Shape::Path(path) if path.fill == COLOR => Some(path.points.clone()),
            _ => None,
        })
        .expect("the stripe is drawn")
}

/// The middle of each round corner of a drawn box. A corner is at most as wide as half of the
/// smaller side of the box.
fn corner_points(shape: &RectShape) -> Vec<Pos2> {
    let widest = shape.rect.size().min_elem() / 2.0;
    let radius = f32::from(shape.corner_radius.nw).min(widest);
    let inner = shape.rect.shrink(radius * (1.0 - FRAC_1_SQRT_2));
    vec![
        inner.left_top(),
        inner.right_top(),
        inner.right_bottom(),
        inner.left_bottom(),
    ]
}

/// Points on the edge of what is drawn as the filled part of the track `rect`.
fn filled(rect: Rect, corner: CornerRadius, fraction: f32) -> Vec<Pos2> {
    let harness = harness_with_theme(
        ThemeKind::Dark,
        Scale::default(),
        [400.0, 200.0],
        (),
        move |ui, ()| track_fill(ui.painter(), rect, corner, fraction, COLOR),
    );
    harness
        .output()
        .shapes
        .iter()
        .flat_map(|clipped| match &clipped.shape {
            Shape::Path(path) if path.fill == COLOR => path.points.clone(),
            Shape::Rect(shape) if shape.fill == COLOR => corner_points(shape),
            _ => Vec::new(),
        })
        .collect()
}

/// How far `point` stands out of the box `rect` whose corners are round by `radius`.
fn stands_out(rect: Rect, radius: f32, point: Pos2) -> f32 {
    rect.shrink(radius).distance_to_pos(point) - radius
}

/// Whether no point comes twice in a row, the first one after the last included.
fn no_point_twice(points: &[Pos2]) -> bool {
    let next = points.iter().cycle().skip(1);
    points
        .iter()
        .zip(next)
        .all(|(point, next)| point.distance(*next) > 0.001)
}

#[test]
fn a_stripe_narrower_than_the_corners_stays_inside_of_them() {
    let rect = Rect::from_min_size(pos2(20.0, 30.0), vec2(100.0, 60.0));
    let points = stripe(rect, 8, 3.0);
    for point in &points {
        assert!(stands_out(rect, 8.0, *point) < 0.01, "{point:?} stands out");
    }
    let bounds = Rect::from_points(&points);
    assert_eq!((bounds.left(), bounds.right()), (20.0, 23.0));
    assert!(no_point_twice(&points), "{points:?}");
}

#[test]
fn a_stripe_wider_than_the_corners_is_as_high_as_the_box() {
    let rect = Rect::from_min_size(pos2(20.0, 30.0), vec2(100.0, 60.0));
    let points = stripe(rect, 4, 10.0);
    for point in &points {
        assert!(stands_out(rect, 4.0, *point) < 0.01, "{point:?} stands out");
    }
    let whole = Rect::from_min_size(rect.min, vec2(10.0, 60.0));
    assert_eq!(Rect::from_points(&points), whole);
    assert!(no_point_twice(&points), "{points:?}");
}

#[test]
fn a_box_with_square_corners_has_a_square_stripe() {
    let rect = Rect::from_min_size(pos2(20.0, 30.0), vec2(100.0, 60.0));
    let corners = [
        pos2(20.0, 30.0),
        pos2(24.0, 30.0),
        pos2(24.0, 90.0),
        pos2(20.0, 90.0),
    ];
    assert_eq!(stripe(rect, 0, 4.0), corners);
}

#[test]
fn the_filled_part_of_a_track_stays_inside_of_its_round_ends() {
    let track = Rect::from_min_size(pos2(20.0, 30.0), vec2(200.0, 8.0));
    // Corners as wide as this one is high make the ends of the track half circles.
    let corner = CornerRadius::same(6);
    for fraction in [0.002, 0.01, 0.02, 0.039, 0.04, 0.5, 1.0] {
        let points = filled(track, corner, fraction);
        assert!(!points.is_empty(), "{fraction}: something is filled");
        for point in &points {
            let out = stands_out(track, 4.0, *point);
            assert!(out < 0.01, "{fraction}: {point:?} stands out by {out}");
        }
    }
    assert!(filled(track, corner, 0.0).is_empty(), "nothing at 0");
}

#[test]
fn the_stripes_of_a_bar_without_an_end_stay_between_its_round_ends() {
    for width in [60.0, 121.0, 333.0] {
        let harness = harness_with_theme(
            ThemeKind::Dark,
            Scale::default(),
            [400.0, 60.0],
            (),
            move |ui, ()| {
                progress_bar(ui, "Preparing", None, width);
            },
        );
        let bar = harness
            .get_by_role_and_label(Role::ProgressIndicator, "Preparing")
            .rect();
        let ends: Vec<Pos2> = harness
            .output()
            .shapes
            .iter()
            .filter_map(|clipped| match &clipped.shape {
                Shape::LineSegment { points, .. } => Some(*points),
                _ => None,
            })
            .flatten()
            .collect();
        assert!(!ends.is_empty(), "{width} wide: no stripe is drawn");
        for end in &ends {
            let out = stands_out(bar, bar.height() / 2.0, *end);
            assert!(out < 0.01, "{width} wide: {end:?} stands out by {out}");
        }
        let drawn = Rect::from_points(&ends);
        let (left, right) = (drawn.left() - bar.left(), bar.right() - drawn.right());
        assert!(
            (left - right).abs() < 0.1,
            "{width} wide: {left} free on the left, {right} on the right"
        );
    }
}

#[test]
fn corners_that_meet_share_their_point() {
    let rect = Rect::from_min_size(pos2(20.0, 30.0), vec2(100.0, 10.0));
    let points = stripe(rect, 20, 3.0);
    for point in &points {
        assert!(stands_out(rect, 5.0, *point) < 0.01, "{point:?} stands out");
    }
    assert!(no_point_twice(&points), "{points:?}");
}
