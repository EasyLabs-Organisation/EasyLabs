//! Thinning a long curve for the screen without losing its peaks.

use easylabs_workbench::decimate;

fn line(count: u64) -> Vec<(u64, f64)> {
    (1..=count).map(|x| (x, 100.0 / x as f64)).collect()
}

/// A noisy curve from a fixed seed (xorshift), so that a failure repeats.
fn noisy(count: u64, seed: u64) -> Vec<(u64, f64)> {
    let mut state = seed | 1;
    (1..=count)
        .map(|x| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (x, (state % 10_000) as f64 / 100.0 - 50.0)
        })
        .collect()
}

fn whole(points: &[(u64, f64)]) -> std::ops::RangeInclusive<f64> {
    0.0..=points.last().map_or(0.0, |(x, _)| *x as f64)
}

fn pairs(points: &[(u64, f64)]) -> Vec<[f64; 2]> {
    points.iter().map(|(x, y)| [*x as f64, *y]).collect()
}

#[test]
fn a_short_curve_is_returned_as_it_is() {
    let points = line(10);
    assert_eq!(decimate(&points, whole(&points), 10), pairs(&points));
    assert_eq!(decimate(&points, whole(&points), 5), pairs(&points));
}

#[test]
fn nothing_gives_nothing() {
    assert!(decimate(&[], 0.0..=10.0, 10).is_empty());
    assert!(decimate(&line(10), 0.0..=10.0, 0).is_empty());
    assert!(
        decimate(&line(10), 5.0..=2.0, 10).is_empty(),
        "a range backwards"
    );
    assert!(decimate(&line(10), f64::NAN..=2.0, 10).is_empty());
}

#[test]
fn a_long_curve_is_cut_down_to_twice_the_buckets_at_most() {
    for buckets in [2, 3, 10, 50, 333] {
        for seed in 1..6 {
            let points = noisy(5_000, seed);
            let thinned = decimate(&points, whole(&points), buckets);
            assert!(
                thinned.len() <= 2 * buckets,
                "{} > {}",
                thinned.len(),
                2 * buckets
            );
            assert!(thinned.len() >= buckets.min(points.len()), "too few points");
        }
    }
}

#[test]
fn the_first_and_the_last_point_stay() {
    for seed in 1..6 {
        let points = noisy(3_000, seed);
        let thinned = decimate(&points, whole(&points), 40);
        assert_eq!(thinned.first(), Some(&[1.0, points[0].1]));
        assert_eq!(thinned.last(), Some(&[3_000.0, points[2_999].1]));
    }
}

#[test]
fn the_highest_and_the_lowest_point_stay() {
    for seed in 1..20 {
        let points = noisy(4_000, seed);
        let thinned = decimate(&points, whole(&points), 25);
        let high = points.iter().map(|(_, y)| *y).fold(f64::MIN, f64::max);
        let low = points.iter().map(|(_, y)| *y).fold(f64::MAX, f64::min);
        assert!(
            thinned.iter().any(|point| point[1] == high),
            "seed {seed}: the peak is gone"
        );
        assert!(
            thinned.iter().any(|point| point[1] == low),
            "seed {seed}: the dip is gone"
        );
    }
}

#[test]
fn a_single_spike_in_a_flat_curve_stays() {
    let mut points: Vec<(u64, f64)> = (1..=10_000).map(|x| (x, 1.0)).collect();
    points[4_999].1 = 99.0;
    points[7_000].1 = -99.0;
    let thinned = decimate(&points, whole(&points), 20);
    assert!(thinned.contains(&[5_000.0, 99.0]));
    assert!(thinned.contains(&[7_001.0, -99.0]));
}

#[test]
fn every_point_returned_is_a_point_of_the_curve_in_order() {
    let points = noisy(2_000, 9);
    let all = pairs(&points);
    let thinned = decimate(&points, whole(&points), 30);
    assert!(thinned.iter().all(|point| all.contains(point)));
    assert!(
        thinned.windows(2).all(|two| two[0][0] < two[1][0]),
        "sorted, no point twice"
    );
}

#[test]
fn only_the_visible_part_is_thinned_with_a_neighbour_on_each_side() {
    let points = line(1_000);
    let thinned = decimate(&points, 400.0..=600.0, 10);
    assert!(thinned.len() <= 20);
    assert_eq!(thinned.first().map(|point| point[0]), Some(399.0));
    assert_eq!(thinned.last().map(|point| point[0]), Some(601.0));
    let inside = decimate(&points, 400.0..=403.0, 100);
    let xs: Vec<f64> = inside.iter().map(|point| point[0]).collect();
    assert_eq!(xs, [399.0, 400.0, 401.0, 402.0, 403.0, 404.0]);
}

#[test]
fn the_edges_of_the_curve_have_no_neighbour_outside() {
    let points = line(100);
    let xs: Vec<f64> = decimate(&points, 0.0..=3.0, 100)
        .iter()
        .map(|point| point[0])
        .collect();
    assert_eq!(xs, [1.0, 2.0, 3.0, 4.0]);
    let xs: Vec<f64> = decimate(&points, 98.0..=500.0, 100)
        .iter()
        .map(|point| point[0])
        .collect();
    assert_eq!(xs, [97.0, 98.0, 99.0, 100.0]);
}

#[test]
fn a_range_between_two_points_gives_the_line_through_it() {
    let points = line(10);
    let xs: Vec<f64> = decimate(&points, 5.2..=5.6, 10)
        .iter()
        .map(|point| point[0])
        .collect();
    assert_eq!(xs, [5.0, 6.0]);
    assert!(
        decimate(&points, 20.0..=30.0, 10).is_empty(),
        "beyond the end"
    );
    assert!(
        decimate(&points, -5.0..=0.5, 10).is_empty(),
        "before the start"
    );
}

#[test]
fn one_bucket_keeps_only_the_ends_and_two_keep_the_peaks() {
    let points = noisy(1_000, 3);
    let one = decimate(&points, whole(&points), 1);
    assert_eq!(one.len(), 2);
    assert_eq!(one[0][0], 1.0);
    assert_eq!(one[1][0], 1_000.0);
    let high = points.iter().map(|(_, y)| *y).fold(f64::MIN, f64::max);
    let low = points.iter().map(|(_, y)| *y).fold(f64::MAX, f64::min);
    let two = decimate(&points, whole(&points), 2);
    assert!(two.len() <= 4);
    assert!(two.iter().any(|point| point[1] == high));
    assert!(two.iter().any(|point| point[1] == low));
}

#[test]
fn a_point_that_is_not_finite_is_left_out() {
    let points = vec![
        (1, 1.0),
        (2, f64::NAN),
        (3, 3.0),
        (4, f64::INFINITY),
        (5, 5.0),
    ];
    let thinned = decimate(&points, 0.0..=10.0, 10);
    let drawn: Vec<f64> = thinned
        .iter()
        .filter(|point| point[1].is_finite())
        .map(|point| point[0])
        .collect();
    assert_eq!(drawn, [1.0, 3.0, 5.0]);
    // Where it was, a mark breaks the line.
    let marks: Vec<f64> = thinned
        .iter()
        .filter(|point| point[1].is_nan())
        .map(|point| point[0])
        .collect();
    assert_eq!(marks, [2.0, 4.0]);
}

#[test]
fn a_million_points_are_thinned_in_one_pass() {
    let points = noisy(1_000_000, 5);
    let started = std::time::Instant::now();
    let thinned = decimate(&points, whole(&points), 500);
    assert!(thinned.len() <= 1_000);
    assert!(
        started.elapsed() < std::time::Duration::from_secs(5),
        "a million points should be thinned at once"
    );
}
