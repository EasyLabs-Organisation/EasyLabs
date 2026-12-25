//! Quantiles of Student's t distribution, computed without a statistics library.
//!
//! The probability that |T| exceeds `t` with `v` degrees of freedom is the regularized
//! incomplete beta function `I_x(v/2, 1/2)` with `x = v / (v + t^2)`, and the probability
//! that it stays below `t` is `I_y(1/2, v/2)` with `y = t^2 / (v + t^2)`. The functions are
//! evaluated by their continued fraction (NIST Digital Library of Mathematical Functions,
//! 8.17.22), and the quantile is found by bisection, which is slow but cannot fail to
//! converge and gives the same result on every machine. Below a confidence of 1/2 the
//! bisection compares the probability inside, which keeps its relative precision down to
//! the smallest confidence; above it, the probability outside, `1 - confidence`, which is
//! exact there and keeps its precision up to the largest.
//!
//! For many degrees of freedom that way loses its precision: the logarithms of the gamma
//! function grow like `v ln v` and their difference drowns in rounding. From 10 000
//! degrees of freedom on, the quantile is therefore read from the expansion of `t` in
//! powers of `1 / v` around the quantile `z` of the standard normal distribution
//! (Abramowitz and Stegun 26.7.5), whose first left-out term is far below the last digit
//! there; `z` itself comes from the series and the continued fraction of the normal
//! distribution (Abramowitz and Stegun 26.2.11 and 26.2.14), again by bisection.

use crate::CompareError;

/// The coefficients `B(2k) / (2k (2k - 1))` of Stirling's series for `k` from 1 to 8, with
/// the Bernoulli numbers `B(2k)`.
const STIRLING: [f64; 8] = [
    1.0 / 12.0,
    -1.0 / 360.0,
    1.0 / 1_260.0,
    -1.0 / 1_680.0,
    1.0 / 1_188.0,
    -691.0 / 360_360.0,
    1.0 / 156.0,
    -3_617.0 / 122_400.0,
];
/// From here on the eight terms of Stirling's series are exact to the last digits.
const STIRLING_FROM: f64 = 10.0;
/// From this many standard deviations on, what lies outside comes from the continued fraction
/// of the normal distribution, in fewer than four hundred steps: 1 minus the series of what
/// lies inside would lose the last digits there. Below it the series needs fewer than twenty
/// terms.
const NORMAL_TAIL_FROM: f64 = 1.0;
const SMALLEST: f64 = 1e-300;
const EPSILON: f64 = 1e-15;
const MAX_FRACTION_STEPS: usize = 100_000;
const MAX_BISECTION_STEPS: usize = 400;
/// From this many degrees of freedom on, the quantile comes from the expansion in `1 / v`.
/// Below it the incomplete beta function is exact to about 1e-10 relative (the tests check
/// both ways against each other); from it on the first term the expansion leaves out is
/// below 1e-14 relative for every confidence a float can state.
const ASYMPTOTIC_DEGREES: f64 = 1e4;
/// Below this confidence the quantile is the confidence divided by twice the density at 0:
/// the probability inside `t` is `2 f(0) t (1 - O(t^2))`, and `t^2` lies far below the last
/// digit there. Computed so, it is the product of two numbers and keeps its precision
/// down to the smallest float, where a bisection would round to nothing.
const LINEAR_CONFIDENCE: f64 = 1e-100;

/// The natural logarithm of the gamma function, for `x > 0`: Stirling's series (NIST
/// Digital Library of Mathematical Functions, 5.11.1), reached from a smaller `x` by
/// `Gamma(x) = Gamma(x + 1) / x`.
fn ln_gamma(x: f64) -> f64 {
    let (mut x, mut passed) = (x, 1.0);
    while x < STIRLING_FROM {
        passed *= x;
        x += 1.0;
    }
    let squared = x * x;
    let series = STIRLING
        .iter()
        .rev()
        .fold(0.0, |sum, coefficient| sum / squared + coefficient);
    (x - 0.5) * x.ln() - x + 0.5 * std::f64::consts::TAU.ln() + series / x - passed.ln()
}

/// The value of the continued fraction `a1 / (b1 + a2 / (b2 + a3 / (b3 + ...)))`, whose pair
/// `(a, b)` of number `n`, from 1 on, is `pair(n)`.
///
/// It is worked out from the front, by the method of Lentz as Thompson and Barnett changed
/// it (Journal of Computational Physics 64, 1986): every step multiplies the value by the
/// ratio of two neighbouring convergents, until that ratio is one.
fn continued_fraction(
    pair: impl Fn(usize) -> (f64, f64),
    not_reached: &'static str,
) -> Result<f64, CompareError> {
    let never_zero = |value: f64| {
        if value.abs() < SMALLEST {
            SMALLEST
        } else {
            value
        }
    };
    // Numerators and denominators of the convergents, each divided by the one before it. The
    // fraction starts at 0, for which the smallest number stands in.
    let (mut value, mut numerators, mut denominators) = (SMALLEST, SMALLEST, f64::INFINITY);
    for number in 1..=MAX_FRACTION_STEPS {
        let (a, b) = pair(number);
        numerators = never_zero(b + a / numerators);
        denominators = never_zero(b + a / denominators);
        let ratio = numerators / denominators;
        value *= ratio;
        if (ratio - 1.0).abs() < EPSILON {
            return Ok(value);
        }
    }
    Err(CompareError::Statistics {
        reason: not_reached,
    })
}

/// The continued fraction of the incomplete beta function `I_x(a, b)`, without the factor
/// `x^a (1 - x)^b / (a B(a, b))` in front of it. It converges fast for `x < (a + 1) / (a + b
/// + 2)`.
fn beta_fraction(a: f64, b: f64, x: f64) -> Result<f64, CompareError> {
    continued_fraction(
        |number| {
            let numerator = if number == 1 {
                1.0
            } else if number.is_multiple_of(2) {
                let m = (number / 2 - 1) as f64;
                -(a + m) * (a + b + m) * x / ((a + 2.0 * m) * (a + 2.0 * m + 1.0))
            } else {
                let m = (number / 2) as f64;
                m * (b - m) * x / ((a + 2.0 * m - 1.0) * (a + 2.0 * m))
            };
            (numerator, 1.0)
        },
        "the incomplete beta function did not converge",
    )
}

/// The regularized incomplete beta function `I_x(a, b)`, given `x` and `y = 1 - x` so that
/// neither has to be computed as a difference.
fn incomplete_beta(a: f64, b: f64, x: f64, y: f64) -> Result<f64, CompareError> {
    if x <= 0.0 {
        return Ok(0.0);
    }
    if y <= 0.0 {
        return Ok(1.0);
    }
    let front = (ln_gamma(a + b) - ln_gamma(a) - ln_gamma(b) + a * x.ln() + b * y.ln()).exp();
    if x < (a + 1.0) / (a + b + 2.0) {
        Ok(front * beta_fraction(a, b, x)? / a)
    } else {
        Ok(1.0 - front * beta_fraction(b, a, y)? / b)
    }
}

/// The probability that |T| exceeds `t` for `df` degrees of freedom.
fn two_sided_tail(t: f64, df: f64) -> Result<f64, CompareError> {
    let squared = t * t;
    incomplete_beta(df / 2.0, 0.5, df / (df + squared), squared / (df + squared))
}

/// The probability that |T| stays below `t >= 0` for `df` degrees of freedom: `I_y(1/2,
/// df/2)` with `y = t^2 / (df + t^2)`. The power `y^(1/2)` is taken as `t / sqrt(df +
/// t^2)`, so the result keeps its relative precision even where `t^2` underflows.
fn two_sided_centre(t: f64, df: f64) -> Result<f64, CompareError> {
    let (a, b) = (0.5, df / 2.0);
    let squared = t * t;
    let y = squared / (df + squared);
    if y >= (a + 1.0) / (a + b + 2.0) {
        // Out where the continued fraction of the other side converges.
        return Ok(1.0 - two_sided_tail(t, df)?);
    }
    let root = t / (df + squared).sqrt();
    let rest = df / (df + squared);
    let front = (ln_gamma(a + b) - ln_gamma(a) - ln_gamma(b) + b * rest.ln()).exp() * root;
    Ok(front * beta_fraction(a, b, y)? / a)
}

/// The critical value of a two-sided interval: the `t` for which a variable with Student's
/// t distribution and `degrees_of_freedom` lies between `-t` and `t` with probability
/// `confidence`.
///
/// `confidence` has to lie strictly between 0 and 1, and `degrees_of_freedom` has to be a
/// finite number above 0; it need not be whole (Welch's method gives fractions). For 1
/// degree of freedom and more, the result is within 1e-10 of the exact quantile, relative,
/// for every confidence from the smallest normal float (2^-1022) up to the largest float
/// below 1; the tests check it against the closed forms for whole degrees of freedom and
/// between them. Below 1 degree of freedom it is computed the same way, but its precision
/// is not checked; for a confidence below the smallest normal float the quantile lies
/// below it as well and is only within a few times 2^-1074, but never 0.
pub fn student_t_critical(confidence: f64, degrees_of_freedom: f64) -> Result<f64, CompareError> {
    if !(confidence > 0.0 && confidence < 1.0) {
        return Err(CompareError::InvalidOption {
            option: "confidence",
            reason: "it has to be a number above 0 and below 1",
        });
    }
    if !(degrees_of_freedom.is_finite() && degrees_of_freedom > 0.0) {
        return Err(CompareError::Statistics {
            reason: "the degrees of freedom have to be a finite number above 0",
        });
    }
    if degrees_of_freedom >= ASYMPTOTIC_DEGREES {
        return Ok(expansion(normal_critical(confidence)?, degrees_of_freedom));
    }
    if confidence < LINEAR_CONFIDENCE {
        // 1 / (2 f(0)) = sqrt(v pi) Gamma(v / 2) / (2 Gamma((v + 1) / 2)).
        let v = degrees_of_freedom;
        let ln_scale =
            0.5 * (v * std::f64::consts::PI).ln() + ln_gamma(v / 2.0) - ln_gamma((v + 1.0) / 2.0);
        return Ok(confidence * (ln_scale.exp() / 2.0));
    }
    if confidence < 0.5 {
        bisect(|t| Ok(two_sided_centre(t, degrees_of_freedom)? < confidence))
    } else {
        // Exact for a confidence of 1/2 and more.
        let outside = 1.0 - confidence;
        bisect(|t| Ok(two_sided_tail(t, degrees_of_freedom)? > outside))
    }
}

/// The point above 0 where `below` turns from true to false, by bisection: `below(x)`
/// says whether `x` lies below the quantile. The bracket grows by doubling and shrinks by
/// halving until it holds the point, however large or small it is, and then closes until no
/// float lies between its ends.
fn bisect(below: impl Fn(f64) -> Result<bool, CompareError>) -> Result<f64, CompareError> {
    let mut high = 1.0_f64;
    while below(high)? {
        high *= 2.0;
        if !high.is_finite() {
            return Err(CompareError::Statistics {
                reason: "the quantile is out of range",
            });
        }
    }
    let mut low = high / 2.0;
    while !below(low)? {
        high = low;
        low /= 2.0;
        if low == 0.0 {
            break;
        }
    }
    for _ in 0..MAX_BISECTION_STEPS {
        let middle = 0.5 * (low + high);
        if middle <= low || middle >= high {
            break;
        }
        if below(middle)? {
            low = middle;
        } else {
            high = middle;
        }
    }
    Ok(0.5 * (low + high))
}

/// The two-sided critical value `z` of the standard normal distribution at `confidence`,
/// compared inside below a confidence of 1/2 and outside above, as for t.
fn normal_critical(confidence: f64) -> Result<f64, CompareError> {
    if confidence < LINEAR_CONFIDENCE {
        // 1 / (2 f(0)) = sqrt(pi / 2) for the standard normal distribution.
        return Ok(confidence * (std::f64::consts::PI / 2.0).sqrt());
    }
    if confidence < 0.5 {
        bisect(|z| Ok(normal_two_sided_centre(z)? < confidence))
    } else {
        let outside = 1.0 - confidence;
        bisect(|z| Ok(normal_two_sided_tail(z)? > outside))
    }
}

/// The probability that |Z| stays below `z >= 0` for a standard normal Z.
fn normal_two_sided_centre(z: f64) -> Result<f64, CompareError> {
    if z < NORMAL_TAIL_FROM {
        Ok(normal_centre_series(z))
    } else {
        Ok(1.0 - normal_tail_fraction(z)?)
    }
}

/// The probability that |Z| exceeds `z >= 0` for a standard normal Z.
fn normal_two_sided_tail(z: f64) -> Result<f64, CompareError> {
    if z < NORMAL_TAIL_FROM {
        Ok(1.0 - normal_centre_series(z))
    } else {
        normal_tail_fraction(z)
    }
}

/// Twice the density of the standard normal distribution at `z`.
fn twice_the_normal_density(z: f64) -> f64 {
    std::f64::consts::FRAC_2_PI.sqrt() * (-0.5 * z * z).exp()
}

/// The probability that |Z| stays below `z`, from the series `z + z^3 / 3 + z^5 / (3 5) +
/// ...` times twice the density. The first power of `z` stands alone, so the result keeps
/// its precision where `z^2` underflows.
fn normal_centre_series(z: f64) -> f64 {
    let (mut term, mut sum, mut odd) = (z, z, 1.0);
    // The factor between two terms falls to 0, and the terms with it.
    while term > sum * EPSILON {
        odd += 2.0;
        term *= z * z / odd;
        sum += term;
    }
    twice_the_normal_density(z) * sum
}

/// The probability that |Z| exceeds `z > 0`, from the continued fraction of Laplace, `1 / (z
/// + 1 / (z + 2 / (z + 3 / (z + ...))))`, times twice the density.
fn normal_tail_fraction(z: f64) -> Result<f64, CompareError> {
    let fraction = continued_fraction(
        |number| (number.saturating_sub(1).max(1) as f64, z),
        "the tail of the normal distribution did not converge",
    )?;
    Ok(twice_the_normal_density(z) * fraction)
}

/// The t quantile for `v` degrees of freedom from the normal quantile `z`: the expansion
/// `t = z + g1 / v + g2 / v^2 + g3 / v^3 + g4 / v^4` of Abramowitz and Stegun 26.7.5.
fn expansion(z: f64, v: f64) -> f64 {
    let z2 = z * z;
    let g1 = (z2 + 1.0) * z / 4.0;
    let g2 = ((5.0 * z2 + 16.0) * z2 + 3.0) * z / 96.0;
    let g3 = (((3.0 * z2 + 19.0) * z2 + 17.0) * z2 - 15.0) * z / 384.0;
    let g4 = ((((79.0 * z2 + 776.0) * z2 + 1482.0) * z2 - 1920.0) * z2 - 945.0) * z / 92160.0;
    z + (g1 + (g2 + (g3 + g4 / v) / v) / v) / v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_logarithm_of_the_gamma_function_matches_products() {
        // Gamma(1) = 1 and Gamma(1/2) = sqrt(pi), and Gamma(x + 1) = x Gamma(x).
        for (start, value) in [(1.0, 0.0), (0.5, 0.5 * std::f64::consts::PI.ln())] {
            let (mut x, mut expected) = (start, value);
            while x < 200.0 {
                let found = ln_gamma(x);
                assert!(
                    (found - expected).abs() <= 1e-14 * expected.abs().max(1.0),
                    "{x}: {found} instead of {expected}"
                );
                expected += x.ln();
                x += 1.0;
            }
        }
    }

    #[test]
    fn a_continued_fraction_reaches_its_known_value_or_says_that_it_does_not() {
        let near = |found: f64, expected: f64| (found - expected).abs() <= 1e-15;
        // 1 / (1 + 1 / (1 + ...)) is the golden ratio less one.
        let golden = continued_fraction(|_| (1.0, 1.0), "golden").unwrap();
        assert!(near(golden, (5.0_f64.sqrt() - 1.0) / 2.0), "{golden}");
        // A numerator of 0 ends the fraction: 1 / (1 + 1 / 1).
        let ended = |number| (if number == 3 { 0.0 } else { 1.0 }, 1.0);
        let ended = continued_fraction(ended, "ended").unwrap();
        assert!(near(ended, 0.5), "{ended}");
        // The convergents of 1 / (1 - 1 / (1 - ...)) go round in a circle.
        let error = continued_fraction(|_| (-1.0, 1.0), "a circle").unwrap_err();
        assert!(error.to_string().contains("a circle"), "{error}");
    }

    #[test]
    fn the_series_and_the_fraction_of_the_normal_distribution_agree() {
        for z in [1.5, 1.75, NORMAL_TAIL_FROM, 2.5, 3.0] {
            let sum = normal_centre_series(z) + normal_tail_fraction(z).unwrap();
            assert!((sum - 1.0).abs() <= 1e-15, "{z}: {sum}");
        }
    }

    #[test]
    fn both_ways_agree_where_they_meet() {
        // Below the switch the incomplete beta function is exact enough to check the
        // expansion against it.
        for confidence in [0.5, 0.9, 0.95, 0.99, 0.999_999] {
            let z = normal_critical(confidence).unwrap();
            for v in [1e3, 3e3, 1e4] {
                let beta = bisect(|t| Ok(two_sided_tail(t, v)? > 1.0 - confidence)).unwrap();
                let series = expansion(z, v);
                assert!(
                    (beta - series).abs() <= 1e-10 * beta,
                    "{confidence} at {v}: {beta} against {series}"
                );
            }
        }
    }

    /// The quantiles were worked out with 60 digits from the series of the distribution, each for
    /// the float that stands for its confidence. Tables often give 3.290526731491926 for 0.999:
    /// that is the quantile of 0.9995 rounded to a float, whose rounding shows in the last digits.
    #[test]
    fn the_normal_quantile_matches_known_values() {
        for (confidence, z) in [
            (0.5, 0.674_489_750_196_081_7),
            (0.9, 1.644_853_626_951_472_8),
            (0.95, 1.959_963_984_540_053_9),
            (0.99, 2.575_829_303_548_900_5),
            (0.999, 3.290_526_731_491_894_5),
        ] {
            let found = normal_critical(confidence).unwrap();
            assert!((found - z).abs() <= 4e-15 * z, "{confidence}: {found}");
        }
    }
}
