//! Mean, spread and interval of a group of values, and the interval for the difference of
//! two groups: Welch's for independent groups, the paired t interval for pairs.
//!
//! Why Welch's t interval. The groups of this crate are scores of runs that differ only in
//! their seed, so there are few of them: 3 to 10 per variant. Welch's interval needs no
//! equal spread in the two groups (a variant that changes the learning rate often changes
//! the spread too) and no equal group sizes, and it widens correctly with few runs through
//! the t quantile at the Welch-Satterthwaite degrees of freedom. A rank test or a
//! permutation test needs no normal shape, but with 3 runs per variant even the most
//! extreme outcome has a two-sided p value of 0.1, so such a test can never speak at the
//! usual level; a bootstrap interval covers too little below about 10 runs. The price of
//! Welch's interval is the assumption that the means are roughly normal; with so few runs
//! that cannot be checked, and the report says so. When the runs of two variants come in
//! pairs that share what the seed decides, the differences within the pairs are the sample
//! and the paired t interval applies instead.
//!
//! Numbers. Every mean, every difference of means and every difference within a pair is
//! computed exactly and rounded once ([`crate::exact`]), so no result depends on the order of
//! the values, swapping two groups only changes the sign of their difference, and two groups
//! that differ far below the size of their values are told apart. The values may be given
//! exactly as whole numbers over one common divisor ([`Fractions`]), as the scores of runs
//! are; then nothing is rounded before the result either. The spread comes from the exact
//! sum of the squared deviations from the exact mean and is within 2^-52 of the exact
//! spread, relative, before it is rounded to the float that is shown; that float is within
//! 2^-50 of the exact spread where it is a normal float and within 2^-1074 below that, so a
//! spread below the smallest float shows as 0. Means, spreads and intervals are carried as
//! a float times a power of two of its own, so none of them overflows or underflows on the
//! way, and whether an interval excludes 0 is decided in the unit of the larger of its
//! centre and its half width, so scaling all values by a power of two never changes it; the
//! only number that is not exact is the t quantile, good to about 1e-10 relative, so an
//! interval whose end lies within a relative 1e-8 of 0 is reported as [`Side::Border`] and
//! not judged, and an interval on one side of 0 whose end rounds to 0 as a float is not
//! judged either ([`Side::Unshown`]). A group of equal values has exactly that value as its
//! mean and a spread of exactly 0. A spread of 0 gives no interval: the t interval is not
//! defined then, and an interval of width 0 would claim a certainty nothing has shown; a
//! standard error too small for a float is refused for the same reason.

use crate::{
    CompareError, Correction, Estimate, Method,
    error::finite,
    exact::{Exact, Fractions, deviation, scaled_difference_of, times_power},
    student_t_critical,
};
use serde::{Deserialize, Serialize};
use std::cmp::Ordering;

/// An interval of numbers.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Interval {
    /// The lower end.
    pub low: f64,
    /// The upper end.
    pub high: f64,
}

/// Why a group of values has no interval of its mean.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NoInterval {
    /// There is a single value, so there is no spread to measure.
    SingleValue,
    /// All values are equal, so the measured spread is 0 and the t interval is not defined.
    NoSpread,
}

/// What a group of values looks like.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GroupStats {
    /// The number of values; every value counts, none is left out.
    pub n: usize,
    /// The mean.
    pub mean: f64,
    /// The sample standard deviation (divisor `n - 1`); `None` for a single value. Within
    /// 2^-50 of the exact one, relative, where it is a normal float; below the smallest
    /// normal float only within 2^-1074, so a spread below the smallest float shows as 0
    /// even where the values differ (`no_interval` is then `None` and `interval` is there).
    pub std_dev: Option<f64>,
    /// The interval of the mean at `confidence`, from Student's t distribution with
    /// `n - 1` degrees of freedom; `None` if there is no spread to build it from.
    pub interval: Option<Interval>,
    /// Why `interval` is `None`.
    pub no_interval: Option<NoInterval>,
    /// The lowest value.
    pub min: f64,
    /// The highest value.
    pub max: f64,
    /// The confidence of the interval.
    pub confidence: f64,
    /// How the interval is computed.
    pub method: Method,
}

/// An interval for a difference: of the means of two groups, or of the differences within
/// pairs.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DifferenceInterval {
    /// The number of values of the first group, or of pairs.
    pub n_a: usize,
    /// The number of values of the second group, or of pairs.
    pub n_b: usize,
    /// The mean of the second group minus the mean of the first, or the mean of the
    /// differences second minus first within the pairs.
    pub difference: f64,
    /// The standard error of the difference.
    pub standard_error: f64,
    /// The degrees of freedom of the t quantile: Welch-Satterthwaite for two groups,
    /// `pairs - 1` for pairs.
    pub degrees_of_freedom: f64,
    /// The interval of the difference at `confidence`.
    pub interval: Interval,
    /// The confidence of the interval.
    pub confidence: f64,
    /// How the interval is computed; the correction is always `None` here, a caller that
    /// raised the level for several comparisons states it.
    pub method: Method,
}

/// Fails unless `confidence` lies strictly between 0 and 1.
pub(crate) fn check_confidence(confidence: f64) -> Result<(), CompareError> {
    if confidence > 0.0 && confidence < 1.0 {
        Ok(())
    } else {
        Err(CompareError::InvalidOption {
            option: "confidence",
            reason: "it has to be a number above 0 and below 1",
        })
    }
}

fn check_values(values: &[f64], least: usize) -> Result<(), CompareError> {
    if values.len() < least {
        return Err(CompareError::Statistics {
            reason: if least > 1 {
                "each group needs at least two values"
            } else {
                "a group needs at least one value"
            },
        });
    }
    if values.iter().any(|value| !value.is_finite()) {
        return Err(CompareError::NotFiniteResult { what: "score" });
    }
    Ok(())
}

/// How far, relative, the end of an interval has to lie from 0 for the side of 0 it lies on
/// to be certain: far above the error of the t quantile (about 1e-10) and of everything
/// else (a few times 2^-52).
const BORDER: f64 = 1e-8;

/// Where 0 lies, seen from an interval of a difference `b - a`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Side {
    /// The whole interval lies below 0: the second group is lower.
    Below,
    /// The whole interval lies above 0: the first group is lower.
    Above,
    /// 0 lies inside the interval.
    Inside,
    /// An end of the interval lies so close to 0 that the side cannot be told.
    Border,
    /// The interval lies on one side of 0, but an end of it rounds to 0 as a float: the
    /// interval shown would touch 0.
    Unshown,
}

/// An interval of a difference and where 0 lies, decided before the interval is rounded
/// to the unit of the values.
pub(crate) struct Tested {
    pub interval: DifferenceInterval,
    pub side: Side,
}

/// Fails unless there are at least `least` numbers.
fn check_count(numbers: &Fractions, least: usize) -> Result<(), CompareError> {
    if numbers.values.len() < least {
        return Err(CompareError::Statistics {
            reason: if least > 1 {
                "each group needs at least two values"
            } else {
                "a group needs at least one value"
            },
        });
    }
    Ok(())
}

/// A number `m * 2^e` with `m` far inside the range of floats: means, spreads and
/// intervals in this form never overflow or underflow, and scaling all values by a power
/// of two only changes `e`.
#[derive(Debug, Clone, Copy)]
struct Wide {
    m: f64,
    e: i64,
}

impl Wide {
    fn of((m, e): (f64, i64)) -> Self {
        Self { m, e }
    }

    /// The exponent of the size; very low for 0.
    fn top(self) -> i64 {
        if self.m == 0.0 {
            i64::MIN / 4
        } else {
            // m lies far inside the normal range, so its exponent bits give its size.
            self.e + ((self.m.to_bits() >> 52) & 0x7ff) as i64 - 1023
        }
    }

    /// `self * factor` for a factor not far from 1.
    fn times(self, factor: f64) -> Self {
        Self {
            m: self.m * factor,
            e: self.e,
        }
    }

    /// The number in units of `2^unit`, rounded once.
    fn in_unit(self, unit: i64) -> f64 {
        times_power(self.m, self.e - unit)
    }

    /// The number, rounded once: an infinity beyond the largest float.
    fn value(self) -> f64 {
        times_power(self.m, self.e)
    }
}

/// `a` and `b` in the unit of the larger of them, and that unit.
fn common_unit(a: Wide, b: Wide) -> (f64, f64, i64) {
    let unit = a.top().max(b.top());
    (a.in_unit(unit), b.in_unit(unit), unit)
}

/// Describes a group of values: mean, spread, extremes and the interval of the mean at
/// `confidence`. The confidence is checked even where no interval is built.
pub fn describe(values: &[f64], confidence: f64) -> Result<GroupStats, CompareError> {
    check_confidence(confidence)?;
    check_values(values, 1)?;
    describe_exact(values, &Fractions::floats(values), confidence)
}

/// [`describe`] for numbers given exactly over a common divisor; `values` are the same
/// numbers rounded, which give the extremes (rounding keeps their order).
pub(crate) fn describe_exact(
    values: &[f64],
    numbers: &Fractions,
    confidence: f64,
) -> Result<GroupStats, CompareError> {
    check_confidence(confidence)?;
    check_values(values, 1)?;
    let sum = numbers.total();
    let count = numbers.values.len() as u64;
    let mean = finite(sum.round(&numbers.with(&[count])).value, "mean")?;
    let (min, max) = values
        .iter()
        .fold((f64::MAX, f64::MIN), |(min, max), value| {
            (min.min(*value), max.max(*value))
        });
    let n = numbers.values.len();
    let (std_dev, interval, no_interval) = if n == 1 {
        (None, None, Some(NoInterval::SingleValue))
    } else if numbers.is_constant() {
        (Some(0.0), None, Some(NoInterval::NoSpread))
    } else {
        let spread = Wide::of(deviation(&numbers.values, &numbers.divisors));
        let t = student_t_critical(confidence, (n - 1) as f64)?;
        let half = spread.times(t / (n as f64).sqrt());
        let (centre, half, unit) =
            common_unit(Wide::of(sum.round_wide(&numbers.with(&[count]))), half);
        let back = |value: f64| finite(times_power(value, unit), "interval");
        let interval = Interval {
            low: back(centre - half)?,
            high: back(centre + half)?,
        };
        (
            Some(finite(spread.value(), "standard deviation")?),
            Some(interval),
            None,
        )
    };
    Ok(GroupStats {
        n,
        mean,
        std_dev,
        interval,
        no_interval,
        min,
        max,
        confidence,
        method: Method::of(Estimate::Mean, Correction::None),
    })
}

fn no_spread(group: &'static str) -> CompareError {
    CompareError::NoSpread { group }
}

/// `sqrt(x^2 + y^2)` for `x, y >= 0`, written so that it gives the same bits for `(y, x)`.
fn length(x: f64, y: f64) -> f64 {
    let (large, small) = if x >= y { (x, y) } else { (y, x) };
    if large == 0.0 {
        return 0.0;
    }
    let ratio = small / large;
    large * (1.0 + ratio * ratio).sqrt()
}

/// Welch's interval for the difference `mean(b) - mean(a)` of two independent groups; see
/// the module text for why this method. Both groups need at least two values and some
/// spread: with a spread of 0 the interval is not defined and
/// [`CompareError::NoSpread`] says which group has none.
pub fn welch(a: &[f64], b: &[f64], confidence: f64) -> Result<DifferenceInterval, CompareError> {
    check_confidence(confidence)?;
    check_values(a, 2)?;
    check_values(b, 2)?;
    Ok(welch_exact(&Fractions::floats(a), &Fractions::floats(b), confidence)?.interval)
}

/// [`welch`] for numbers given exactly over one common divisor, and where 0 lies.
pub(crate) fn welch_exact(
    a: &Fractions,
    b: &Fractions,
    confidence: f64,
) -> Result<Tested, CompareError> {
    check_confidence(confidence)?;
    check_count(a, 2)?;
    check_count(b, 2)?;
    match (a.is_constant(), b.is_constant()) {
        (true, true) => return Err(no_spread("both groups")),
        (true, false) => return Err(no_spread("the first group")),
        (false, true) => return Err(no_spread("the second group")),
        (false, false) => {}
    }
    let (count_a, count_b) = (a.values.len() as u64, b.values.len() as u64);
    let difference = scaled_difference_of(a, b);
    let (n_a, n_b) = (count_a as f64, count_b as f64);
    // The standard errors in the unit of the larger: a much smaller one may round to 0
    // there, where it does not change the length either.
    let (error_a, error_b, unit) = common_unit(
        Wide::of(deviation(&a.values, &a.divisors)).times(1.0 / n_a.sqrt()),
        Wide::of(deviation(&b.values, &b.divisors)).times(1.0 / n_b.sqrt()),
    );
    let error = length(error_a, error_b);
    // Welch-Satterthwaite: (e_a^2 + e_b^2)^2 / (e_a^4 / (n_a - 1) + e_b^4 / (n_b - 1)),
    // written with the shares p + q = 1 so that no power of a small error can vanish.
    let (p, q) = ((error_a / error).powi(2), (error_b / error).powi(2));
    let degrees = finite(
        1.0 / (p * p / (n_a - 1.0) + q * q / (n_b - 1.0)),
        "degrees of freedom",
    )?;
    interval_from(
        (a.values.len(), b.values.len()),
        (difference, &a.with(&[count_a, count_b])),
        (Wide { m: error, e: unit }, degrees),
        confidence,
        Estimate::WelchDifference,
    )
}

/// The paired t interval for the mean of the differences `b[i] - a[i]`: the pairs are the
/// sample, with `pairs - 1` degrees of freedom. `a` and `b` need the same length, at least
/// two, and the differences need some spread ([`CompareError::NoSpread`] otherwise).
///
/// Each difference is formed exactly from the two values of its pair alone, so a pair of
/// huge values does not swallow the small differences of the others.
pub fn paired(a: &[f64], b: &[f64], confidence: f64) -> Result<DifferenceInterval, CompareError> {
    check_confidence(confidence)?;
    check_values(a, 2)?;
    check_values(b, 2)?;
    Ok(paired_exact(&Fractions::floats(a), &Fractions::floats(b), confidence)?.interval)
}

/// [`paired`] for numbers given exactly over one common divisor, and where 0 lies.
pub(crate) fn paired_exact(
    a: &Fractions,
    b: &Fractions,
    confidence: f64,
) -> Result<Tested, CompareError> {
    check_confidence(confidence)?;
    check_count(a, 2)?;
    check_count(b, 2)?;
    if a.values.len() != b.values.len() {
        return Err(CompareError::Statistics {
            reason: "paired values need two groups of the same length",
        });
    }
    let differences = pair_differences(a, b);
    if differences.is_constant() {
        return Err(no_spread("the differences of the pairs"));
    }
    let count = differences.values.len() as u64;
    let spread = Wide::of(deviation(&differences.values, &differences.divisors))
        .times(1.0 / (count as f64).sqrt());
    interval_from(
        (a.values.len(), b.values.len()),
        (differences.total(), &differences.with(&[count])),
        (spread, (count - 1) as f64),
        confidence,
        Estimate::PairedDifference,
    )
}

/// The differences `b[i] - a[i]`, exactly, over the common divisor of `a` and `b`.
fn pair_differences(a: &Fractions, b: &Fractions) -> Fractions {
    debug_assert_eq!(a.divisors, b.divisors);
    Fractions {
        values: a
            .values
            .iter()
            .zip(&b.values)
            .map(|(first, second)| {
                let mut difference = second.clone();
                difference.add(&first.negated());
                difference
            })
            .collect(),
        divisors: a.divisors.clone(),
    }
}

/// The mean of the differences `b[i] - a[i]` of pairs, exactly and rounded once.
pub(crate) fn mean_of_differences(a: &Fractions, b: &Fractions) -> Result<f64, CompareError> {
    check_count(a, 1)?;
    check_count(b, 1)?;
    let mean = pair_differences(a, b)
        .mean()
        .map_or(f64::NAN, |mean| mean.value);
    finite(mean, "difference")
}

/// The mean of numbers given exactly, rounded once.
pub(crate) fn mean_exact(numbers: &Fractions, what: &'static str) -> Result<f64, CompareError> {
    check_count(numbers, 1)?;
    finite(numbers.mean().map_or(f64::NAN, |mean| mean.value), what)
}

/// The side of 0 a [`Side::Below`] or [`Side::Above`] interval keeps once its ends are
/// rounded to floats: an end that rounds to 0 (it lies below the smallest float) would show
/// an interval that touches 0, which is no evidence of a difference. An end that is not a
/// number shows no side either.
fn shown_side(side: Side, interval: Interval) -> Side {
    match side {
        Side::Below if interval.high.partial_cmp(&0.0) != Some(Ordering::Less) => Side::Unshown,
        Side::Above if interval.low.partial_cmp(&0.0) != Some(Ordering::Greater) => Side::Unshown,
        side => side,
    }
}

/// The interval `difference +- t * error`. The difference is given exactly, as a number
/// and the counts it is divided by. Where 0 lies is decided in the unit of the larger of
/// the difference and the half width, before anything is rounded to a float of the size
/// of the values. A standard error too small for a float is refused: an interval of width
/// 0 would claim a certainty nothing has shown.
fn interval_from(
    (n_a, n_b): (usize, usize),
    (difference, counts): (Exact, &[u64]),
    (error, degrees): (Wide, f64),
    confidence: f64,
    estimate: Estimate,
) -> Result<Tested, CompareError> {
    let t = student_t_critical(confidence, degrees)?;
    let (centre, half, unit) = common_unit(Wide::of(difference.round_wide(counts)), error.times(t));
    let side = if centre.abs() > half * (1.0 + BORDER) {
        if centre < 0.0 {
            Side::Below
        } else {
            Side::Above
        }
    } else if centre.abs() < half * (1.0 - BORDER) {
        Side::Inside
    } else {
        Side::Border
    };
    let back = |value: f64| finite(times_power(value, unit), "interval");
    let standard_error = finite(error.value(), "standard error")?;
    if standard_error == 0.0 {
        return Err(CompareError::NotFiniteResult {
            what: "standard error",
        });
    }
    let interval = Interval {
        low: back(centre - half)?,
        high: back(centre + half)?,
    };
    Ok(Tested {
        interval: DifferenceInterval {
            n_a,
            n_b,
            difference: finite(difference.round(counts).value, "difference")?,
            standard_error,
            degrees_of_freedom: degrees,
            interval,
            confidence,
            method: Method::of(estimate, Correction::None),
        },
        side: shown_side(side, interval),
    })
}

/// `mean(b) - mean(a)` for numbers given exactly over one common divisor, rounded once;
/// the same number the intervals of independent groups are centred on.
pub(crate) fn difference_of_means(a: &Fractions, b: &Fractions) -> Result<f64, CompareError> {
    check_count(a, 1)?;
    check_count(b, 1)?;
    let counts = [a.values.len() as u64, b.values.len() as u64];
    finite(
        scaled_difference_of(a, b).round(&a.with(&counts)).value,
        "difference",
    )
}
