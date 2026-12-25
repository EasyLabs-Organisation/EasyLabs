//! Wires as cubic Bézier curves with level tangents at both ends, or as straight pieces at
//! right angles ([`WireShape`]). A wire that runs back to a box further left takes a [`Lane`]
//! beside the boxes in either shape.

use crate::{CanvasPoint, CanvasRect, CanvasVec};

/// The shape of the wires on the canvas. The geometry cache cuts every wire into pieces of
/// this shape, so hit tests and culling answer where the wire is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash)]
pub enum WireShape {
    /// A smooth curve.
    #[default]
    Curved,
    /// Straight pieces at right angles.
    Orthogonal,
}

/// How far from the box it goes to a wire runs back, in canvas units, where there is room.
const LANE_DISTANCE: f32 = 32.0;
/// How far beside a port a wire in a lane turns.
const LANE_TURN: f32 = 20.0;
/// How far the lanes of two rows of ports lie apart, so that their wires stay apart.
const LANE_STEP: f32 = 8.0;

/// The way of a wire that runs back: out of its box to the right, level through the gap above
/// or below the box it goes to, and into that box from the left. A curve would pass behind
/// both.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Lane {
    /// How far right of its start the wire turns.
    pub leaves: f32,
    /// The height at which it runs back.
    pub height: f32,
    /// How far left of its end it turns.
    pub enters: f32,
}

impl Lane {
    /// The lane of a wire from the box `source` to the box `target`: between them where one
    /// stands below the other, else below both. `output` is the row of the output it leaves,
    /// counted from the lowest one up, and `input` the row of the input it enters, counted from
    /// the first one down, so that two such wires run beside each other without crossing.
    ///
    /// Wires from one output to the same row of several boxes that stand level share their
    /// lane and part where they turn.
    pub fn between(
        (source, output): (&CanvasRect, usize),
        (target, input): (&CanvasRect, usize),
    ) -> Self {
        let beside = |row: usize| LANE_STEP * row as f32;
        let away = LANE_DISTANCE + beside(input);
        // Not nearer to the box it comes from than half of a narrow gap.
        let least = |gap: f32| LANE_TURN.min(gap / 2.0);
        let height = if target.min.y >= source.max.y {
            let room = least(target.min.y - source.max.y);
            (target.min.y - away).max(source.max.y + room)
        } else if target.max.y <= source.min.y {
            let room = least(source.min.y - target.max.y);
            (target.max.y + away).min(source.min.y - room)
        } else {
            source.max.y.max(target.max.y) + away
        };
        Self {
            leaves: LANE_TURN + beside(output),
            height,
            enters: LANE_TURN + beside(input),
        }
    }

    /// The corners of a wire from `from` to `to` in this lane, ends included.
    pub fn corners(&self, from: CanvasPoint, to: CanvasPoint) -> [CanvasPoint; 6] {
        let (right, left) = (from.x + self.leaves, to.x - self.enters);
        [
            from,
            CanvasPoint::new(right, from.y),
            CanvasPoint::new(right, self.height),
            CanvasPoint::new(left, self.height),
            CanvasPoint::new(left, to.y),
            to,
        ]
    }
}

/// Whether a wire from `from` to `to` has to run back in a [`Lane`]: its end lies left of its
/// start, or, for straight pieces, too near to turn between the two.
pub fn runs_back(shape: WireShape, from: CanvasPoint, to: CanvasPoint) -> bool {
    match shape {
        WireShape::Curved => to.x < from.x,
        WireShape::Orthogonal => to.x - from.x < MIN_TANGENT,
    }
}

/// The corners of an orthogonal wire from `from` (an output) to `to` (an input), ends
/// included: four points when the input lies far enough to the right, else six that leave
/// the output to the right and enter the input from the left, halfway between the two
/// heights. A wire between two boxes that runs back takes the lane beside them instead
/// ([`Lane::corners`]).
pub fn orthogonal_points(from: CanvasPoint, to: CanvasPoint) -> Vec<CanvasPoint> {
    if runs_back(WireShape::Orthogonal, from, to) {
        let lane = Lane {
            leaves: LANE_TURN,
            height: (from.y + to.y) / 2.0,
            enters: LANE_TURN,
        };
        lane.corners(from, to).to_vec()
    } else {
        let middle = (from.x + to.x) / 2.0;
        vec![
            from,
            CanvasPoint::new(middle, from.y),
            CanvasPoint::new(middle, to.y),
            to,
        ]
    }
}

/// The wire in `shape`, or in its `lane` if it runs back, as a polyline of [`WIRE_SAMPLES`]
/// straight pieces. A curve is [`wire_path`]; a wire with corners keeps every one of them, and
/// its pieces are shared out among its straight runs by length, at least one each.
pub fn wire_path_in(
    shape: WireShape,
    from: CanvasPoint,
    to: CanvasPoint,
    lane: Option<Lane>,
) -> [CanvasPoint; WIRE_SAMPLES + 1] {
    match (lane, shape) {
        (Some(lane), _) => resample(&lane.corners(from, to)),
        (None, WireShape::Curved) => wire_path(from, to),
        (None, WireShape::Orthogonal) => resample(&orthogonal_points(from, to)),
    }
}

/// A box around the wire in `shape`, or in its `lane` if it runs back.
pub fn wire_bounds_in(
    shape: WireShape,
    from: CanvasPoint,
    to: CanvasPoint,
    lane: Option<Lane>,
) -> CanvasRect {
    let corners = match (lane, shape) {
        (Some(lane), _) => lane.corners(from, to).to_vec(),
        (None, WireShape::Curved) => return wire_bounds(from, to),
        (None, WireShape::Orthogonal) => orthogonal_points(from, to),
    };
    CanvasRect::around(corners).unwrap_or_else(|| CanvasRect::from_corners(from, to))
}

/// The corners of a polyline cut into [`WIRE_SAMPLES`] pieces, every corner kept.
fn resample(corners: &[CanvasPoint]) -> [CanvasPoint; WIRE_SAMPLES + 1] {
    let first = corners.first().copied().unwrap_or_default();
    let mut points = [first; WIRE_SAMPLES + 1];
    let runs: Vec<(CanvasPoint, CanvasPoint)> =
        corners.windows(2).map(|pair| (pair[0], pair[1])).collect();
    if runs.is_empty() || runs.len() > WIRE_SAMPLES {
        return points;
    }
    let counts = share_pieces(&runs);
    let mut next = 1;
    for ((start, end), count) in runs.iter().zip(counts) {
        for step in 1..=count {
            let t = step as f32 / count as f32;
            if let Some(point) = points.get_mut(next) {
                *point = *start + (*end - *start) * t;
            }
            next += 1;
        }
    }
    points
}

/// How many of the [`WIRE_SAMPLES`] pieces each run gets: by length, at least one.
fn share_pieces(runs: &[(CanvasPoint, CanvasPoint)]) -> Vec<usize> {
    let lengths: Vec<f32> = runs
        .iter()
        .map(|(start, end)| start.distance(*end))
        .collect();
    let total: f32 = lengths.iter().sum();
    let spare = WIRE_SAMPLES - runs.len();
    let mut counts: Vec<usize> = lengths
        .iter()
        .map(|length| {
            let share = if total > 0.0 {
                length / total * spare as f32
            } else {
                0.0
            };
            1 + share.floor() as usize
        })
        .collect();
    let mut given: usize = counts.iter().sum();
    let mut longest: Vec<usize> = (0..runs.len()).collect();
    longest.sort_by(|a, b| lengths[*b].total_cmp(&lengths[*a]));
    let mut turn = 0;
    while given < WIRE_SAMPLES {
        counts[longest[turn % longest.len()]] += 1;
        given += 1;
        turn += 1;
    }
    counts
}

/// The number of straight pieces a wire is cut into for hit tests.
pub const WIRE_SAMPLES: usize = 24;

/// The shortest tangent of a wire, in canvas units: a curve leaves its output to the right and
/// enters its input from the left even where the two are near.
pub const MIN_TANGENT: f32 = 40.0;

/// The four control points of the wire from `from` (an output) to `to` (an input): the
/// tangents are level and `max(40, |dx| / 2)` long.
pub fn wire_controls(from: CanvasPoint, to: CanvasPoint) -> [CanvasPoint; 4] {
    let tangent = MIN_TANGENT.max((to.x - from.x).abs() / 2.0);
    [
        from,
        from + CanvasVec::new(tangent, 0.0),
        to - CanvasVec::new(tangent, 0.0),
        to,
    ]
}

/// The point at `t` (0 at `from`, 1 at `to`) of the wire.
pub fn wire_point(from: CanvasPoint, to: CanvasPoint, t: f32) -> CanvasPoint {
    let [p0, p1, p2, p3] = wire_controls(from, to);
    let s = 1.0 - t;
    let a = s * s * s;
    let b = 3.0 * s * s * t;
    let c = 3.0 * s * t * t;
    let d = t * t * t;
    CanvasPoint::new(
        a * p0.x + b * p1.x + c * p2.x + d * p3.x,
        a * p0.y + b * p1.y + c * p2.y + d * p3.y,
    )
}

/// A rectangle that holds the whole wire: the box around its control points.
pub fn wire_bounds(from: CanvasPoint, to: CanvasPoint) -> CanvasRect {
    let [p0, p1, p2, p3] = wire_controls(from, to);
    CanvasRect::from_corners(p0, p3).union(CanvasRect::from_corners(p1, p2))
}

/// The wire as a polyline of [`WIRE_SAMPLES`] straight pieces: `WIRE_SAMPLES + 1` points
/// from `from` to `to`.
pub fn wire_path(from: CanvasPoint, to: CanvasPoint) -> [CanvasPoint; WIRE_SAMPLES + 1] {
    let mut points = [from; WIRE_SAMPLES + 1];
    for (step, point) in points.iter_mut().enumerate().skip(1) {
        *point = wire_point(from, to, step as f32 / WIRE_SAMPLES as f32);
    }
    points
}

/// The distance from `point` to a wire that runs along `path` ([`wire_path_in`]).
pub fn distance_to_path(point: CanvasPoint, path: &[CanvasPoint]) -> f32 {
    path.windows(2)
        .map(|pair| distance_to_segment(point, pair[0], pair[1]))
        .fold(f32::INFINITY, f32::min)
}

/// Whether a wire that runs along `path` ([`wire_path_in`]) may cross `rect`: the box around
/// some piece touches it. Used to cull wires.
pub fn path_touches(path: &[CanvasPoint], rect: &CanvasRect) -> bool {
    path.windows(2)
        .any(|pair| CanvasRect::from_corners(pair[0], pair[1]).intersects(rect))
}

pub(crate) fn distance_to_segment(point: CanvasPoint, start: CanvasPoint, end: CanvasPoint) -> f32 {
    let along = end - start;
    let length_squared = along.x * along.x + along.y * along.y;
    if length_squared <= f32::EPSILON {
        return point.distance(start);
    }
    let offset = point - start;
    let t = ((offset.x * along.x + offset.y * along.y) / length_squared).clamp(0.0, 1.0);
    point.distance(start + along * t)
}
