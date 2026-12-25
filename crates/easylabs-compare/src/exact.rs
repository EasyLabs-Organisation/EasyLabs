//! Exact sums of floats times whole numbers, and their division by whole numbers rounded
//! once.
//!
//! Every finite float is a whole multiple of `2^-1074`. A sum of floats, each times a whole
//! number, is therefore a whole number of units of `2^-1076` (two bits more, for halving),
//! and it is kept as one: [`Exact`] holds it in two's complement over 4096 bits, enough for
//! a sum of products of the largest floats with whole numbers up to `2^64`, multiplied by
//! two more such numbers, and room to bring numbers with different divisors to one common
//! divisor ([`Fractions`]). Nothing is ever rounded until [`Exact::round`] divides the sum by
//! whole numbers and rounds the quotient once, ties to even, to the nearest float, below
//! the normal range as well, and says whether the result is exact.

use std::cmp::Ordering;

const LIMBS: usize = 64;
/// The most bits the size of a number brought to a common divisor may have: the sums of
/// the statistics multiply it by counts up to `2^64` and add up to `2^64` of them, and the
/// result still has to fit with its sign.
const COMMON_BITS: i64 = 64 * LIMBS as i64 - 160;
/// The value of the lowest bit is `2^-UNIT_BITS`.
const UNIT_BITS: i64 = 1076;
/// The bits below the unit a quotient is computed with before it is rounded.
const EXTRA_BITS: i64 = 64;

/// A whole number of units of `2^-1076`, exactly.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Exact {
    limbs: [u64; LIMBS],
}

impl std::fmt::Debug for Exact {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "Exact({:e})", self.round(&[]).value)
    }
}

/// A quotient rounded to a float.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Rounded {
    /// The nearest float, ties to even; an infinity if the quotient is beyond the largest.
    pub value: f64,
    /// Whether the quotient is exactly that float.
    pub exact: bool,
}

impl Rounded {
    /// Whether the quotient had to be rounded below the normal range of floats, where a
    /// float keeps fewer than 53 bits: the rounding then depends on the size of the
    /// values, not only on their ratios.
    pub(crate) fn lost_below_normal(&self) -> bool {
        !self.exact && self.value.abs() < f64::MIN_POSITIVE
    }
}

impl Default for Exact {
    fn default() -> Self {
        Self { limbs: [0; LIMBS] }
    }
}

impl Exact {
    /// The sum of `values`, exactly.
    pub(crate) fn sum(values: impl IntoIterator<Item = f64>) -> Self {
        let mut sum = Self::default();
        for value in values {
            sum.add_times(value, 1);
        }
        sum
    }

    /// Adds `value * factor` for a finite `value`.
    pub(crate) fn add_times(&mut self, value: f64, factor: u64) {
        let (mantissa, exponent, negative) = parts(value);
        let product = u128::from(mantissa) * u128::from(factor);
        self.add_shifted(product, exponent + UNIT_BITS, negative);
    }

    /// Adds `other`.
    pub(crate) fn add(&mut self, other: &Self) {
        let mut carry = false;
        for (limb, piece) in self.limbs.iter_mut().zip(other.limbs) {
            let (value, first) = limb.overflowing_add(piece);
            let (value, second) = value.overflowing_add(u64::from(carry));
            *limb = value;
            carry = first || second;
        }
    }

    /// `-self`.
    pub(crate) fn negated(&self) -> Self {
        let mut out = Self::default();
        let mut carry = true;
        for (slot, limb) in out.limbs.iter_mut().zip(self.limbs) {
            let (value, overflow) = (!limb).overflowing_add(u64::from(carry));
            *slot = value;
            carry = overflow;
        }
        out
    }

    /// `self * factor`.
    pub(crate) fn times(&self, factor: u64) -> Self {
        let (negative, magnitude) = self.sign_and_magnitude();
        let mut out = Self::default();
        let mut carry = 0u128;
        for (slot, limb) in out.limbs.iter_mut().zip(magnitude) {
            let value = u128::from(limb) * u128::from(factor) + carry;
            *slot = value as u64;
            carry = value >> 64;
        }
        if negative { out.negated() } else { out }
    }

    /// The sign: below, at or above 0.
    pub(crate) fn signum(&self) -> Ordering {
        if self.limbs[LIMBS - 1] >> 63 == 1 {
            Ordering::Less
        } else if self.limbs.iter().all(|limb| *limb == 0) {
            Ordering::Equal
        } else {
            Ordering::Greater
        }
    }

    /// The number divided by every one of `divisors` (above 0), rounded once to the nearest
    /// float, ties to even.
    pub(crate) fn round(&self, divisors: &[u64]) -> Rounded {
        self.round_scaled(divisors, 0)
    }

    /// The number times `2^power`, divided by every one of `divisors` (above 0), rounded
    /// once to the nearest float, ties to even.
    pub(crate) fn round_scaled(&self, divisors: &[u64], power: i64) -> Rounded {
        let (negative, magnitude) = self.sign_and_magnitude();
        round_limbs(negative, &magnitude, UNIT_BITS - power, divisors)
    }

    /// The number divided by every one of `divisors`, as `(m, e)` with the quotient
    /// `m * 2^e`, `m` rounded once to 53 bits and far inside the range of floats: no
    /// quotient is too large or too small for it. `(0, 0)` for 0.
    pub(crate) fn round_wide(&self, divisors: &[u64]) -> (f64, i64) {
        let (negative, magnitude) = self.sign_and_magnitude();
        wide(negative, &magnitude, UNIT_BITS, divisors)
    }

    /// The power of two of the size: `e` with `2^e <= |self| < 2^(e + 1)`; `None` for 0.
    #[cfg(test)]
    fn exponent(&self) -> Option<i64> {
        let (_, magnitude) = self.sign_and_magnitude();
        Some(highest_bit(&magnitude)? - UNIT_BITS)
    }

    /// The number of bits of the size, as a whole number of units: 0 for 0.
    fn size_bits(&self) -> i64 {
        let (_, magnitude) = self.sign_and_magnitude();
        highest_bit(&magnitude).map_or(0, |top| top + 1)
    }

    /// `self / divisor` (above 0), if the division leaves no rest.
    fn divided_exactly(&self, divisor: u64) -> Option<Self> {
        let (negative, magnitude) = self.sign_and_magnitude();
        let mut out = Self::default();
        let mut rest = 0u128;
        for (slot, limb) in out.limbs.iter_mut().zip(magnitude).rev() {
            let value = (rest << 64) | u128::from(limb);
            *slot = (value / u128::from(divisor)) as u64;
            rest = value % u128::from(divisor);
        }
        (rest == 0).then(|| if negative { out.negated() } else { out })
    }

    fn add_shifted(&mut self, value: u128, shift: i64, negative: bool) {
        if value == 0 {
            return;
        }
        let shift = usize::try_from(shift).unwrap_or(0);
        let (word, bit) = (shift / 64, (shift % 64) as u32);
        let mut pieces = [0u64; 3];
        pieces[0] = (value as u64) << bit;
        pieces[1] = ((value >> 64) as u64) << bit;
        if bit > 0 {
            pieces[1] |= (value as u64) >> (64 - bit);
            pieces[2] = ((value >> 64) as u64) >> (64 - bit);
        }
        let mut carry = false;
        for (index, limb) in self.limbs.iter_mut().enumerate().skip(word) {
            let piece = pieces.get(index - word).copied();
            if piece.is_none() && !carry {
                break;
            }
            let piece = piece.unwrap_or(0);
            let (next, first, second);
            if negative {
                (next, first) = limb.overflowing_sub(piece);
                let (after, borrow) = next.overflowing_sub(u64::from(carry));
                *limb = after;
                second = borrow;
            } else {
                (next, first) = limb.overflowing_add(piece);
                let (after, overflow) = next.overflowing_add(u64::from(carry));
                *limb = after;
                second = overflow;
            }
            carry = first || second;
        }
    }

    fn sign_and_magnitude(&self) -> (bool, [u64; LIMBS]) {
        if self.signum() == Ordering::Less {
            (true, self.negated().limbs)
        } else {
            (false, self.limbs)
        }
    }
}

/// `(-1)^negative * magnitude * 2^-unit_bits`, divided by every one of `divisors`, rounded
/// once to the nearest float, ties to even, below the normal range as well.
fn round_limbs(negative: bool, magnitude: &[u64], unit_bits: i64, divisors: &[u64]) -> Rounded {
    // The quotient with EXTRA_BITS more bits; floor(floor(x / a) / b) = floor(x / (a b)),
    // so dividing one divisor after the other and keeping whether anything was left
    // gives the quotient cut off and a sticky bit.
    // At least two bits below the one of 2^-1074, so that the guard bit lies in the
    // quotient.
    let words = 1 + usize::try_from((1076 - unit_bits - EXTRA_BITS).max(0))
        .unwrap_or(0)
        .div_ceil(64);
    let mut quotient = vec![0u64; magnitude.len() + words];
    quotient[words..].copy_from_slice(magnitude);
    let mut sticky = false;
    for divisor in divisors {
        let mut rest = 0u128;
        for limb in quotient.iter_mut().rev() {
            let value = (rest << 64) | u128::from(*limb);
            *limb = (value / u128::from(*divisor)) as u64;
            rest = value % u128::from(*divisor);
        }
        sticky |= rest != 0;
    }
    let shift = unit_bits + 64 * words as i64;
    let Some(top) = highest_bit(&quotient) else {
        return Rounded {
            value: if negative { -0.0 } else { 0.0 },
            exact: !sticky,
        };
    };
    // The lowest bit kept: 53 bits, or the bit of 2^-1074 below the normal range; it is
    // always at least bit 2, so the bit below it lies in the quotient.
    let low = (top - 52).max(shift - 1074);
    let mantissa = bits(&quotient, low, top);
    let guard = bit(&quotient, low - 1);
    let below = any_bit_below(&quotient, low - 1) || sticky;
    let up = guard && (below || mantissa & 1 == 1);
    let mantissa = mantissa + u64::from(up);
    let value = times_power(mantissa as f64, low - shift);
    Rounded {
        value: if negative { -value } else { value },
        exact: !guard && !below,
    }
}

/// `(-1)^negative * magnitude * 2^-unit_bits`, divided by every one of `divisors` (above
/// 0), as `(m, e)` with the quotient `m * 2^e`: `m` is rounded once to 53 bits and lies
/// between `2^-(1 + divisors.len())` and 2 in size, far inside the range of floats.
/// `(0, 0)` for 0.
fn wide(negative: bool, magnitude: &[u64], unit_bits: i64, divisors: &[u64]) -> (f64, i64) {
    let Some(top) = highest_bit(magnitude) else {
        return (0.0, 0);
    };
    // Each divisor d lies in [2^b, 2^(b + 1)) with b its highest bit: the quotient times
    // 2^-shift lies in (2^-divisors.len(), 2).
    let lowered: i64 = divisors
        .iter()
        .map(|divisor| 63 - i64::from(divisor.leading_zeros()))
        .sum();
    let shift = top - unit_bits - lowered;
    let rounded = round_limbs(negative, magnitude, unit_bits + shift, divisors);
    (rounded.value, shift)
}

/// The sample standard deviation (divisor `n - 1`) of the numbers `numbers[i] /
/// product(divisors)`, given exactly, as `(m, e)` with the deviation `m * 2^e` and `m` near
/// 1; `(0, 0)` for fewer than two numbers or no spread.
///
/// The deviations from the exact mean are formed exactly, as `n * x - sum(x)`, and squared
/// and summed exactly after cutting off their bits more than 2^-1100 below the largest of
/// them (a relative change of the sum of the squares below 2^-1000 times the count); the
/// variance, divided by the square of the common divisor as well, is rounded once and its
/// root once more, so `m * 2^e` is within 2^-52 of the exact deviation, relative, whatever
/// its size.
pub(crate) fn deviation(numbers: &[Exact], divisors: &[u64]) -> (f64, i64) {
    let count = numbers.len() as u64;
    if count < 2 {
        return (0.0, 0);
    }
    let mut total = Exact::default();
    for number in numbers {
        total.add(number);
    }
    let centred: Vec<[u64; LIMBS]> = numbers
        .iter()
        .map(|number| {
            let mut centred = number.times(count);
            centred.add(&total.negated());
            centred.sign_and_magnitude().1
        })
        .collect();
    let Some(top) = centred.iter().filter_map(|limbs| highest_bit(limbs)).max() else {
        return (0.0, 0);
    };
    let cut = (top - 1100).max(0);
    let mut squares = [0u64; LIMBS];
    for limbs in &centred {
        add_square(&mut squares, &shifted_down(limbs, cut));
    }
    // The squares are in units of 2^(2 cut - 2 UNIT_BITS); the variance divides them by
    // n^2 (n - 1) and by the square of the common divisor.
    let unit_bits = 2 * UNIT_BITS - 2 * cut;
    let mut all = vec![count, count, count - 1];
    for divisor in divisors {
        all.extend([*divisor, *divisor]);
    }
    let (variance, exponent) = wide(false, &squares, unit_bits, &all);
    if variance == 0.0 {
        return (0.0, 0);
    }
    // An even exponent halves exactly; the factor 2 of an odd one stays in the mantissa.
    let (variance, exponent) = if exponent.rem_euclid(2) == 1 {
        (variance * 2.0, exponent - 1)
    } else {
        (variance, exponent)
    };
    (variance.sqrt(), exponent / 2)
}

/// A number given exactly as a whole number of units over divisors: the divisors `shared`
/// are the same for every number it is brought together with, the divisors `own` are its
/// own; a divisor of 1 is no divisor.
#[derive(Debug, Clone)]
pub(crate) struct Fraction {
    pub numerator: Exact,
    pub shared: Vec<u64>,
    pub own: Vec<u64>,
}

impl Fraction {
    /// The number rounded once to the nearest float.
    pub(crate) fn round(&self) -> Rounded {
        let divisors: Vec<u64> = self.shared.iter().chain(&self.own).copied().collect();
        self.numerator.round(&divisors)
    }
}

/// Numbers over one common divisor, exactly: number `i` is `values[i] / product(divisors)`.
/// Sums, differences and deviations of such numbers need no rounding before the last one.
#[derive(Debug, Clone)]
pub(crate) struct Fractions {
    pub values: Vec<Exact>,
    pub divisors: Vec<u64>,
}

impl Fractions {
    /// Floats, exactly; their common divisor is 1.
    pub(crate) fn floats(values: &[f64]) -> Self {
        Self {
            values: values.iter().map(|value| Exact::sum([*value])).collect(),
            divisors: Vec::new(),
        }
    }

    /// The fractions `parts`, all with the same `shared` divisors, brought to one common
    /// divisor: `shared` times, for each position of the `own` divisors, the least common
    /// multiple of the divisors there. `None` if the numbers would grow too large for
    /// [`Exact`]; that needs divisors that differ in thousands of bits.
    pub(crate) fn common(parts: &[Fraction]) -> Option<Self> {
        let shared = parts
            .first()
            .map(|part| part.shared.clone())
            .unwrap_or_default();
        if parts.iter().any(|part| part.shared != shared) {
            return None;
        }
        let positions = parts.iter().map(|part| part.own.len()).max().unwrap_or(0);
        // The common multiple, as whole factors that each fit a u64.
        let mut multiple: Vec<u64> = Vec::new();
        for position in 0..positions {
            let mut factors: Vec<u64> = Vec::new();
            for part in parts {
                let divisor = part.own.get(position).copied().unwrap_or(1).max(1);
                let rest = factors.iter().fold(1u64, |product, factor| {
                    ((u128::from(product) * u128::from(*factor)) % u128::from(divisor)) as u64
                });
                // lcm(L, d) = L * d / gcd(L mod d, d).
                let factor = divisor / gcd(rest % divisor, divisor);
                if factor > 1 {
                    factors.push(factor);
                }
            }
            multiple.extend(factors);
        }
        let mut values = Vec::with_capacity(parts.len());
        for part in parts {
            let mut value = part.numerator.clone();
            for factor in &multiple {
                if value.size_bits() + 64 > COMMON_BITS {
                    return None;
                }
                value = value.times(*factor);
            }
            for divisor in part.own.iter().filter(|divisor| **divisor > 1) {
                value = value.divided_exactly(*divisor)?;
            }
            if value.size_bits() > COMMON_BITS {
                return None;
            }
            values.push(value);
        }
        let mut divisors = shared;
        divisors.extend(multiple);
        divisors.retain(|divisor| *divisor > 1);
        Some(Self { values, divisors })
    }

    /// The numbers at `indices`, over the same divisor.
    pub(crate) fn pick(&self, indices: impl IntoIterator<Item = usize>) -> Self {
        Self {
            values: indices
                .into_iter()
                .filter_map(|index| self.values.get(index).cloned())
                .collect(),
            divisors: self.divisors.clone(),
        }
    }

    /// Whether all numbers are equal, exactly.
    pub(crate) fn is_constant(&self) -> bool {
        self.values.windows(2).all(|pair| pair[0] == pair[1])
    }

    /// The exact sum of the numerators.
    pub(crate) fn total(&self) -> Exact {
        let mut sum = Exact::default();
        for value in &self.values {
            sum.add(value);
        }
        sum
    }

    /// The mean, rounded once; `None` without numbers.
    pub(crate) fn mean(&self) -> Option<Rounded> {
        let count = u64::try_from(self.values.len())
            .ok()
            .filter(|count| *count > 0)?;
        Some(self.total().round(&self.with(&[count])))
    }

    /// The common divisor followed by `more`.
    pub(crate) fn with(&self, more: &[u64]) -> Vec<u64> {
        let mut all = more.to_vec();
        all.extend_from_slice(&self.divisors);
        all
    }
}

/// The greatest common divisor.
fn gcd(mut a: u64, mut b: u64) -> u64 {
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a
}

/// `limbs` shifted down by `cut` bits, the bits below dropped.
fn shifted_down(limbs: &[u64; LIMBS], cut: i64) -> [u64; LIMBS] {
    let cut = usize::try_from(cut).unwrap_or(0);
    let (words, bits) = (cut / 64, cut % 64);
    let mut out = [0u64; LIMBS];
    for (index, slot) in out.iter_mut().enumerate() {
        let low = limbs.get(index + words).copied().unwrap_or(0);
        let high = limbs.get(index + words + 1).copied().unwrap_or(0);
        *slot = if bits == 0 {
            low
        } else {
            low >> bits | high << (64 - bits)
        };
    }
    out
}

/// Adds `value^2` to `sum`; the square has to fit.
fn add_square(sum: &mut [u64; LIMBS], value: &[u64; LIMBS]) {
    let used = value
        .iter()
        .rposition(|limb| *limb != 0)
        .map_or(0, |index| index + 1);
    for (i, first) in value.iter().enumerate().take(used) {
        let mut carry = 0u128;
        for (j, second) in value.iter().enumerate().take(used) {
            let Some(slot) = sum.get_mut(i + j) else {
                break;
            };
            let next = u128::from(*first) * u128::from(*second) + u128::from(*slot) + carry;
            *slot = next as u64;
            carry = next >> 64;
        }
        for slot in sum.iter_mut().skip(i + used) {
            if carry == 0 {
                break;
            }
            let next = u128::from(*slot) + carry;
            *slot = next as u64;
            carry = next >> 64;
        }
    }
}

/// A finite float as `mantissa * 2^exponent` and its sign, the mantissa below 2^53.
fn parts(value: f64) -> (u64, i64, bool) {
    let bits = value.to_bits();
    let biased = ((bits >> 52) & 0x7ff) as i64;
    let fraction = bits & ((1u64 << 52) - 1);
    let negative = bits >> 63 == 1;
    if biased == 0 {
        (fraction, -1074, negative)
    } else {
        (fraction | (1u64 << 52), biased - 1075, negative)
    }
}

/// The index of the highest set bit.
fn highest_bit(limbs: &[u64]) -> Option<i64> {
    let index = limbs.iter().rposition(|limb| *limb != 0)?;
    Some(64 * index as i64 + 63 - i64::from(limbs[index].leading_zeros()))
}

fn bit(limbs: &[u64], index: i64) -> bool {
    usize::try_from(index)
        .ok()
        .and_then(|index| {
            limbs
                .get(index / 64)
                .map(|limb| limb >> (index % 64) & 1 == 1)
        })
        .unwrap_or(false)
}

/// The bits from `low` to `high` (at most 53 of them) as a number.
fn bits(limbs: &[u64], low: i64, high: i64) -> u64 {
    let mut out = 0u64;
    for index in (low..=high).rev() {
        out = out << 1 | u64::from(bit(limbs, index));
    }
    out
}

fn any_bit_below(limbs: &[u64], index: i64) -> bool {
    let Ok(index) = usize::try_from(index) else {
        return false;
    };
    let (word, bit) = (index / 64, index % 64);
    limbs.iter().take(word).any(|limb| *limb != 0)
        || limbs
            .get(word)
            .is_some_and(|limb| bit > 0 && limb & ((1u64 << bit) - 1) != 0)
}

/// `value * 2^power`, rounded once to the nearest float, ties to even: an infinity beyond
/// the largest float, and rounded only where the result falls below the normal range.
pub(crate) fn times_power(value: f64, power: i64) -> f64 {
    if value == 0.0 || !value.is_finite() {
        return value;
    }
    // value = m * 2^e with m in [1, 2), found exactly.
    let (mantissa, exponent, negative) = parts(value);
    let top = 63 - i64::from(mantissa.leading_zeros());
    let unit = mantissa as f64 / 2f64.powi(top as i32);
    let unit = if negative { -unit } else { unit };
    let result = exponent + top + power;
    if result > 1023 {
        unit * f64::INFINITY
    } else if result >= -1022 {
        unit * 2f64.powi(result as i32)
    } else if result >= -2096 {
        // The first step is exact, the second rounds once.
        unit * 2f64.powi((result + 1074) as i32) * f64::from_bits(1)
    } else {
        unit * 0.0
    }
}
/// `n_a * sum(b) - n_b * sum(a)`, exactly: the difference of the means `mean(b) -
/// mean(a)` times `n_a * n_b`.
pub(crate) fn scaled_difference(a: &[f64], b: &[f64]) -> Exact {
    scaled_difference_of(&Fractions::floats(a), &Fractions::floats(b))
}

/// The same for numbers over one common divisor: the difference of the means times `n_a *
/// n_b` and the common divisor. `a` and `b` have to share their divisor.
pub(crate) fn scaled_difference_of(a: &Fractions, b: &Fractions) -> Exact {
    debug_assert_eq!(a.divisors, b.divisors);
    let (count_a, count_b) = (a.values.len() as u64, b.values.len() as u64);
    let mut sum = b.total().times(count_a);
    sum.add(&a.total().times(count_b).negated());
    sum
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sums_are_exact_and_round_once() {
        let u = f64::EPSILON;
        assert_eq!(
            Exact::sum([1.0, u / 2.0, u * u / 4.0]).round(&[]).value,
            1.0 + u
        );
        assert_eq!(Exact::sum([1.0, u / 2.0]).round(&[]).value, 1.0);
        assert!(!Exact::sum([1.0, u / 2.0]).round(&[]).exact);
        assert_eq!(
            Exact::sum([1e300, 1.0, -1e300]).round(&[]),
            Rounded {
                value: 1.0,
                exact: true
            }
        );
        assert_eq!(Exact::sum([f64::MAX, f64::MAX]).round(&[2]).value, f64::MAX);
        assert_eq!(
            Exact::sum([f64::MAX, f64::MAX]).round(&[]).value,
            f64::INFINITY
        );
        let tiny = f64::from_bits(1);
        assert_eq!(Exact::sum([tiny, tiny, tiny]).round(&[3]).value, tiny);
        // 3 * 2^-1074 / 2 lies halfway between 2^-1074 and 2^-1073: ties to even.
        let half = Exact::sum([tiny, tiny, tiny]).round(&[2]);
        assert_eq!(half.value, 2.0 * tiny);
        assert!(half.lost_below_normal());
        assert_eq!(Exact::sum([1.0]).round(&[3]).value, 1.0 / 3.0);
        assert_eq!(Exact::sum([-1.0]).round(&[3]).value, -1.0 / 3.0);
        assert_eq!(Exact::sum([2.0]).round(&[3, 7]).value, 2.0 / 21.0);
        let big = u64::MAX;
        assert_eq!(Exact::sum([1.0]).times(big).round(&[big]).value, 1.0);
        assert_eq!(Exact::default().round(&[5]).value, 0.0);
        assert_eq!(Exact::sum([0.1; 10]).round(&[]).value, 1.0);
        assert_eq!(Exact::sum([]).round(&[]).value, 0.0);
        // Scaled by a power of two before the one rounding.
        assert_eq!(Exact::sum([6.0]).round_scaled(&[], -1076).value, 2.0 * tiny);
        assert_eq!(
            Exact::sum([tiny]).round_scaled(&[3], 2000).value,
            2f64.powi(926) / 3.0
        );
        assert_eq!(
            Exact::sum([f64::MAX]).round_scaled(&[], 1).value,
            f64::INFINITY
        );
        assert_eq!(Exact::sum([-1.5]).exponent(), Some(0));
        assert_eq!(Exact::sum([tiny]).exponent(), Some(-1074));
        assert_eq!(Exact::default().exponent(), None);
    }

    #[test]
    fn one_division_is_the_division_of_floats() {
        for x in [
            3.0 * 2f64.powi(30),
            3.0 * 2f64.powi(459),
            1.0,
            7.0,
            1e300,
            1e-300,
        ] {
            for d in [3u64, 5, 7, 10, 15] {
                assert_eq!(Exact::sum([x]).round(&[d]).value, x / d as f64, "{x} / {d}");
            }
        }
    }

    #[test]
    fn powers_of_two_round_once() {
        let tiny = f64::from_bits(1);
        assert_eq!(times_power(1.5, -1074), 2.0 * tiny);
        assert_eq!(times_power(1.0, -1075), 0.0);
        assert_eq!(times_power(1.0 + f64::EPSILON, -1075), tiny);
        assert_eq!(times_power(tiny, 1074), 1.0);
        assert_eq!(times_power(tiny, 2097), 2f64.powi(1023));
        assert_eq!(times_power(-3.0, 1023), f64::NEG_INFINITY);
        assert_eq!(times_power(-3.0, -3000), -0.0);
        assert!(times_power(-3.0, -3000).is_sign_negative());
    }

    #[test]
    fn the_deviation_is_close_to_the_exact_one() {
        let exact = |values: &[f64]| -> Vec<Exact> {
            values.iter().map(|value| Exact::sum([*value])).collect()
        };
        let deviation = |numbers: &[Exact], power: i64| {
            let (root, exponent) = deviation(numbers, &[]);
            times_power(root, exponent + power)
        };
        // 1, 2, 3: the deviation is 1.
        assert_eq!(deviation(&exact(&[1.0, 2.0, 3.0]), 0), 1.0);
        assert_eq!(deviation(&exact(&[1.0, 2.0, 3.0]), -1), 0.5);
        // Far below the size of the values: 1e200 + {0, 2^k, 2 * 2^k} has the deviation
        // 2^k, even where 2^k is far below what 1e200 can hold.
        let base = 2f64.powi(600);
        let numbers: Vec<Exact> = (0..3)
            .map(|i| Exact::sum([base, f64::from(i) * 2f64.powi(-600)]))
            .collect();
        assert_eq!(deviation(&numbers, 600), 1.0);
        assert_eq!(deviation(&exact(&[5.0, 5.0, 5.0]), 0), 0.0);
        assert_eq!(deviation(&exact(&[5.0]), 0), 0.0);
        let tiny = f64::from_bits(1);
        assert_eq!(
            deviation(&exact(&[tiny, 2.0 * tiny, 3.0 * tiny]), 1074),
            1.0
        );
    }

    fn fraction(value: f64, shared: &[u64], own: &[u64]) -> Fraction {
        let mut numerator = Exact::sum([value]);
        for divisor in shared.iter().chain(own) {
            numerator = numerator.times(*divisor);
        }
        Fraction {
            numerator,
            shared: shared.to_vec(),
            own: own.to_vec(),
        }
    }

    #[test]
    fn fractions_come_to_the_least_common_divisor() {
        // 1/3 + ..., written as (value * d) / d: the common divisor is 2 * lcm(3, 5, 1) and
        // lcm(4, 6, 4) at the second position.
        let parts = [
            fraction(1.0, &[2], &[3, 4]),
            fraction(2.0, &[2], &[5, 6]),
            fraction(-0.5, &[2], &[1, 4]),
        ];
        let common = Fractions::common(&parts).unwrap();
        let product: u64 = common.divisors.iter().product();
        assert_eq!(product, 2 * 15 * 12);
        for (value, part) in common.values.iter().zip(&parts) {
            assert_eq!(value.round(&common.divisors), part.round());
        }
        assert_eq!(
            common.values,
            [1.0, 2.0, -0.5]
                .iter()
                .map(|value| Exact::sum([*value]).times(product))
                .collect::<Vec<_>>()
        );
        // Two numbers whose exact mean is 1/3 + 1/5 rounded once.
        let two = Fractions::common(&[
            Fraction {
                numerator: Exact::sum([1.0]),
                shared: Vec::new(),
                own: vec![3],
            },
            Fraction {
                numerator: Exact::sum([1.0]),
                shared: Vec::new(),
                own: vec![5],
            },
        ])
        .unwrap();
        assert_eq!(two.mean().unwrap().value, 4.0 / 15.0);
        assert!(!two.is_constant());
        // Divisors without a common factor that differ in thousands of bits are refused.
        // The largest powers of distinct odd primes below 2^64: no two share a factor, and
        // each has at least 57 bits (56 for 139): together far more than fits.
        let primes: Vec<u64> = [
            3u64, 5, 7, 11, 13, 17, 19, 23, 29, 31, 37, 41, 43, 47, 53, 59, 61, 67, 71, 73, 79, 83,
            89, 97, 101, 103, 107, 109, 113, 127, 131, 137, 139, 149,
        ]
        .iter()
        .map(|prime| {
            let mut power = *prime;
            while let Some(next) = power.checked_mul(*prime) {
                power = next;
            }
            assert!(power >= 1 << 56);
            power
        })
        .collect();
        let many: Vec<Fraction> = primes
            .iter()
            .map(|prime| Fraction {
                numerator: Exact::sum([f64::MAX]),
                shared: Vec::new(),
                own: vec![*prime],
            })
            .collect();
        assert!(Fractions::common(&many).is_none());
        assert!(Fractions::common(&many[..4]).is_some());
    }

    #[test]
    fn the_deviation_of_fractions_divides_by_the_common_divisor() {
        // 1/3, 2/3, 3/3: the deviation is 1/3.
        let numbers: Vec<Exact> = [1.0, 2.0, 3.0].iter().map(|v| Exact::sum([*v])).collect();
        let (root, exponent) = deviation(&numbers, &[3]);
        assert_eq!(times_power(root, exponent), 1.0 / 3.0);
        let (root, exponent) = deviation(&numbers, &[u64::MAX, u64::MAX]);
        let expected = 1.0 / (u64::MAX as f64).powi(2);
        let found = times_power(root, exponent);
        assert!(
            (found - expected).abs() <= 4.0 * f64::EPSILON * expected,
            "{found:e}"
        );
    }

    #[test]
    fn the_signs_and_differences_are_exact() {
        let tiny = f64::from_bits(1);
        let difference = scaled_difference(&[1e200, tiny, 0.0], &[1e200, 2.0 * tiny, 0.0]);
        assert_eq!(difference.signum(), Ordering::Greater);
        assert_eq!(difference.round(&[9]).value, 0.0);
        let difference = scaled_difference(&[1e200, 1e-200, 0.0], &[1e200, 2e-200, 0.0]);
        assert_eq!(difference.round(&[3, 3]).value, 1e-200 / 3.0);
        assert_eq!(
            scaled_difference(&[1.0, 2.0], &[2.0, 1.0]).signum(),
            Ordering::Equal
        );
    }
}
