//! Exact conversions between the numbers of the script language (`i64` and `f64`) and
//! the `f32` values of tensors, and an exact comparison of a whole number with a float.
//!
//! A conversion gives `None` where it would change a number by more than the rounding of
//! the target type: a whole number the target cannot hold, a finite number that would
//! become infinite, or one that would land in the range below the normal numbers, where
//! `f32` keeps fewer than its 24 significant bits.

use std::cmp::Ordering;

/// `2^63`: the smallest `f64` above every `i64`; `-2^63` is `i64::MIN` exactly.
const TWO_TO_THE_63: f64 = 9_223_372_036_854_775_808.0;

/// `whole` as an `f64`, if `f64` holds it exactly (every whole number up to `2^53` in
/// size, and some above).
pub(crate) fn int_as_f64(whole: i64) -> Option<f64> {
    let float = whole as f64;
    (float as i128 == i128::from(whole)).then_some(float)
}

/// `whole` as an `f32`, if `f32` holds it exactly (every whole number up to `2^24` in
/// size, and some above).
pub(crate) fn int_as_f32(whole: i64) -> Option<f32> {
    let float = whole as f32;
    (float as i128 == i128::from(whole)).then_some(float)
}

/// `number` as an `f32`. A number `f32` holds exactly, an infinity and "not a number"
/// pass unchanged; any other number is rounded to the nearest `f32` if that is a normal
/// number, so it changes by at most half a unit in its 24th significant bit.
pub(crate) fn float_as_f32(number: f64) -> Option<f32> {
    let single = number as f32;
    if number.is_nan() || f64::from(single) == number {
        return Some(single);
    }
    single.is_normal().then_some(single)
}

/// How `whole` compares with `float`, decided without converting either; `None` if
/// `float` is not a number.
pub(crate) fn compare_int_float(whole: i64, float: f64) -> Option<Ordering> {
    if float.is_nan() {
        return None;
    }
    if float >= TWO_TO_THE_63 {
        return Some(Ordering::Less);
    }
    if float < -TWO_TO_THE_63 {
        return Some(Ordering::Greater);
    }
    // Here `-2^63 <= float < 2^63`, so its whole part is an `i64` exactly, and the
    // fraction is exact as well.
    let whole_part = float.trunc();
    match whole.cmp(&(whole_part as i64)) {
        Ordering::Equal => 0.0_f64.partial_cmp(&(float - whole_part)),
        unequal => Some(unequal),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whole_numbers_convert_only_where_they_are_held_exactly() {
        assert_eq!(int_as_f32(16_777_216), Some(16_777_216.0));
        assert_eq!(int_as_f32(16_777_217), None);
        assert_eq!(int_as_f32(1 << 40), Some(1_099_511_627_776.0));
        assert_eq!(int_as_f32(i64::MAX), None);
        assert_eq!(int_as_f32(i64::MIN), Some(-9_223_372_036_854_775_808.0));
        assert_eq!(int_as_f64(1 << 53), Some(9_007_199_254_740_992.0));
        assert_eq!(int_as_f64(9_007_199_254_740_993), None);
        assert_eq!(int_as_f64(i64::MAX), None);
        assert_eq!(int_as_f64(-7), Some(-7.0));
    }

    #[test]
    fn floats_round_only_inside_the_normal_range_of_f32() {
        assert_eq!(float_as_f32(0.1), Some(0.1_f32));
        assert_eq!(float_as_f32(f64::from(f32::MAX)), Some(f32::MAX));
        assert_eq!(float_as_f32(1e40), None);
        assert_eq!(float_as_f32(-1e40), None);
        assert_eq!(float_as_f32(1e-50), None);
        assert_eq!(float_as_f32(1e-40), None);
        assert_eq!(float_as_f32(2.0_f64.powi(-149)), Some(2.0_f32.powi(-149)));
        assert_eq!(float_as_f32(f64::INFINITY), Some(f32::INFINITY));
        assert!(float_as_f32(f64::NAN).is_some_and(f32::is_nan));
        assert_eq!(
            float_as_f32(-0.0).map(f32::to_bits),
            Some((-0.0_f32).to_bits())
        );
    }

    #[test]
    fn a_whole_number_and_a_float_compare_exactly() {
        use Ordering::{Equal, Greater, Less};
        // 2^53 + 1 and 2^53 are different numbers; converted to f64 they would be equal.
        let (above, below) = (9_007_199_254_740_993, 9_007_199_254_740_992.0);
        assert_eq!(compare_int_float(above, below), Some(Greater));
        assert_eq!(compare_int_float(above - 1, below), Some(Equal));
        assert_eq!(compare_int_float(i64::MAX, TWO_TO_THE_63), Some(Less));
        assert_eq!(compare_int_float(i64::MIN, -TWO_TO_THE_63), Some(Equal));
        assert_eq!(
            compare_int_float(i64::MIN, f64::NEG_INFINITY),
            Some(Greater)
        );
        assert_eq!(compare_int_float(3, 3.5), Some(Less));
        assert_eq!(compare_int_float(-3, -3.5), Some(Greater));
        assert_eq!(compare_int_float(0, -0.0), Some(Equal));
        assert_eq!(compare_int_float(1, f64::NAN), None);
    }
}
