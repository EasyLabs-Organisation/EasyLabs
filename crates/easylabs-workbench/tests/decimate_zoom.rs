//! Thinning a curve must keep the detail of a part the user zoomed into, also when the
//! nearest point outside the view lies far away.

use easylabs_workbench::decimate;

#[test]
fn a_zoomed_part_after_a_wide_gap_keeps_its_detail() {
    let mut points = vec![(0_u64, 100.0)];
    points.extend((1_000_000..1_001_000).map(|x| (x, if x % 2 == 0 { 1.0 } else { 2.0 })));
    let thinned = decimate(&points, 1_000_000.0..=1_000_999.0, 50);
    assert!(
        thinned.len() >= 50,
        "the 1000 points in view are spread over the buckets: {} points kept",
        thinned.len()
    );
    assert!(thinned.len() <= 100);
    assert_eq!(thinned.first(), Some(&[0.0, 100.0]), "the neighbour stays");
    let inside = thinned
        .iter()
        .filter(|point| (1_000_400.0..1_000_600.0).contains(&point[0]))
        .count();
    assert!(inside > 0, "the middle of the view is not empty");
}
