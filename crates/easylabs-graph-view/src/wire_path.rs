//! The paths of the wires in both shapes, as they are drawn.
//!
//! A curved wire is the model's curve, mirrored with the flow direction like everything
//! else; an orthogonal wire takes the model's straight pieces between the same ends
//! ([`orthogonal_points`]). A wire that runs back takes its [`Lane`] in both shapes. The
//! model's hit test knows all of them, so it answers where the wires are drawn.
//!
//! A curve is drawn with as many straight pieces as its length on the screen needs
//! ([`ViewSettings::wire_piece_length`]): a wire far out costs few points.

use crate::{Projection, ViewSettings, WireShape};
use easylabs_graph_model::{CanvasPoint, Lane, orthogonal_points, wire_point};
use egui::Pos2;

/// The most straight pieces a curved wire is drawn with: enough for the longest curve on a
/// large screen at the default piece length.
const MAX_CURVE_PIECES: usize = 32;

/// The number of straight pieces for a curve from `from` to `to`: its rough length on the
/// screen (the polyline of its control points) divided by `piece_length`, at least 2 and
/// at most [`MAX_CURVE_PIECES`].
pub(crate) fn curve_pieces(
    from: CanvasPoint,
    to: CanvasPoint,
    zoom: f32,
    piece_length: f32,
) -> usize {
    let tangent = easylabs_graph_model::wire_controls(from, to);
    let length: f32 = tangent
        .windows(2)
        .map(|pair| pair[0].distance(pair[1]))
        .sum::<f32>()
        * zoom;
    let wanted = (length / piece_length.max(0.5)).ceil();
    if wanted.is_finite() {
        (wanted as usize).clamp(2, MAX_CURVE_PIECES)
    } else {
        MAX_CURVE_PIECES
    }
}

/// The points of the path of a wire from `from` (an output) to `to`, on the canvas; a
/// curve with `pieces` straight pieces.
pub(crate) fn wire_points(
    shape: WireShape,
    from: CanvasPoint,
    to: CanvasPoint,
    pieces: usize,
) -> Vec<CanvasPoint> {
    match shape {
        WireShape::Curved => {
            let pieces = pieces.max(1);
            (0..=pieces)
                .map(|step| wire_point(from, to, step as f32 / pieces as f32))
                .collect()
        }
        WireShape::Orthogonal => orthogonal_points(from, to),
    }
}

/// The corners of a path rounded with `radius`.
fn rounded(points: &[Pos2], radius: f32) -> Vec<Pos2> {
    let mut path = Vec::with_capacity(points.len() * 4);
    let Some(first) = points.first() else {
        return path;
    };
    path.push(*first);
    for window in points.windows(3) {
        let (a, b, c) = (window[0], window[1], window[2]);
        let (to_a, to_c) = (a - b, c - b);
        let reach = radius.min(to_a.length() / 2.0).min(to_c.length() / 2.0);
        if reach < 0.5 {
            path.push(b);
            continue;
        }
        let start = b + to_a.normalized() * reach;
        let end = b + to_c.normalized() * reach;
        for step in 0..=4 {
            let t = step as f32 / 4.0;
            let s = 1.0 - t;
            path.push(Pos2::new(
                s * s * start.x + 2.0 * s * t * b.x + t * t * end.x,
                s * s * start.y + 2.0 * s * t * b.y + t * t * end.y,
            ));
        }
    }
    if let Some(last) = points.last()
        && points.len() > 1
    {
        path.push(*last);
    }
    path
}

/// The drawn path of a wire in the window, in its `lane` if it runs back.
pub(crate) fn display_path(
    projection: &Projection,
    settings: &ViewSettings,
    (from, to): (CanvasPoint, CanvasPoint),
    lane: Option<Lane>,
    radius: f32,
) -> Vec<Pos2> {
    let points = match lane {
        Some(lane) => lane.corners(from, to).to_vec(),
        None => {
            let pieces = curve_pieces(from, to, projection.zoom(), settings.wire_piece_length);
            wire_points(settings.wire_shape, from, to, pieces)
        }
    };
    let points: Vec<Pos2> = points
        .into_iter()
        .map(|point| projection.to_display(point))
        .collect();
    if lane.is_none() && settings.wire_shape == WireShape::Curved {
        points
    } else {
        rounded(&points, radius)
    }
}

/// The point halfway along a path.
pub(crate) fn halfway(path: &[Pos2]) -> Option<Pos2> {
    let total: f32 = path.windows(2).map(|pair| pair[0].distance(pair[1])).sum();
    let mut left = total / 2.0;
    for pair in path.windows(2) {
        let length = pair[0].distance(pair[1]);
        if length >= left && length > 0.0 {
            return Some(pair[0] + (pair[1] - pair[0]) * (left / length));
        }
        left -= length;
    }
    path.first().copied()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The distance from `point` to a path.
    fn distance_to_path(point: Pos2, path: &[Pos2]) -> f32 {
        path.windows(2)
            .map(|pair| {
                let along = pair[1] - pair[0];
                let length = along.length_sq();
                if length <= f32::EPSILON {
                    return point.distance(pair[0]);
                }
                let t = ((point - pair[0]).dot(along) / length).clamp(0.0, 1.0);
                point.distance(pair[0] + along * t)
            })
            .fold(f32::INFINITY, f32::min)
    }

    #[test]
    fn an_orthogonal_wire_turns_halfway_between_its_ends() {
        let points = wire_points(
            WireShape::Orthogonal,
            CanvasPoint::new(0.0, 0.0),
            CanvasPoint::new(100.0, 50.0),
            MAX_CURVE_PIECES,
        );
        assert_eq!(points.len(), 4);
        assert_eq!(points[1], CanvasPoint::new(50.0, 0.0));
        assert_eq!(points[2], CanvasPoint::new(50.0, 50.0));
    }

    #[test]
    fn a_backward_orthogonal_wire_leaves_and_enters_level() {
        let points = wire_points(
            WireShape::Orthogonal,
            CanvasPoint::new(100.0, 0.0),
            CanvasPoint::new(0.0, 80.0),
            MAX_CURVE_PIECES,
        );
        assert_eq!(points.len(), 6);
        assert!(points[1].x > 100.0 && points[1].y == 0.0);
        assert!(points[4].x < 0.0 && points[4].y == 80.0);
    }

    #[test]
    fn a_curve_far_out_is_drawn_with_few_pieces() {
        let (from, to) = (CanvasPoint::new(0.0, 0.0), CanvasPoint::new(400.0, 300.0));
        assert_eq!(curve_pieces(from, to, 1.0, 6.0), MAX_CURVE_PIECES);
        assert_eq!(curve_pieces(from, to, 0.01, 6.0), 2);
        let middle = curve_pieces(from, to, 0.1, 6.0);
        assert!(2 < middle && middle < MAX_CURVE_PIECES, "{middle}");
        let points = wire_points(WireShape::Curved, from, to, 4);
        assert_eq!(points.len(), 5);
        assert_eq!(points.first(), Some(&from));
        assert_eq!(points.last(), Some(&to));
    }

    #[test]
    fn halfway_is_in_the_middle_of_a_straight_path() {
        let path = [
            Pos2::new(0.0, 0.0),
            Pos2::new(10.0, 0.0),
            Pos2::new(10.0, 10.0),
        ];
        assert_eq!(halfway(&path), Some(Pos2::new(10.0, 0.0)));
    }

    #[test]
    fn rounding_keeps_the_ends() {
        let points = [
            Pos2::new(0.0, 0.0),
            Pos2::new(10.0, 0.0),
            Pos2::new(10.0, 10.0),
        ];
        let path = rounded(&points, 4.0);
        assert_eq!(path.first(), Some(&points[0]));
        assert_eq!(path.last(), Some(&points[2]));
        assert!(distance_to_path(Pos2::new(10.0, 0.0), &path) > 0.5);
    }
}
