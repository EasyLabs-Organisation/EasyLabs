//! The user's size setting.

use easylabs_theme::{Scale, ThemeError};

#[test]
fn the_bounds_are_75_and_200_percent() {
    assert_eq!(Scale::MIN, 75);
    assert_eq!(Scale::MAX, 200);
}

#[test]
fn the_bounds_themselves_are_accepted() {
    assert_eq!(Scale::new(75).unwrap().percent(), 75);
    assert_eq!(Scale::new(100).unwrap().percent(), 100);
    assert_eq!(Scale::new(200).unwrap().percent(), 200);
}

#[test]
fn values_outside_the_bounds_are_refused_with_code_003() {
    for percent in [0, 1, 74, 201, 1_000, u16::MAX] {
        let error = Scale::new(percent).unwrap_err();
        assert_eq!(
            error,
            ThemeError::ScaleOutOfRange {
                percent,
                min: Scale::MIN,
                max: Scale::MAX
            }
        );
        assert_eq!(error.code(), "EL-THEME-003");
    }
}

#[test]
fn the_default_is_100_percent() {
    assert_eq!(Scale::default(), Scale::new(100).unwrap());
    assert_eq!(Scale::default().factor(), 1.0);
}

#[test]
fn a_scale_multiplies_sizes() {
    assert_eq!(Scale::new(150).unwrap().factor(), 1.5);
    assert_eq!(Scale::new(200).unwrap().apply(24.0), 48.0);
    assert_eq!(Scale::new(75).unwrap().apply(32.0), 24.0);
    assert_eq!(Scale::default().apply(13.5), 13.5);
}
