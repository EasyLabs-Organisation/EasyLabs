//! Thinning a long curve for the screen without losing its peaks or hiding its gaps.

use std::ops::RangeInclusive;

/// A curve thinned for the screen: the pieces of line to draw and the steps whose value
/// was not a finite number.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ThinnedCurve {
    /// The pieces of the line, each `[step, value]` in order of the step. A step whose
    /// value is not finite ends one piece; the next piece starts after it, so the line is
    /// never drawn across it.
    pub segments: Vec<Vec<[f64; 2]>>,
    /// Steps in the range whose value cannot be drawn (a loss that exploded; on a
    /// logarithmic axis also zero or below), in order, for a mark on the plot. A short part
    /// (at most `2 × buckets` points) names every such step; a long one names the first of
    /// each bucket. So the list never holds more than `2 × buckets` steps.
    pub gaps: Vec<u64>,
}

/// The axis the values are drawn on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ValueAxis {
    /// Values as they are; a value that is not finite cannot be drawn.
    #[default]
    Linear,
    /// The logarithm of the values: zero and below cannot be drawn either, and count as
    /// gaps before the curve is thinned, so the lowest positive value of a bucket stays.
    Log,
}

/// The points of a curve that are worth drawing in `x_range`, as one list.
///
/// The pieces of [`decimate_segments`] one after the other, with a point `[step, NaN]`
/// between two pieces at the first step that could not be drawn: a plot that draws one
/// line through the list must break it at a point that is not finite, so the line never
/// hides a gap. Apart from these marks, at most `2 × buckets` points.
pub fn decimate(
    points: &[(u64, f64)],
    x_range: RangeInclusive<f64>,
    buckets: usize,
) -> Vec<[f64; 2]> {
    flat(
        points,
        &decimate_segments(points, x_range, buckets),
        ValueAxis::Linear,
    )
}

/// [`decimate`] for values drawn on `axis`.
pub fn decimate_on(
    points: &[(u64, f64)],
    x_range: RangeInclusive<f64>,
    buckets: usize,
    axis: ValueAxis,
) -> Vec<[f64; 2]> {
    flat(
        points,
        &decimate_segments_on(points, x_range, buckets, axis),
        axis,
    )
}

/// The pieces of `thinned` one after the other, with a mark `[step, NaN]` between two of
/// them at the first step between them that cannot be drawn on `axis`.
fn flat(points: &[(u64, f64)], thinned: &ThinnedCurve, axis: ValueAxis) -> Vec<[f64; 2]> {
    let mut all: Vec<[f64; 2]> = Vec::new();
    for segment in &thinned.segments {
        if let (Some(before), Some(after)) = (all.last(), segment.first()) {
            let (from, to) = (before[0], after[0]);
            // Only the points between the two pieces are looked at: the pieces are in order,
            // so every point is looked at once in all.
            let after_before = points.partition_point(|(x, _)| (*x as f64) <= from);
            let gap = points[after_before..]
                .iter()
                .take_while(|(x, _)| (*x as f64) < to)
                .find(|(_, value)| !drawable(*value, axis))
                .map_or(from, |(x, _)| *x as f64);
            all.push([gap, f64::NAN]);
        }
        all.extend(segment.iter().copied());
    }
    all
}

/// Whether `value` can be drawn on `axis`.
fn drawable(value: f64, axis: ValueAxis) -> bool {
    value.is_finite() && (axis == ValueAxis::Linear || value > 0.0)
}

/// [`decimate_segments`] for values drawn on `axis`: on a logarithmic axis, zero and below
/// count as gaps, before the curve is thinned.
pub fn decimate_segments_on(
    points: &[(u64, f64)],
    x_range: RangeInclusive<f64>,
    buckets: usize,
    axis: ValueAxis,
) -> ThinnedCurve {
    match axis {
        ValueAxis::Linear => decimate_segments(points, x_range, buckets),
        ValueAxis::Log => {
            // Only the part that is looked at is copied: what lies in the range and the
            // nearest point on each side of it.
            let (start, end) = (*x_range.start(), *x_range.end());
            if start.is_nan() || end.is_nan() || start > end {
                return ThinnedCurve::default();
            }
            let first_inside = points.partition_point(|(x, _)| (*x as f64) < start);
            let after_inside = points.partition_point(|(x, _)| (*x as f64) <= end);
            let near =
                &points[first_inside.saturating_sub(1)..(after_inside + 1).min(points.len())];
            let drawn: Vec<(u64, f64)> = near
                .iter()
                .map(|(x, value)| (*x, if *value > 0.0 { *value } else { f64::NAN }))
                .collect();
            decimate_segments(&drawn, x_range, buckets)
        }
    }
}

/// The points of a curve that are worth drawing in `x_range`, at most `2 × buckets` of them,
/// in pieces that break where a value is not finite.
///
/// `points` are `(step, value)` in order of the step, as [`RunView::points`](crate::RunView::points)
/// gives them. Only what lies in the range is looked at, plus the nearest point on each side
/// of it, so a line that runs out of the view still reaches its edge; a range between two
/// points gives those two. A curve that has no more than `2 × buckets` points in this part
/// is returned as it is. A longer one is cut into `buckets - 1` equal parts of the range
/// (of the steps in view, not of the neighbours outside it, so that a far neighbour does
/// not squeeze the view into one part), and each part gives its lowest and its highest
/// point; the first and the last point always stay. The lowest and highest point of the
/// whole part therefore always stay, too, from two buckets on (one bucket keeps only the
/// two ends, none gives nothing). A point that is not finite is never drawn: it splits the
/// line and is named in [`ThinnedCurve::gaps`]. One pass, no sorting of the curve.
pub fn decimate_segments(
    points: &[(u64, f64)],
    x_range: RangeInclusive<f64>,
    buckets: usize,
) -> ThinnedCurve {
    let (start, end) = (*x_range.start(), *x_range.end());
    if buckets == 0 || start.is_nan() || end.is_nan() || start > end {
        return ThinnedCurve::default();
    }
    let first_inside = points.partition_point(|(x, _)| (*x as f64) < start);
    let after_inside = points.partition_point(|(x, _)| (*x as f64) <= end);
    let part = if first_inside == after_inside {
        if first_inside == 0 || first_inside == points.len() {
            return ThinnedCurve::default();
        }
        &points[first_inside - 1..=first_inside]
    } else {
        &points[first_inside.saturating_sub(1)..(after_inside + 1).min(points.len())]
    };
    let in_view = |x: u64| (start..=end).contains(&(x as f64));
    let not_finite: Vec<usize> = part
        .iter()
        .enumerate()
        .filter(|(_, point)| !point.1.is_finite())
        .map(|(at, _)| at)
        .collect();
    let (kept, gaps) = if part.len() <= buckets.saturating_mul(2) {
        let kept = (0..part.len())
            .filter(|&at| part[at].1.is_finite())
            .collect();
        let gaps = not_finite
            .iter()
            .map(|&at| part[at].0)
            .filter(|&x| in_view(x))
            .collect();
        (kept, gaps)
    } else {
        thin_long_part(part, start, end, buckets)
    };
    ThinnedCurve {
        segments: split_at_gaps(part, &kept, &not_finite),
        gaps,
    }
}

/// The places of the points kept of a long part and the gaps named, bucket by bucket.
fn thin_long_part(
    part: &[(u64, f64)],
    start: f64,
    end: f64,
    buckets: usize,
) -> (Vec<usize>, Vec<u64>) {
    let in_view = |x: u64| (start..=end).contains(&(x as f64));
    let inner = buckets - 1;
    let finite = |at: &usize| part[*at].1.is_finite();
    let first = (0..part.len()).find(finite);
    let last = (0..part.len()).rev().find(finite);
    let mut kept: Vec<usize> = first.into_iter().chain(last).collect();
    let mut gap_of_bucket: Vec<Option<u64>> = vec![None; inner.max(1)];
    if inner > 0 {
        // The buckets cover the steps in view that have a value, never the neighbours.
        let low_x = first.map_or(start, |at| (part[at].0 as f64).max(start));
        let high_x = last.map_or(end, |at| (part[at].0 as f64).min(end));
        let scale = if high_x > low_x {
            inner as f64 / (high_x - low_x)
        } else {
            0.0
        };
        let bucket_of = |x: u64| (((x as f64 - low_x) * scale) as usize).min(inner - 1);
        let mut lowest: Vec<Option<usize>> = vec![None; inner];
        let mut highest: Vec<Option<usize>> = vec![None; inner];
        for (at, point) in part.iter().enumerate() {
            if !in_view(point.0) {
                continue;
            }
            let bucket = bucket_of(point.0);
            if !point.1.is_finite() {
                gap_of_bucket[bucket].get_or_insert(point.0);
                continue;
            }
            if lowest[bucket].is_none_or(|low| point.1 < part[low].1) {
                lowest[bucket] = Some(at);
            }
            if highest[bucket].is_none_or(|high| point.1 > part[high].1) {
                highest[bucket] = Some(at);
            }
        }
        kept.extend(lowest.into_iter().flatten());
        kept.extend(highest.into_iter().flatten());
    } else if let Some(gap) = part
        .iter()
        .find(|point| !point.1.is_finite() && in_view(point.0))
    {
        gap_of_bucket[0] = Some(gap.0);
    }
    kept.sort_unstable();
    kept.dedup();
    (kept, gap_of_bucket.into_iter().flatten().collect())
}

/// The kept points of `part` as pieces of line, a new piece after every point that is not
/// finite.
fn split_at_gaps(part: &[(u64, f64)], kept: &[usize], not_finite: &[usize]) -> Vec<Vec<[f64; 2]>> {
    let mut segments: Vec<Vec<[f64; 2]>> = Vec::new();
    let mut previous: Option<usize> = None;
    for &at in kept {
        let gap_between = previous.is_some_and(|before| {
            let next_gap = not_finite.partition_point(|&gap| gap <= before);
            not_finite.get(next_gap).is_some_and(|&gap| gap < at)
        });
        if previous.is_none() || gap_between {
            segments.push(Vec::new());
        }
        if let Some(segment) = segments.last_mut() {
            segment.push([part[at].0 as f64, part[at].1]);
        }
        previous = Some(at);
    }
    segments
}
