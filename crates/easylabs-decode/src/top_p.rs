//! Top-p, decided on the exact shares.
//!
//! The ranking holds the weights `w` after penalty and temperature, the best one `0`; the
//! share of a token is `e^w`, a real number. The first `k` tokens reach the border when
//!
//! ```text
//! D(k) = sum_{i < k} e^(w_i) - p * sum_i e^(w_i) >= 0.
//! ```
//!
//! `D` grows with `k`, and the filter keeps the smallest `k` with `D(k) >= 0`. It is decided
//! in two looks.
//!
//! **A quick look** sums shares from an exponential with a proven error bound
//! ([`exp_bounded`]) in `f64` and bounds every rounding on the way. Where `D(k)` lies
//! farther from 0 than that bound, its sign is certain.
//!
//! **An exact look** decides the rest. Tokens of equal weight form a group; with `n_j`
//! tokens of group `j` and `in_j` of them among the first `k`,
//! `D(k) = sum_j C_j e^(w_j)` with `C_j = in_j - p * n_j`, a number that is computed
//! exactly. The weights are distinct `f64` numbers, so rational, and by the theorem of
//! Lindemann and Weierstrass the `e^(w_j)` are then linearly independent over the rational
//! numbers: `D(k)` is exactly 0 only if every `C_j` is 0, and that is how an exact tie is
//! recognised. Otherwise each share is computed to about 30 digits ([`Share`]), as
//! `2^b (1 + m)` with `m` near 0 kept on its own, so that two shares that differ in the
//! last digit of a logit still differ; the products with the `C_j` are added up without
//! any rounding ([`Fixed`]); and the error of the shares is bounded. Where the exact sum of
//! the computed terms lies farther from 0 than that bound, its sign is that of `D(k)`. A
//! share below `e^-2048` is not computed; it is far below every computed one, and it can
//! only decide when all other terms vanish exactly, which leaves it with a known sign.
//!
//! What stays open is a `D(k)` that is not 0 but smaller than the error bound, about
//! `2^-88` of the terms it is made of. Then the token is kept: the run grows by it. This
//! is the one place where the filter can keep a token more than the shortest run.
//!
//! Min-p compares single shares with its floor on the same shares ([`reaches_floor`]).

use crate::fixed::{Fixed, parts};

/// The relative error of [`exp_bounded`] for a result in the normal range, generously.
const QUICK_ERROR: f64 = 1.0 / (1u64 << 44) as f64;
/// The unit roundoff of `f64`.
const UNIT: f64 = f64::EPSILON / 2.0;
/// The smallest positive `f64`: the absolute error of a result below the normal range.
const TINY: f64 = f64::from_bits(1);
/// Below this weight a share is not computed: `e^-2048` is below `2^-2954`.
const FLOOR: f64 = -2048.0;
/// The relative error bound of `m` in a share `1 + m` of a weight near 0, generously.
const NEAR_ERROR: i64 = -90;
/// The relative error bound of a share `2^b (1 + m)` of a weight far from 0, generously.
const FAR_ERROR: i64 = -88;
/// The part of the floor of min-p below it the quick look leaves to the exact one.
const BAND: f64 = 1.0 / (1u128 << 79) as f64;

/// The number of tokens of a ranking with these weights, in the order of the ranking,
/// that top-p keeps for `p` (below 1). Equal weights stand next to each other.
pub(crate) fn kept(weights: &[f64], p: f64) -> usize {
    let n = weights.len();
    if n <= 1 || p >= 1.0 {
        return n;
    }
    let shares: Vec<f64> = weights.iter().map(|weight| exp_bounded(*weight)).collect();
    let whole: f64 = shares.iter().sum();
    let target = p * whole;
    let count = n as f64;
    let mut exact: Option<Exact> = None;
    let mut prefix = 0.0;
    // The first of a row of runs whose sign the quick look could not tell.
    let mut unsure_from: Option<usize> = None;
    for (index, share) in shares.iter().enumerate() {
        let k = index + 1;
        prefix += share;
        let difference = prefix - target;
        // The errors of the shares, of the two sums, of the product with p and of the
        // difference, doubled.
        let bound = 2.0
            * ((QUICK_ERROR + 2.0 * count * UNIT) * (prefix + target)
                + 2.0 * (count + 1.0) * TINY
                + UNIT * difference.abs());
        if difference > bound {
            return match unsure_from {
                None => k,
                Some(start) => first_reaching(
                    exact.get_or_insert_with(|| Exact::new(weights, p)),
                    start,
                    k,
                ),
            };
        }
        if difference < -bound {
            // D grows with k: every run before this one fell short as well.
            unsure_from = None;
        } else if unsure_from.is_none() {
            unsure_from = Some(k);
        }
    }
    match unsure_from {
        // All tokens together always reach the border, since p < 1.
        Some(start) => first_reaching(
            exact.get_or_insert_with(|| Exact::new(weights, p)),
            start,
            n,
        ),
        None => n,
    }
}

/// The smallest run from `start` to `end` that reaches the border for certain, with the
/// run `end` taken to reach it.
fn first_reaching(exact: &mut Exact, start: usize, end: usize) -> usize {
    let (mut low, mut high) = (start, end);
    while low < high {
        let middle = low + (high - low) / 2;
        if exact.reaches(middle) {
            high = middle;
        } else {
            low = middle + 1;
        }
    }
    high
}

/// Whether the share `e^w` of a weight `w <= 0` reaches `floor`, a number above 0 and below
/// 1: the decision of min-p, on the same shares as top-p.
///
/// A share at or above `floor` always reaches it, and one below `(1 - 2^-80) * floor` never
/// does; a share between the two, which the calculation cannot tell apart from `floor`,
/// may count either way. A quick look with [`exp_bounded`] decides where the share lies
/// farther from `floor` than its error bound. Otherwise the share is computed to within
/// `2^-86` of itself ([`Share`]) and compared exactly with `(1 - 2^-81) * floor`, which
/// lies more than `2^-86` of the share away from both ends of that band.
pub(crate) fn reaches_floor(weight: f64, floor: f64) -> bool {
    if weight >= 0.0 {
        return true;
    }
    let quick = exp_bounded(weight);
    let error = 2.0 * (QUICK_ERROR * quick + TINY);
    if quick - floor > error {
        return true;
    }
    if floor - quick > error + floor * BAND {
        return false;
    }
    match Share::of(weight) {
        // Below 2^-2950, far below every floor, which is at least 2^-1074.
        Share::Nothing | Share::Beyond => false,
        Share::Computed { scale, m, .. } => {
            let mut difference = Fixed::default();
            for (magnitude, negative, exponent) in share_pieces(m) {
                difference.add_product(u128::from(magnitude), 1, negative, exponent + scale);
            }
            let (mantissa, exponent) = parts(floor);
            difference.add_product(u128::from(mantissa), 1, true, exponent);
            difference.add_product(u128::from(mantissa), 1, false, exponent - 81);
            !difference.is_negative()
        }
    }
}

/// `e^w` for `w <= 0` (minus infinity included), with an error of at most
/// [`QUICK_ERROR`] times the result plus [`TINY`].
///
/// `w = n ln 2 + r` with `|r| <= ln 2 / 2` (Cody and Waite's reduction, whose first part of
/// `ln 2` has trailing zeros, so `n` times it is exact), `e^r` from its Taylor series to
/// the 13th power (the rest is below `2^-57` of it), then the exact scaling by `2^n`, done
/// in two steps below the normal range so that only the last one rounds.
pub(crate) fn exp_bounded(w: f64) -> f64 {
    const LOG2_E: f64 = std::f64::consts::LOG2_E;
    // 6.93147180369123816490e-01 and 1.90821492927058770002e-10.
    const LN2_HIGH: f64 = f64::from_bits(0x3fe6_2e42_fee0_0000);
    const LN2_LOW: f64 = f64::from_bits(0x3dea_39ef_3579_3c76);
    if w == 0.0 {
        return 1.0;
    }
    // Below -746 the share is below half the smallest positive f64; NaN never comes here.
    if w.is_nan() || w <= -746.0 {
        return 0.0;
    }
    let n = (w * LOG2_E).round();
    let r = (w - n * LN2_HIGH) - n * LN2_LOW;
    let mut series = 1.0;
    for k in (1..=13).rev() {
        series = 1.0 + r / f64::from(k) * series;
    }
    // n lies between -1077 and 0.
    let n = n as i32;
    if n >= -1022 {
        series * power_of_two(n)
    } else {
        series * power_of_two(n + 600) * power_of_two(-600)
    }
}

/// `2^n` for `n` from -1022 to 1023.
fn power_of_two(n: i32) -> f64 {
    f64::from_bits(((n + 1023) as u64) << 52)
}

/// The exact look at one ranking.
struct Exact {
    /// The groups of equal weights, in the order of the ranking.
    groups: Vec<Group>,
    /// `p` as `mantissa * 2^exponent`.
    p: (u64, i64),
}

/// The tokens of one weight.
struct Group {
    /// The position of its first token in the ranking.
    start: usize,
    /// The number of its tokens.
    length: usize,
    /// Its weight.
    weight: f64,
    /// The share of one token, computed when first needed.
    share: Option<Share>,
}

/// The share `e^w` of one token, as far as it is computed.
#[derive(Clone, Copy)]
enum Share {
    /// `w` is minus infinity: the share is exactly 0.
    Nothing,
    /// `2^scale * (1 + m)`, `m` as the sum of two floats. Near 0 (`scale` 0, `near`) the
    /// error is a share of `m`, else a share of the whole.
    Computed { scale: i64, m: Dd, near: bool },
    /// Below [`FLOOR`]: positive and less than `2^-2950`.
    Beyond,
}

impl Exact {
    fn new(weights: &[f64], p: f64) -> Self {
        let mut groups: Vec<Group> = Vec::new();
        for (index, weight) in weights.iter().enumerate() {
            match groups.last_mut() {
                Some(group) if group.weight == *weight => group.length += 1,
                _ => groups.push(Group {
                    start: index,
                    length: 1,
                    weight: *weight,
                    share: None,
                }),
            }
        }
        let (mantissa, exponent) = parts(p);
        Self {
            groups,
            p: (mantissa, exponent),
        }
    }

    /// Whether the first `k` tokens reach the border for certain: `D(k) >= 0` is proven.
    fn reaches(&mut self, k: usize) -> bool {
        let (p_mantissa, p_exponent) = self.p;
        let mut sum = Fixed::default();
        let mut bound = Bound::default();
        let mut computed_terms = false;
        // The sign of the terms below the floor: (some positive, some negative).
        let mut beyond = (false, false);
        for group in &mut self.groups {
            let inside = k.saturating_sub(group.start).min(group.length);
            let factor = Factor {
                inside: inside as u64,
                length: group.length as u64,
                p_mantissa,
                p_exponent,
            };
            if factor.is_zero() {
                continue;
            }
            let share = *group.share.get_or_insert_with(|| Share::of(group.weight));
            let size = factor.size_bound();
            match share {
                Share::Nothing => {}
                Share::Beyond => {
                    if factor.is_positive() {
                        beyond.0 = true;
                    } else {
                        beyond.1 = true;
                    }
                    bound.add(size, -2950);
                }
                Share::Computed { scale, m, near } => {
                    computed_terms = true;
                    for (c_magnitude, c_negative, c_exponent) in factor.pieces() {
                        for (s_magnitude, s_negative, s_exponent) in share_pieces(m) {
                            sum.add_product(
                                c_magnitude,
                                s_magnitude,
                                c_negative != s_negative,
                                c_exponent + s_exponent + scale,
                            );
                        }
                    }
                    if near {
                        bound.add(size * m.hi.abs() * 1.5, NEAR_ERROR);
                    } else {
                        bound.add(size * 1.5, scale + FAR_ERROR);
                    }
                }
            }
        }
        if sum.lost > 0 {
            bound.add(sum.lost as f64, Fixed::BASE + 1);
        }
        match sum.magnitude() {
            None if !computed_terms => match beyond {
                // Every term vanished: D(k) is exactly 0, and 0 reaches the border.
                (false, false) => true,
                // Only terms below the floor are left, all of one sign.
                (positive, negative) => positive && !negative,
            },
            None => false,
            Some((magnitude, exponent)) => {
                !sum.is_negative() && bound.is_below(magnitude, exponent)
            }
        }
    }
}

/// `C = inside - p * length`, exactly.
struct Factor {
    inside: u64,
    length: u64,
    p_mantissa: u64,
    p_exponent: i64,
}

impl Factor {
    /// Whether `C` is exactly 0: `inside * 2^-e == mantissa * length` with `p = mantissa *
    /// 2^e`. As `p < 1`, `e` is below 0; beyond `2^90` the left side outgrows the right
    /// one, whose factors lie below `2^53` and `2^33`, unless `inside` is 0, and then the
    /// right side is not.
    fn is_zero(&self) -> bool {
        let product = u128::from(self.p_mantissa) * u128::from(self.length);
        let shift = self.p_exponent.unsigned_abs();
        if self.p_exponent >= 0 || shift > 90 {
            return false;
        }
        u128::from(self.inside) << shift == product
    }

    /// Whether `C` is above 0, for a `C` that is not 0, decided on its exact pieces.
    fn is_positive(&self) -> bool {
        let mut sum = Fixed::default();
        for (magnitude, negative, exponent) in self.pieces() {
            sum.add_product(magnitude, 1, negative, exponent);
        }
        !sum.is_negative()
    }

    /// An upper bound of `|C|`: the product `p * length` rounds by at most `2^-53` of it
    /// plus the smallest float, and the difference by at most `2^-53` of itself.
    fn size_bound(&self) -> f64 {
        let p = f64_from(self.p_mantissa, self.p_exponent);
        let product = p * self.length as f64;
        (self.inside as f64 - product).abs() * (1.0 + 1e-15) + product * 1e-15 + 2.0 * TINY
    }

    /// `C` as pieces `(magnitude, negative, exponent)`, each worth `magnitude * 2^exponent`.
    fn pieces(&self) -> [(u128, bool, i64); 2] {
        [
            (u128::from(self.inside), false, 0),
            (
                u128::from(self.p_mantissa) * u128::from(self.length),
                true,
                self.p_exponent,
            ),
        ]
    }
}

/// The pieces of `1 + m`: 1, and the two floats of `m`.
fn share_pieces(m: Dd) -> [(u64, bool, i64); 3] {
    let piece = |value: f64| {
        let (mantissa, exponent) = parts(value.abs());
        (mantissa, value < 0.0, exponent)
    };
    [(1, false, 0), piece(m.hi), piece(m.lo)]
}

impl Share {
    fn of(weight: f64) -> Self {
        if weight == f64::NEG_INFINITY {
            return Self::Nothing;
        }
        if weight.is_nan() || weight < FLOOR {
            return Self::Beyond;
        }
        if weight >= -0.34 {
            return Self::Computed {
                scale: 0,
                m: expm1_series(Dd::from(weight)),
                near: true,
            };
        }
        // weight = n ln 2 + r with |r| <= ln 2 / 2; n * LN2[0] is exact as two floats, and
        // weight minus its larger part is exact (the two lie within a factor 2).
        let n = (weight / LN2[0]).round();
        let (high, low) = two_product(n, LN2[0]);
        let (middle, middle_low) = two_product(n, LN2[1]);
        let r = Dd::from(weight - high).add(Dd::from(-low)).add(Dd {
            hi: -middle,
            lo: -middle_low,
        });
        Self::Computed {
            scale: n as i64,
            m: expm1_series(r),
            near: false,
        }
    }
}

/// `ln 2` as the sum of two floats; their sum differs from it by less than `2^-110`.
const LN2: [f64; 2] = [std::f64::consts::LN_2, 2.319_046_813_846_299_6e-17];

/// `e^r - 1` for `|r| <= 0.35` from its Taylor series, as the sum of two floats. The terms
/// fall by a factor of at least 5 from the second on, the series stops when a term is below
/// `2^-110` of the sum, and each step rounds by about `2^-104` of its terms, which stay below
/// `1.2 |r|`: the error is below `2^-96` of the result.
fn expm1_series(r: Dd) -> Dd {
    let mut term = r;
    let mut sum = r;
    for k in 2..=40 {
        term = term.mul(r).div(f64::from(k));
        sum = sum.add(term);
        if term.hi.abs() <= sum.hi.abs() * 7.7e-34 {
            break;
        }
    }
    sum
}

/// A number as the sum of two floats that do not overlap.
#[derive(Debug, Clone, Copy)]
struct Dd {
    hi: f64,
    lo: f64,
}

impl From<f64> for Dd {
    fn from(value: f64) -> Self {
        Self { hi: value, lo: 0.0 }
    }
}

impl Dd {
    fn add(self, other: Self) -> Self {
        let (s, e) = two_sum(self.hi, other.hi);
        let (t, f) = two_sum(self.lo, other.lo);
        let (s, e) = quick_two_sum(s, e + t);
        let (hi, lo) = quick_two_sum(s, e + f);
        Self { hi, lo }
    }

    fn mul(self, other: Self) -> Self {
        let (product, error) = two_product(self.hi, other.hi);
        let error = error + (self.hi * other.lo + self.lo * other.hi);
        let (hi, lo) = quick_two_sum(product, error);
        Self { hi, lo }
    }

    /// Division by a small whole number.
    fn div(self, divisor: f64) -> Self {
        let first = self.hi / divisor;
        let (product, error) = two_product(first, divisor);
        let rest = ((self.hi - product) - error + self.lo) / divisor;
        let (hi, lo) = quick_two_sum(first, rest);
        Self { hi, lo }
    }
}

fn two_sum(a: f64, b: f64) -> (f64, f64) {
    let sum = a + b;
    let b_part = sum - a;
    (sum, (a - (sum - b_part)) + (b - b_part))
}

fn quick_two_sum(a: f64, b: f64) -> (f64, f64) {
    let sum = a + b;
    (sum, b - (sum - a))
}

/// `a * b` as the sum of two floats (Dekker's product with Veltkamp's split); exact for
/// factors below 2^996 whose rounding error is not below the normal range.
pub(crate) fn two_product(a: f64, b: f64) -> (f64, f64) {
    fn split(value: f64) -> (f64, f64) {
        let scaled = 134_217_729.0 * value; // 2^27 + 1
        let high = scaled - (scaled - value);
        (high, value - high)
    }
    let product = a * b;
    let (a_high, a_low) = split(a);
    let (b_high, b_low) = split(b);
    let error = ((a_high * b_high - product) + a_high * b_low + a_low * b_high) + a_low * b_low;
    (product, error)
}

/// A finite `value > 0` as `m * 2^e` with `m` in `[1, 2)`.
fn normal(value: f64) -> (f64, i64) {
    let (mantissa, exponent) = parts(value);
    let lead = i64::from(63 - mantissa.leading_zeros());
    (mantissa as f64 / (1u64 << lead) as f64, exponent + lead)
}

/// `mantissa * 2^exponent`, rounded.
fn f64_from(mantissa: u64, exponent: i64) -> f64 {
    let mut value = mantissa as f64;
    let mut exponent = exponent;
    while exponent < -1000 {
        value *= power_of_two(-1000);
        exponent += 1000;
    }
    while exponent > 1000 {
        value *= power_of_two(1000);
        exponent -= 1000;
    }
    value * power_of_two(exponent as i32)
}

/// An upper bound of a sum of sizes, as `m * 2^e` terms.
#[derive(Default)]
struct Bound {
    terms: Vec<(f64, i64)>,
}

impl Bound {
    fn add(&mut self, size: f64, exponent: i64) {
        if size > 0.0 {
            let (size, shift) = normal(size);
            self.terms.push((size, exponent + shift));
        }
    }

    /// Whether `m * 2^e` lies above the bound.
    fn is_below(&self, m: f64, e: i64) -> bool {
        let (m, shift) = normal(m);
        let e = e + shift;
        // Everything is measured in units of 2^e; every size lies in [1, 2).
        let mut total = 0.0;
        for (size, exponent) in &self.terms {
            if exponent - e > 1000 {
                return false;
            }
            let shift = (exponent - e).max(-1000) as i32;
            // A term far below e still counts with 2^-1000 of its size, which is more.
            total += size * 2f64.powi(shift) * (1.0 + 1e-12);
        }
        m > 2.0 * total
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_quick_exponential_keeps_its_bound() {
        let mut w = 0.0_f64;
        while w > -760.0 {
            let quick = exp_bounded(w);
            let plain = w.exp();
            assert!(
                (quick - plain).abs() <= QUICK_ERROR / 4.0 * plain + 2.0 * TINY,
                "{w}: {quick:e} {plain:e}"
            );
            w -= 0.173;
        }
        assert_eq!(exp_bounded(f64::NEG_INFINITY), 0.0);
        assert_eq!(exp_bounded(0.0), 1.0);
    }

    /// Whether the exact sum of `parts` is at least `factor` times the exact sum of `whole`,
    /// for values from 2^-1000 to 2^30 in size.
    fn reaches(parts: &[f64], factor: f64, whole: &[f64]) -> bool {
        let mut difference = Fixed::default();
        let (f_mantissa, f_exponent) = parts_of(factor);
        for part in parts {
            let (mantissa, exponent) = parts_of(*part);
            difference.add_product(u128::from(mantissa), 1, *part < 0.0, exponent);
        }
        for value in whole {
            let (mantissa, exponent) = parts_of(*value);
            difference.add_product(
                u128::from(mantissa),
                f_mantissa,
                (*value >= 0.0) == (factor > 0.0),
                exponent + f_exponent,
            );
        }
        !difference.is_negative()
    }

    fn parts_of(value: f64) -> (u64, i64) {
        parts(value.abs())
    }

    // The two tests below come from the exact sum this module replaced; the assertions are
    // the same.
    #[test]
    fn a_sum_reaches_a_product_exactly_at_it() {
        assert!(reaches(&[1.0], 0.5, &[2.0]));
        assert!(!reaches(&[1.0], 0.5_f64.next_up(), &[2.0]));
        // The exact product of the f64 values 0.1 and 3 is
        // 0.3000000000000000166533453693773481063544750213623046875, halfway between the f64
        // values 0.3 (below) and 0.30000000000000004 (above, the rounded product). The f64 0.3
        // misses it, the rounded product reaches it.
        let product = 0.1_f64 * 3.0;
        assert_eq!(product.next_down(), 0.3);
        assert!(reaches(&[product], 0.1, &[3.0]));
        assert!(!reaches(&[0.3], 0.1, &[3.0]));
    }

    #[test]
    fn a_tiny_rest_of_the_whole_is_not_lost() {
        // Shares 1, 1 and e^-40: half the whole is 1 + e^-40 / 2, which one share misses.
        let tiny = (-40.0_f64).exp();
        let whole = [1.0, 1.0, tiny];
        assert!(!reaches(&[1.0], 0.5, &whole));
        assert!(reaches(&[1.0, 1.0], 0.5, &whole));
        // Rounded, 2 + e^-40 is 2, and one share would seem to reach half of it.
        assert_eq!(2.0 + tiny, 2.0);
    }

    /// Weights a ranking can hold: near ties down to the smallest float, shares far below
    /// the smallest float, and weights so low that only their order counts.
    const PALETTE: [f64; 21] = [
        0.0,
        -TINY,
        -1.401_298_464_324_817e-45,
        -1e-20,
        -5.960_464_477_539_063e-8,
        -1.0,
        -1.000_000_119_209_29,
        -2.0,
        -10.0,
        -40.0,
        -50.0,
        -700.0,
        -745.0,
        -746.0,
        -1000.0,
        -2048.5,
        -3000.0,
        -1_048_576.0,
        -1e30,
        -3.402_823_466_385_288_6e38,
        f64::NEG_INFINITY,
    ];

    /// Every ranking `0, a, b, c` with `a >= b >= c` from the palette (and the shorter
    /// ones), every p a step of the ranking lies at and two floats to either side of it,
    /// and a few fixed p: the filter keeps what the reference keeps.
    #[test]
    fn top_p_keeps_what_the_reference_keeps_on_a_raster_of_weights() {
        let mut rankings: Vec<Vec<f64>> = vec![vec![0.0]];
        for length in 1..=3 {
            let mut next = Vec::new();
            for ranking in rankings.iter().filter(|r| r.len() == length) {
                let last = *ranking.last().unwrap();
                for weight in PALETTE.iter().filter(|w| **w <= last) {
                    let mut longer = ranking.clone();
                    longer.push(*weight);
                    next.push(longer);
                }
            }
            rankings.extend(next);
        }
        let fixed = [
            TINY,
            2f64.powi(-60),
            0.25,
            1.0 / 3.0,
            0.5_f64.next_down(),
            0.5,
            0.5_f64.next_up(),
            0.9,
            1.0 - UNIT,
        ];
        let mut cases = 0;
        for weights in &rankings {
            let mut ps: Vec<f64> = fixed.to_vec();
            for k in 1..weights.len() {
                let border = crate::reference::border(weights, k);
                let mut p = border.next_down().next_down();
                for _ in 0..5 {
                    ps.push(p);
                    p = p.next_up();
                }
            }
            for p in ps.into_iter().filter(|p| *p > 0.0 && *p < 1.0) {
                let expected = crate::reference::kept(weights, p);
                assert_eq!(kept(weights, p), expected, "{weights:?} p = {p:e}");
                cases += 1;
            }
        }
        assert!(cases > 20_000, "{cases}");
    }

    /// `m` tokens of weight 0 and `r` of one lower weight, at every p of the form `j / (m +
    /// r)` and next to it: the exact ties of the counts and the rests below them.
    #[test]
    fn top_p_keeps_what_the_reference_keeps_for_groups_of_equal_weights() {
        for m in 1..=4 {
            for r in 1..=4 {
                for low in PALETTE.iter().skip(1) {
                    let mut weights = vec![0.0; m];
                    weights.extend(std::iter::repeat_n(*low, r));
                    for j in 1..(m + r) {
                        let center = j as f64 / (m + r) as f64;
                        for p in [center.next_down(), center, center.next_up()] {
                            let expected = crate::reference::kept(&weights, p);
                            assert_eq!(kept(&weights, p), expected, "{weights:?} p = {p:e}");
                        }
                    }
                }
            }
        }
    }

    /// The computed shares keep the error bounds the exact look relies on, by a wide
    /// margin: `m` near 0 to `2^-96` of itself, a share far from 0 to `2^-94` of itself.
    #[test]
    fn the_shares_keep_their_error_bounds() {
        use crate::reference::{Big, exp};
        let mut weights: Vec<f64> = (0..=340).map(|j| -f64::from(j) / 1000.0).collect();
        weights.extend((1..=1074).map(|k| -(2f64.powi(-k))));
        weights.extend((0..1300).map(|j| -0.341 - f64::from(j) * 1.5737));
        weights.extend([
            -0.346_573_590_279_972_7,
            -0.346_573_590_279_972_6,
            -745.0,
            -2048.0,
        ]);
        for w in weights {
            let Share::Computed { scale, m, near } = Share::of(w) else {
                panic!("{w} has no computed share");
            };
            let exact = exp(&Big::from_f64(w));
            let one = Big::from_u64(1);
            let m_big = Big::from_f64(m.hi).add(&Big::from_f64(m.lo));
            let (error, size, allowed) = if near {
                let m_exact = exact.sub(&one);
                (m_big.sub(&m_exact).abs(), m_exact.abs(), -96)
            } else {
                let share = one.add(&m_big).shifted(scale);
                (share.sub(&exact).abs(), exact, -94)
            };
            assert!(
                error.is_zero() || error.top() < size.top() + allowed,
                "{w}: error 2^{} of 2^{}",
                error.top(),
                size.top()
            );
        }
    }

    #[test]
    fn exact_ties_are_found_by_their_counts() {
        // Shares 1 and 1: one of two reaches one half exactly.
        assert_eq!(kept(&[0.0, 0.0], 0.5), 1);
        assert_eq!(kept(&[0.0, 0.0], 0.5_f64.next_up()), 2);
        assert_eq!(kept(&[0.0; 4], 0.25), 1);
        assert_eq!(kept(&[0.0; 4], 0.75), 3);
        assert_eq!(kept(&[0.0; 3], 1.0 / 3.0), 1);
    }
}
