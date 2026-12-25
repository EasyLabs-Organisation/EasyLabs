//! Thinning a curve for display without losing a peak.
//!
//! The rule is M4 (Jugel et al., "M4: A Visualization-Oriented Time Series Data
//! Aggregation", VLDB 2014): the points are cut into sections of equal length, and of each
//! section the first, the last, the lowest and the highest point stay. A line drawn through
//! them, one section per column of pixels, looks like the line through every point.

use crate::{CompareError, CurvePoint};

/// The points one section keeps at most: its first, last, lowest and highest point.
const PER_SECTION: usize = 4;

/// Thins `points` to at most `max_points`; see [`LossCurve::thinned`](crate::LossCurve::thinned).
pub(crate) fn thin(
    points: &[CurvePoint],
    max_points: usize,
) -> Result<Vec<CurvePoint>, CompareError> {
    if max_points < PER_SECTION {
        return Err(CompareError::InvalidPointBudget {
            found: max_points,
            minimum: PER_SECTION,
        });
    }
    if points.len() <= max_points {
        return Ok(points.to_vec());
    }
    let sections = max_points / PER_SECTION;
    let (base, extra) = (points.len() / sections, points.len() % sections);
    let mut kept = Vec::with_capacity(PER_SECTION * sections);
    let mut start = 0;
    for section in 0..sections {
        let length = base + usize::from(section < extra);
        let part = &points[start..start + length];
        let (low, high) = extremes(part);
        let mut positions = [0, low, high, length - 1];
        positions.sort_unstable();
        for (index, position) in positions.iter().enumerate() {
            if index == 0 || positions[index - 1] != *position {
                kept.push(part[*position]);
            }
        }
        start += length;
    }
    Ok(kept)
}

/// The positions of the lowest and the highest point of `section`; the first one of equal
/// values. `section` is never empty.
fn extremes(section: &[CurvePoint]) -> (usize, usize) {
    let (mut low, mut high) = (0, 0);
    for (position, point) in section.iter().enumerate() {
        if point.value < section[low].value {
            low = position;
        }
        if point.value > section[high].value {
            high = position;
        }
    }
    (low, high)
}
