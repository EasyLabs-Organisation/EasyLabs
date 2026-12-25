//! Whatever the curve, the range and the number of buckets, a thinned curve never draws a
//! line across a value that cannot be drawn, in its flat form as in its pieces; it keeps the
//! lowest and the highest value that can be drawn; it names no more gaps than it may keep
//! points. On a logarithmic axis a value of zero or below cannot be drawn and counts as a
//! gap, so the lowest positive value stays.

use easylabs_workbench::{
    ValueAxis, decimate, decimate_on, decimate_segments, decimate_segments_on,
};

/// A small generator of numbers, the same in every run.
struct Numbers(u64);

impl Numbers {
    fn next(&mut self, below: u64) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) % below
    }
}

/// A curve with steps that are not always next to each other and values of every kind.
fn curve(numbers: &mut Numbers) -> Vec<(u64, f64)> {
    let length = numbers.next(80) + 1;
    let mut x = 0;
    (0..length)
        .map(|_| {
            x += 1 + numbers.next(3);
            let value = match numbers.next(12) {
                0 => f64::NAN,
                1 => f64::INFINITY,
                2 => -1.0,
                3 => 0.0,
                _ => (numbers.next(1_000) as f64 + 1.0) / 100.0,
            };
            (x, value)
        })
        .collect()
}

/// A curve, the start and end of the range looked at, and the number of buckets.
type Case = (Vec<(u64, f64)>, f64, f64, usize);

fn cases() -> Vec<Case> {
    let mut numbers = Numbers(20_261_220);
    (0..3_000)
        .map(|_| {
            let points = curve(&mut numbers);
            let last = points.last().map_or(1, |point| point.0) as f64;
            let a = numbers.next(last as u64 + 3) as f64;
            let b = numbers.next(last as u64 + 3) as f64;
            let buckets = numbers.next(9) as usize;
            (points, a.min(b), a.max(b), buckets)
        })
        .collect()
}

/// Whether a point of `points` lies strictly between the steps `a` and `b` and cannot be
/// drawn.
fn gap_between(points: &[(u64, f64)], a: f64, b: f64, drawable: impl Fn(f64) -> bool) -> bool {
    points
        .iter()
        .any(|(x, value)| (*x as f64) > a && (*x as f64) < b && !drawable(*value))
}

#[test]
fn the_flat_form_never_draws_across_a_gap() {
    for (points, start, end, buckets) in cases() {
        let flat = decimate(&points, start..=end, buckets);
        for two in flat.windows(2) {
            let (a, b) = (two[0], two[1]);
            if a[1].is_finite() && b[1].is_finite() {
                assert!(
                    !gap_between(&points, a[0], b[0], f64::is_finite),
                    "{points:?} in {start}..={end}, {buckets} buckets: a line from {a:?} to {b:?} \
                     crosses a gap: {flat:?}"
                );
            }
        }
    }
}

#[test]
fn the_pieces_never_cross_a_gap_and_the_marks_stay_within_bounds() {
    for (points, start, end, buckets) in cases() {
        let thinned = decimate_segments(&points, start..=end, buckets);
        for segment in &thinned.segments {
            for two in segment.windows(2) {
                assert!(!gap_between(&points, two[0][0], two[1][0], f64::is_finite));
            }
        }
        assert!(
            thinned.gaps.len() <= 2 * buckets,
            "{} gap marks for {buckets} buckets",
            thinned.gaps.len()
        );
    }
}

fn drawable(value: f64, axis: ValueAxis) -> bool {
    value.is_finite() && (axis == ValueAxis::Linear || value > 0.0)
}

#[test]
fn on_either_axis_only_drawable_values_are_drawn_never_across_a_gap_and_the_extremes_stay() {
    for axis in [ValueAxis::Linear, ValueAxis::Log] {
        for (points, start, end, buckets) in cases() {
            let can = |value: f64| drawable(value, axis);
            let thinned = decimate_segments_on(&points, start..=end, buckets, axis);
            let drawn: Vec<[f64; 2]> = thinned.segments.iter().flatten().copied().collect();
            assert!(
                drawn.iter().all(|point| can(point[1])),
                "{axis:?} {points:?}: {drawn:?}"
            );
            for segment in &thinned.segments {
                for two in segment.windows(2) {
                    assert!(
                        !gap_between(&points, two[0][0], two[1][0], can),
                        "{axis:?} {points:?} in {start}..={end}: {two:?}"
                    );
                }
            }
            let flat = decimate_on(&points, start..=end, buckets, axis);
            for two in flat.windows(2) {
                if two[0][1].is_finite() && two[1][1].is_finite() {
                    assert!(
                        !gap_between(&points, two[0][0], two[1][0], can),
                        "{axis:?} flat"
                    );
                }
            }
            assert!(thinned.gaps.len() <= 2 * buckets);
            if buckets >= 2 {
                let in_view: Vec<f64> = points
                    .iter()
                    .filter(|(x, value)| (start..=end).contains(&(*x as f64)) && can(*value))
                    .map(|(_, value)| *value)
                    .collect();
                for extreme in [
                    in_view.iter().copied().reduce(f64::min),
                    in_view.iter().copied().reduce(f64::max),
                ]
                .into_iter()
                .flatten()
                {
                    assert!(
                        drawn.iter().any(|point| point[1] == extreme),
                        "{axis:?} {points:?} in {start}..={end}, {buckets} buckets: \
                         {extreme} is missing from {drawn:?}"
                    );
                }
            }
        }
    }
}

#[test]
fn on_a_log_axis_the_lowest_positive_value_stays() {
    let points = [(1, 3.0), (2, -1.0), (3, 0.01), (4, 9.0), (5, 2.0)];
    let thinned = decimate_segments_on(&points, 1.0..=5.0, 2, ValueAxis::Log);
    let drawn: Vec<f64> = thinned
        .segments
        .iter()
        .flatten()
        .map(|point| point[1])
        .collect();
    assert!(drawn.contains(&0.01), "{drawn:?}");
    assert!(!drawn.contains(&-1.0));
    assert_eq!(thinned.gaps, [2]);
}

#[test]
fn the_flat_form_marks_the_first_gap_between_two_pieces_and_the_log_axis_looks_at_the_range_only() {
    for axis in [ValueAxis::Linear, ValueAxis::Log] {
        for (points, start, end, buckets) in cases() {
            let can = |value: f64| drawable(value, axis);
            // On a logarithmic axis the result is the same as thinning the whole curve
            // with every value that cannot be drawn made a gap first.
            let thinned = decimate_segments_on(&points, start..=end, buckets, axis);
            let whole: Vec<(u64, f64)> = points
                .iter()
                .map(|(x, value)| (*x, if can(*value) { *value } else { f64::NAN }))
                .collect();
            let expected = decimate_segments(&whole, start..=end, buckets);
            assert_eq!(
                format!("{thinned:?}"),
                format!("{expected:?}"),
                "{axis:?} {points:?} in {start}..={end}, {buckets} buckets"
            );
            // Between two pieces the mark stands at the first step that cannot be drawn.
            let flat = decimate_on(&points, start..=end, buckets, axis);
            let mut pieces = thinned.segments.iter();
            let mut before = pieces.next().and_then(|piece| piece.last().copied());
            let mut at = before.map_or(0, |_| thinned.segments[0].len());
            for piece in pieces {
                let (Some(last), Some(first)) = (before, piece.first()) else {
                    continue;
                };
                let mark = flat[at];
                assert!(mark[1].is_nan(), "{axis:?}: no mark at {at} in {flat:?}");
                let first_gap = points
                    .iter()
                    .find(|(x, value)| {
                        (*x as f64) > last[0] && (*x as f64) < first[0] && !can(*value)
                    })
                    .map_or(last[0], |(x, _)| *x as f64);
                assert_eq!(mark[0], first_gap, "{axis:?} {points:?}: {flat:?}");
                at += 1 + piece.len();
                before = piece.last().copied();
            }
            assert_eq!(at, flat.len(), "{axis:?}: {flat:?}");
        }
    }
}

#[test]
fn a_curve_with_a_gap_at_every_other_step_gives_one_mark_per_break() {
    let points: Vec<(u64, f64)> = (1..=100_000_u64)
        .map(|x| (x, if x % 2 == 0 { f64::NAN } else { 1.0 / x as f64 }))
        .collect();
    let flat = decimate(&points, 1.0..=100_000.0, 500);
    let marks: Vec<f64> = flat
        .iter()
        .filter(|point| point[1].is_nan())
        .map(|point| point[0])
        .collect();
    for two in flat.windows(2) {
        if two[1][1].is_nan() {
            // The mark is the step right after the point before it: the first gap.
            assert_eq!(two[1][0], two[0][0] + 1.0, "{two:?}");
        }
    }
    assert!(!marks.is_empty());
    assert!(flat.len() - marks.len() <= 2 * 500);
}
