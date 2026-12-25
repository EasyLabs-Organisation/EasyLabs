//! Student's t quantiles, group statistics and Welch's interval, checked against tables and
//! against hand calculations.

use easylabs_compare::{CompareError, describe, student_t_critical, welch};

fn close(found: f64, expected: f64, tolerance: f64) {
    assert!(
        (found - expected).abs() <= tolerance,
        "found {found}, expected {expected} (tolerance {tolerance})"
    );
}

#[test]
fn the_t_quantile_matches_the_tables() {
    // Two-sided intervals; the values are the usual table entries to seven digits, checked
    // against an integration of the density in tests/compare_verdicts.rs.
    let table = [
        (0.95, 1.0, 12.7062047),
        (0.95, 2.0, 4.3026527),
        (0.95, 3.0, 3.1824463),
        (0.95, 4.0, 2.7764451),
        (0.95, 5.0, 2.5705818),
        (0.95, 9.0, 2.2621572),
        (0.95, 10.0, 2.2281389),
        (0.95, 30.0, 2.0422725),
        (0.95, 1000.0, 1.9623391),
        (0.99, 5.0, 4.0321430),
        (0.99, 10.0, 3.1692727),
        (0.90, 10.0, 1.8124611),
    ];
    for (confidence, df, expected) in table {
        let found = student_t_critical(confidence, df).unwrap();
        close(found, expected, 2e-6);
    }
}

#[test]
fn the_t_quantile_matches_the_closed_forms_for_one_and_two_degrees_of_freedom() {
    for confidence in [0.5, 0.8, 0.95, 0.99, 0.999] {
        // One degree of freedom is the Cauchy distribution: t = tan(pi * confidence / 2).
        let cauchy = (std::f64::consts::PI * confidence / 2.0).tan();
        close(
            student_t_critical(confidence, 1.0).unwrap(),
            cauchy,
            1e-9 * cauchy,
        );
        // Two degrees of freedom: t = c * sqrt(2 / (1 - c^2)) with c = confidence.
        let two = confidence * (2.0 / (1.0 - confidence * confidence)).sqrt();
        close(
            student_t_critical(confidence, 2.0).unwrap(),
            two,
            1e-9 * two,
        );
    }
}

#[test]
fn the_t_quantile_works_between_whole_degrees_of_freedom_and_far_into_the_tail() {
    let low = student_t_critical(0.95, 3.0).unwrap();
    let high = student_t_critical(0.95, 2.0).unwrap();
    let between = student_t_critical(0.95, 2.5).unwrap();
    assert!(low < between && between < high);
    let far = student_t_critical(1.0 - 1e-9, 4.0).unwrap();
    assert!(far.is_finite() && far > 100.0);
    close(student_t_critical(0.95, 1.0e6).unwrap(), 1.959964, 1e-5);
}

#[test]
fn a_bad_confidence_or_bad_degrees_of_freedom_are_refused() {
    for confidence in [0.0, 1.0, -0.5, 1.5, f64::NAN, f64::INFINITY] {
        let error = student_t_critical(confidence, 5.0).unwrap_err();
        assert!(
            matches!(error, CompareError::InvalidOption { .. }),
            "{confidence}"
        );
        assert_eq!(error.code(), "EL-CMP-017");
    }
    for df in [0.0, -1.0, f64::NAN, f64::INFINITY] {
        let error = student_t_critical(0.95, df).unwrap_err();
        assert!(matches!(error, CompareError::Statistics { .. }), "{df}");
        assert_eq!(error.code(), "EL-CMP-025");
    }
}

#[test]
fn a_group_of_four_has_mean_spread_and_interval() {
    // Values 1, 2, 3, 4: mean 2.5; squared distances 2.25, .25, .25, 2.25 sum to 5, so the
    // sample variance is 5 / 3 and the standard error is sqrt(5 / 3) / 2.
    let stats = describe(&[1.0, 2.0, 3.0, 4.0], 0.95).unwrap();
    assert_eq!(stats.n, 4);
    assert_eq!(stats.mean, 2.5);
    assert_eq!((stats.min, stats.max), (1.0, 4.0));
    let deviation = (5.0_f64 / 3.0).sqrt();
    close(stats.std_dev.unwrap(), deviation, 1e-12);
    let half = 3.1824463 * deviation / 2.0;
    let interval = stats.interval.unwrap();
    close(interval.low, 2.5 - half, 1e-5);
    close(interval.high, 2.5 + half, 1e-5);
}

#[test]
fn a_single_value_has_no_spread_and_no_interval() {
    let stats = describe(&[0.75], 0.95).unwrap();
    assert_eq!((stats.n, stats.mean), (1, 0.75));
    assert_eq!(stats.std_dev, None);
    assert_eq!(stats.interval, None);
}

#[test]
fn an_empty_group_or_a_value_that_is_not_finite_is_refused() {
    assert_eq!(describe(&[], 0.95).unwrap_err().code(), "EL-CMP-025");
    for bad in [f64::NAN, f64::INFINITY] {
        assert_eq!(
            describe(&[1.0, bad], 0.95).unwrap_err().code(),
            "EL-CMP-024"
        );
    }
}

#[test]
fn welch_separates_clearly_apart_groups() {
    // A = 1.0, 1.1, 0.9 (mean 1, variance .01); B = 2.0, 2.2, 1.8 (mean 2, variance .04).
    // Variance of each mean: .01 / 3 = 1/300 and .04 / 3 = 1/75; together 1/60.
    // Degrees of freedom (Welch-Satterthwaite): (1/60)^2 / ((1/300)^2 / 2 + (1/75)^2 / 2)
    //   = (1/3600) / (17/180000) = 50 / 17.
    let result = welch(&[1.0, 1.1, 0.9], &[2.0, 2.2, 1.8], 0.95).unwrap();
    close(result.difference, 1.0, 1e-12);
    close(result.standard_error, (1.0_f64 / 60.0).sqrt(), 1e-12);
    close(result.degrees_of_freedom, 50.0 / 17.0, 1e-9);
    // The t value for 2.94 degrees of freedom lies between the entries for 3 (3.18) and 2 (4.30).
    let t = (result.interval.high - 1.0) / result.standard_error;
    assert!(t > 3.1824463 && t < 3.40, "t = {t}");
    assert!(result.interval.low > 0.0);
}

#[test]
fn welch_cannot_separate_overlapping_groups() {
    // A = 1.0, 1.2, 0.8 and B = 1.1, 1.3, 0.9: both have variance .04, so the variance of
    // each mean is .04 / 3 and the standard error sqrt(.08 / 3). With equal spread and equal
    // size the degrees of freedom are 2 * (3 - 1) = 4, and t(4) = 2.7764451.
    let result = welch(&[1.0, 1.2, 0.8], &[1.1, 1.3, 0.9], 0.95).unwrap();
    close(result.difference, 0.1, 1e-12);
    close(result.degrees_of_freedom, 4.0, 1e-9);
    let half = 2.7764451 * (0.08_f64 / 3.0).sqrt();
    close(result.interval.low, 0.1 - half, 1e-5);
    close(result.interval.high, 0.1 + half, 1e-5);
    assert!(result.interval.low < 0.0 && result.interval.high > 0.0);
}

#[test]
fn welch_with_no_spread_in_a_group_gives_no_interval() {
    // With a spread of 0 the standard error of that group is 0 and the t interval is not
    // defined; a point interval would claim a certainty nothing has shown.
    for (a, b, group) in [
        (&[1.0, 1.0, 1.0][..], &[2.0, 2.0, 2.0][..], "both groups"),
        (&[1.0, 1.0, 1.0], &[2.0, 2.1, 1.9], "the first group"),
        (&[1.0, 1.1, 0.9], &[2.0, 2.0, 2.0], "the second group"),
    ] {
        let error = welch(a, b, 0.95).unwrap_err();
        assert_eq!(error, CompareError::NoSpread { group });
        assert_eq!(error.code(), "EL-CMP-029");
    }
}

#[test]
fn welch_with_unequal_sizes_weights_each_group_by_its_size() {
    // A = 0, 2 (mean 1, variance 2, n 2); B = 1, 2, 3, 4 (mean 2.5, variance 5 / 3, n 4).
    // Variances of the means: 1 and 5 / 12; together 17 / 12.
    // Degrees of freedom: (17/12)^2 / (1^2 / 1 + (5/12)^2 / 3) = (289/144) / (1 + 25/432)
    //   = (289/144) / (457/432) = 867 / 457.
    let result = welch(&[0.0, 2.0], &[1.0, 2.0, 3.0, 4.0], 0.95).unwrap();
    close(result.difference, 1.5, 1e-12);
    close(result.standard_error, (17.0_f64 / 12.0).sqrt(), 1e-12);
    close(result.degrees_of_freedom, 867.0 / 457.0, 1e-9);
}

#[test]
fn a_higher_confidence_makes_a_wider_interval() {
    let narrow = welch(&[1.0, 1.2, 0.8], &[1.1, 1.3, 0.9], 0.80).unwrap();
    let wide = welch(&[1.0, 1.2, 0.8], &[1.1, 1.3, 0.9], 0.99).unwrap();
    assert!(wide.interval.low < narrow.interval.low);
    assert!(wide.interval.high > narrow.interval.high);
}

#[test]
fn welch_needs_two_values_in_each_group() {
    assert_eq!(
        welch(&[1.0], &[1.0, 2.0], 0.95).unwrap_err().code(),
        "EL-CMP-025"
    );
    assert_eq!(
        welch(&[1.0, 2.0], &[], 0.95).unwrap_err().code(),
        "EL-CMP-025"
    );
}

#[test]
fn welch_survives_a_spread_so_small_that_its_square_vanishes() {
    // Both groups have a variance of 1e-170, so the variance of each mean is about 3e-171
    // and its square, 1e-341, is below the smallest number a float holds. The degrees of
    // freedom are still those of two equal groups of three: 4.
    let result = welch(&[0.0, 1e-85, 2e-85], &[3e-85, 4e-85, 5e-85], 0.95).unwrap();
    close(result.degrees_of_freedom, 4.0, 1e-9);
    assert!(result.interval.low.is_finite() && result.interval.high.is_finite());
}
