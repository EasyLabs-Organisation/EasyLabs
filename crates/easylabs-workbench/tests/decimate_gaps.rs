//! Thinning a curve must not hide a step whose loss is not a number: the line breaks
//! there and the step is named.

use easylabs_workbench::{ThinnedCurve, decimate_segments};

#[test]
fn a_point_that_is_not_finite_breaks_the_line() {
    let points = [
        (1, 1.0),
        (2, f64::NAN),
        (3, 1.0),
        (4, f64::INFINITY),
        (5, 2.0),
    ];
    let thinned = decimate_segments(&points, 0.0..=10.0, 10);
    assert_eq!(
        thinned,
        ThinnedCurve {
            segments: vec![vec![[1.0, 1.0]], vec![[3.0, 1.0]], vec![[5.0, 2.0]]],
            gaps: vec![2, 4],
        }
    );
}

#[test]
fn a_long_curve_with_a_gap_is_broken_there_and_names_it() {
    let mut points: Vec<(u64, f64)> = (1..=10_000).map(|x| (x, 1.0 + (x % 7) as f64)).collect();
    points[4_999].1 = f64::NAN;
    let thinned = decimate_segments(&points, 1.0..=10_000.0, 50);
    assert_eq!(thinned.gaps, vec![5_000]);
    assert_eq!(thinned.segments.len(), 2);
    assert!(thinned.segments[0].iter().all(|point| point[0] < 5_000.0));
    assert!(thinned.segments[1].iter().all(|point| point[0] > 5_000.0));
    let count: usize = thinned.segments.iter().map(Vec::len).sum();
    assert!(count <= 100, "{count}");
}
