//! Loss curves: reading values between points, smoothing and thinning, checked by hand.

use easylabs_compare::{CompareError, CurvePoint, LossCurve, Smoothing};

fn curve(values: &[f64]) -> LossCurve {
    let points = values
        .iter()
        .enumerate()
        .map(|(index, value)| CurvePoint {
            step: index as u64 + 1,
            value: *value,
        })
        .collect();
    LossCurve::new(points).unwrap()
}

fn values(curve: &LossCurve) -> Vec<f64> {
    curve.points().iter().map(|point| point.value).collect()
}

fn steps(curve: &LossCurve) -> Vec<u64> {
    curve.points().iter().map(|point| point.step).collect()
}

#[test]
fn a_curve_needs_finite_values_on_rising_steps() {
    let point = |step, value| CurvePoint { step, value };
    let cases = [
        vec![point(1, 1.0), point(1, 2.0)],
        vec![point(2, 1.0), point(1, 2.0)],
        vec![point(1, f64::NAN)],
        vec![point(1, 1.0), point(2, f64::INFINITY)],
    ];
    for points in cases {
        let error = LossCurve::new(points).unwrap_err();
        assert!(
            matches!(error, CompareError::InvalidCurve { .. }),
            "{error}"
        );
        assert_eq!(error.code(), "EL-CMP-016");
    }
    assert!(LossCurve::new(Vec::new()).unwrap().points().is_empty());
}

#[test]
fn values_between_points_are_read_by_a_straight_line() {
    let curve = LossCurve::new(vec![
        CurvePoint {
            step: 10,
            value: 3.0,
        },
        CurvePoint {
            step: 20,
            value: 2.0,
        },
        CurvePoint {
            step: 40,
            value: 0.0,
        },
    ])
    .unwrap();
    let exact = curve.value_at(10).unwrap();
    assert_eq!((exact.value, exact.exact), (3.0, true));
    let between = curve.value_at(30).unwrap();
    assert_eq!((between.value, between.exact), (1.0, false));
    assert!(curve.value_at(9).is_none());
    assert!(curve.value_at(41).is_none());
}

#[test]
fn the_area_is_the_sum_of_trapezoids() {
    let curve = LossCurve::new(vec![
        CurvePoint {
            step: 10,
            value: 3.0,
        },
        CurvePoint {
            step: 20,
            value: 2.0,
        },
        CurvePoint {
            step: 40,
            value: 0.0,
        },
    ])
    .unwrap();
    // 10..20: (3 + 2) / 2 * 10 = 25;  20..40: (2 + 0) / 2 * 20 = 20.
    assert_eq!(curve.area(10, 40), Some(45.0));
    // value at 15 = 2.5, at 30 = 1.0; 15..20: (2.5 + 2) / 2 * 5 = 11.25; 20..30: (2 + 1) / 2 * 10 = 15.
    assert_eq!(curve.area(15, 30), Some(26.25));
    assert_eq!(curve.area(30, 30), None);
    assert_eq!(curve.area(30, 20), None);
    assert_eq!(curve.area(5, 30), None);
    assert_eq!(curve.area(10, 41), None);
}

#[test]
fn the_minimum_is_the_first_lowest_point() {
    let best = curve(&[3.0, 1.0, 2.0, 1.0]).minimum().unwrap();
    assert_eq!((best.step, best.value), (2, 1.0));
    assert!(curve(&[]).minimum().is_none());
}

#[test]
fn a_moving_average_looks_back_over_its_window() {
    let smoothed = curve(&[1.0, 2.0, 3.0, 4.0, 5.0])
        .smoothed(&Smoothing::MovingAverage { window: 3 })
        .unwrap();
    // 1;  (1+2)/2;  (1+2+3)/3;  (2+3+4)/3;  (3+4+5)/3
    assert_eq!(values(&smoothed), [1.0, 1.5, 2.0, 3.0, 4.0]);
    assert_eq!(steps(&smoothed), [1, 2, 3, 4, 5]);
}

#[test]
fn a_window_of_one_changes_nothing_and_a_wide_window_is_the_running_mean() {
    let original = curve(&[1.0, 2.0, 3.0, 4.0, 5.0]);
    let same = original
        .smoothed(&Smoothing::MovingAverage { window: 1 })
        .unwrap();
    assert_eq!(same, original);
    let wide = original
        .smoothed(&Smoothing::MovingAverage { window: 100 })
        .unwrap();
    assert_eq!(values(&wide), [1.0, 1.5, 2.0, 2.5, 3.0]);
}

#[test]
fn a_moving_average_spreads_a_spike_over_its_window() {
    let smoothed = curve(&[0.0, 0.0, 9.0, 0.0, 0.0])
        .smoothed(&Smoothing::MovingAverage { window: 3 })
        .unwrap();
    assert_eq!(values(&smoothed), [0.0, 0.0, 3.0, 3.0, 3.0]);
}

#[test]
fn an_exponential_average_weighs_the_newest_value_by_two_over_span_plus_one() {
    // span 3: alpha = 2 / (3 + 1) = 0.5, so a value one step older weighs half as much.
    // The mean of the values so far with weights 1, 1/2, 1/4, ... from the newest back:
    //   s1 = 1;  s2 = (2 + 1/2) / (3/2) = 5/3;  s3 = (3 + 2/2 + 1/4) / (7/4) = 17/7;
    //   s4 = (4 + 3/2 + 2/4 + 1/8) / (15/8) = 49/15;
    //   s5 = (5 + 4/2 + 3/4 + 2/8 + 1/16) / (31/16) = 129/31.
    // The newest value weighs 1 / (1 + 1/2 + ...), which falls toward alpha = 1/2.
    let smoothed = curve(&[1.0, 2.0, 3.0, 4.0, 5.0])
        .smoothed(&Smoothing::Exponential { span: 3 })
        .unwrap();
    let expected = [1.0, 5.0 / 3.0, 17.0 / 7.0, 49.0 / 15.0, 129.0 / 31.0];
    for (found, wanted) in values(&smoothed).iter().zip(expected) {
        assert!((found - wanted).abs() <= 1e-12, "{found} against {wanted}");
    }
    let same = curve(&[1.0, 2.0, 3.0])
        .smoothed(&Smoothing::Exponential { span: 1 })
        .unwrap();
    assert_eq!(values(&same), [1.0, 2.0, 3.0]);
}

#[test]
fn no_smoothing_returns_the_curve_unchanged() {
    let original = curve(&[4.0, 1.0, 3.0]);
    assert_eq!(original.smoothed(&Smoothing::None).unwrap(), original);
}

#[test]
fn a_window_or_span_of_zero_is_refused() {
    for smoothing in [
        Smoothing::MovingAverage { window: 0 },
        Smoothing::Exponential { span: 0 },
    ] {
        let error = curve(&[1.0, 2.0]).smoothed(&smoothing).unwrap_err();
        assert!(matches!(error, CompareError::InvalidSmoothing { .. }));
        assert_eq!(error.code(), "EL-CMP-014");
    }
}

#[test]
fn a_sum_beyond_the_largest_float_is_no_infinity() {
    // The sum of the window is exact, so the mean of the largest floats is the largest
    // float, not an infinity and not an error.
    let smoothed = curve(&[f64::MAX, f64::MAX, f64::MAX])
        .smoothed(&Smoothing::MovingAverage { window: 3 })
        .unwrap();
    assert_eq!(values(&smoothed), [f64::MAX; 3]);
}

#[test]
fn thinning_keeps_the_ends_and_the_lowest_and_highest_point_of_each_section() {
    // Ten points, a budget of 6: 6 / 4 = 1 section of all ten points. Its first point is
    // 5 (step 1), its highest 9 (step 3), its lowest and last 1 (step 10).
    let thinned = curve(&[5.0, 3.0, 9.0, 4.0, 4.0, 2.0, 8.0, 6.0, 7.0, 1.0])
        .thinned(6)
        .unwrap();
    assert_eq!(steps(&thinned), [1, 3, 10]);
    assert_eq!(values(&thinned), [5.0, 9.0, 1.0]);
}

#[test]
fn thinning_leaves_a_short_curve_alone() {
    let original = curve(&[5.0, 3.0, 9.0, 4.0]);
    assert_eq!(original.thinned(4).unwrap(), original);
    assert_eq!(original.thinned(1000).unwrap(), original);
}

#[test]
fn equal_values_give_the_first_and_last_point_of_each_section() {
    // Of equal values the first is the lowest and the highest, so a flat section keeps its
    // first and its last point. A budget of 6 gives one section of ten, 8 two of five.
    let flat = curve(&[1.0; 10]);
    assert_eq!(steps(&flat.thinned(6).unwrap()), [1, 10]);
    assert_eq!(steps(&flat.thinned(8).unwrap()), [1, 5, 6, 10]);
}

#[test]
fn thinning_loses_no_spike() {
    let mut data: Vec<f64> = (0..10_000)
        .map(|index| 2.0 + (index as f64 * 0.37).sin() * 0.1)
        .collect();
    data[4321] = 1_000_000.0;
    data[7777] = -5.0;
    let original = curve(&data);
    for budget in [4, 5, 10, 100, 999, 9_999] {
        let thinned = original.thinned(budget).unwrap();
        assert!(thinned.points().len() <= budget, "budget {budget}");
        let kept = values(&thinned);
        assert!(
            kept.contains(&1_000_000.0),
            "budget {budget}: the peak is lost"
        );
        assert!(kept.contains(&-5.0), "budget {budget}: the dip is lost");
        assert_eq!(thinned.points().first(), original.points().first());
        assert_eq!(thinned.points().last(), original.points().last());
        assert!(steps(&thinned).windows(2).all(|pair| pair[0] < pair[1]));
    }
}

#[test]
fn thinning_keeps_the_global_extremes_of_irregular_data() {
    let mut state = 12_345_u64;
    let data: Vec<f64> = (0..2_345)
        .map(|_| {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            (state >> 33) as f64 / 1_000.0
        })
        .collect();
    let (low, high) = data
        .iter()
        .fold((f64::MAX, f64::MIN), |(low, high), value| {
            (low.min(*value), high.max(*value))
        });
    for budget in [4, 7, 50, 333] {
        let kept = values(&curve(&data).thinned(budget).unwrap());
        assert!(
            kept.contains(&low) && kept.contains(&high),
            "budget {budget}"
        );
    }
}

#[test]
fn a_budget_below_four_is_refused() {
    for budget in [0, 1, 2, 3] {
        let error = curve(&[1.0, 2.0, 3.0, 4.0, 5.0])
            .thinned(budget)
            .unwrap_err();
        assert!(matches!(error, CompareError::InvalidPointBudget { .. }));
        assert_eq!(error.code(), "EL-CMP-015");
    }
}

#[test]
fn thinning_keeps_the_first_last_lowest_and_highest_point_of_each_section() {
    // The M4 rule for drawing a polyline with few points (Jugel et al., "M4: A
    // Visualization-Oriented Time Series Data Aggregation", VLDB 2014): the points are cut
    // into budget / 4 sections of equal length, and of each section the first, the last,
    // the lowest and the highest point stay, in the order of their steps.
    // Ten points and a budget of 8: two sections of five.
    //   steps 1..5 hold 5, 3, 9, 4, 4: first 1, lowest 2, highest 3, last 5
    //   steps 6..10 hold 2, 8, 6, 7, 1: first 6, highest 7, lowest and last 10
    let thinned = curve(&[5.0, 3.0, 9.0, 4.0, 4.0, 2.0, 8.0, 6.0, 7.0, 1.0])
        .thinned(8)
        .unwrap();
    assert_eq!(steps(&thinned), [1, 2, 3, 5, 6, 7, 10]);
    assert_eq!(values(&thinned), [5.0, 3.0, 9.0, 4.0, 2.0, 8.0, 1.0]);
}

#[test]
fn an_exponential_average_has_no_bias_toward_its_first_value() {
    // Every smoothed value is the weighted mean of the values so far with weights
    // (1 - alpha)^age, alpha = 2 / (span + 1); this is the "adjusted" exponentially
    // weighted mean of pandas (`ewm(span, adjust=True)`), the same as Adam's bias
    // correction. Span 3, alpha 1/2, values 2, 6, 0:
    //   2;  (0.5 * 2 + 6) / 1.5 = 14/3;  (0.25 * 2 + 0.5 * 6 + 0) / 1.75 = 2.
    let smoothed = curve(&[2.0, 6.0, 0.0])
        .smoothed(&Smoothing::Exponential { span: 3 })
        .unwrap();
    let expected = [2.0, 14.0 / 3.0, 2.0];
    for (found, wanted) in values(&smoothed).iter().zip(expected) {
        assert!((found - wanted).abs() <= 1e-12, "{found} against {wanted}");
    }
}
