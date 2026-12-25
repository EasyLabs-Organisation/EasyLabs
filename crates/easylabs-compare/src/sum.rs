//! Means that keep their precision.
//!
//! Means are formed exactly with [`Exact`] and rounded once, so they do not depend on the
//! order of the values, the mean of negated values is the negated mean, and two means are
//! compared before either is rounded.

use crate::{
    CompareError,
    exact::{Exact, scaled_difference},
};
use std::cmp::Ordering;

/// The arithmetic mean of `values`, the exact sum divided by the count and rounded once:
/// equal values give exactly their value, and the order of the values does not matter at
/// all. Fails for no value or for a value that is not finite.
pub(crate) fn mean(values: &[f64], what: &'static str) -> Result<f64, CompareError> {
    if values.is_empty() {
        return Err(CompareError::Statistics {
            reason: "a mean needs at least one value",
        });
    }
    if values.iter().any(|value| !value.is_finite()) {
        return Err(CompareError::NotFiniteResult { what });
    }
    let sum = Exact::sum(values.iter().copied());
    crate::error::finite(sum.round(&[values.len() as u64]).value, what)
}

/// How the exact means of two non-empty groups of finite values compare, without rounding
/// either mean.
pub(crate) fn compare_means(a: &[f64], b: &[f64]) -> Ordering {
    // The difference is mean(b) - mean(a) times a positive count, exactly.
    scaled_difference(a, b).signum().reverse()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_mean_rounds_once() {
        // 1 + 2^-53 + 2^-106: halfway plus a little, so it rounds up to 1 + 2^-52.
        let u = f64::EPSILON;
        assert_eq!(mean(&[2.0, 2.0, 2.0 * u, u * u], "x").unwrap(), 1.0 + u);
        // Exactly halfway: ties go to the even float, 1.
        assert_eq!(mean(&[2.0, u], "x").unwrap(), 1.0);
        // Cancellation leaves the small part.
        assert_eq!(mean(&[1e100, 3.0, -1e100], "x").unwrap(), 1.0);
        assert_eq!(mean(&[0.1; 10], "x").unwrap(), 0.1);
        assert_eq!(mean(&[f64::MAX, f64::MAX], "x").unwrap(), f64::MAX);
        assert!(mean(&[], "x").is_err());
    }

    #[test]
    fn means_are_compared_without_rounding() {
        let u = f64::EPSILON;
        // Means 1 + u/4 and 1 + u/3 both round to 1.
        let a = [1.0, 1.0, 1.0, 1.0 + u];
        let b = [1.0, 1.0, 1.0 + u];
        assert_eq!(compare_means(&a, &b), Ordering::Less);
        assert_eq!(compare_means(&b, &a), Ordering::Greater);
        assert_eq!(compare_means(&a, &a), Ordering::Equal);
        // Far below the size of the values.
        let (a, b) = ([1e200, 1e-200, 0.0], [1e200, 2e-200, 0.0]);
        assert_eq!(compare_means(&a, &b), Ordering::Less);
    }
}
