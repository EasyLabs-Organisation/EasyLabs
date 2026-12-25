//! An independent calculation of top-p in high precision, for the tests.
//!
//! Numbers are `±m * 2^e` with a whole number `m` of at most [`PRECISION`] bits, cut
//! towards zero after every operation. `e^w` comes from its Taylor series after taking out
//! whole multiples of `ln 2`, which is summed from its own series. Nothing here uses the
//! code under test or the `f64` exponential.
#![allow(dead_code)]

use std::cmp::Ordering;
use std::collections::HashMap;
use std::sync::OnceLock;

/// The bits a number keeps: enough for a difference of two shares at 2^-1074 of them.
pub const PRECISION: u64 = 1280;

/// A number `±magnitude * 2^exponent`; the magnitude is little-endian, without leading zero
/// limbs, and empty for 0.
#[derive(Clone, Debug)]
pub struct Big {
    negative: bool,
    magnitude: Vec<u64>,
    exponent: i64,
}

impl Big {
    pub fn zero() -> Self {
        Self {
            negative: false,
            magnitude: Vec::new(),
            exponent: 0,
        }
    }

    pub fn from_u64(value: u64) -> Self {
        Self {
            negative: false,
            magnitude: vec![value],
            exponent: 0,
        }
        .normalized()
    }

    /// A finite float, exactly.
    pub fn from_f64(value: f64) -> Self {
        assert!(value.is_finite(), "{value}");
        let bits = value.to_bits();
        let biased = ((bits >> 52) & 0x7ff) as i64;
        let fraction = bits & ((1u64 << 52) - 1);
        let (mantissa, exponent) = if biased == 0 {
            (fraction, -1074)
        } else {
            (fraction | (1u64 << 52), biased - 1075)
        };
        Self {
            negative: value < 0.0,
            magnitude: vec![mantissa],
            exponent,
        }
        .normalized()
    }

    pub fn is_zero(&self) -> bool {
        self.magnitude.is_empty()
    }

    pub fn is_negative(&self) -> bool {
        self.negative && !self.is_zero()
    }

    fn bits(&self) -> u64 {
        match self.magnitude.last() {
            None => 0,
            Some(top) => {
                64 * (self.magnitude.len() as u64 - 1) + (64 - u64::from(top.leading_zeros()))
            }
        }
    }

    /// The exponent of the highest bit: the number lies in `[2^top, 2^(top + 1))` in size.
    pub fn top(&self) -> i64 {
        self.exponent + self.bits() as i64 - 1
    }

    fn normalized(mut self) -> Self {
        while self.magnitude.last() == Some(&0) {
            self.magnitude.pop();
        }
        if self.magnitude.is_empty() {
            self.negative = false;
            self.exponent = 0;
            return self;
        }
        let bits = self.bits();
        if bits > PRECISION {
            let cut = bits - PRECISION;
            self.magnitude = shift_right(&self.magnitude, cut);
            self.exponent += cut as i64;
        }
        // Take trailing zero limbs into the exponent.
        let zeros = self.magnitude.iter().take_while(|limb| **limb == 0).count();
        if zeros > 0 {
            self.magnitude.drain(..zeros);
            self.exponent += 64 * zeros as i64;
        }
        self
    }

    pub fn neg(mut self) -> Self {
        self.negative = !self.negative;
        self.normalized()
    }

    pub fn shifted(mut self, by: i64) -> Self {
        if !self.is_zero() {
            self.exponent += by;
        }
        self
    }

    pub fn add(&self, other: &Self) -> Self {
        if self.is_zero() {
            return other.clone();
        }
        if other.is_zero() {
            return self.clone();
        }
        // An addend far below the precision of the other is dropped, as cutting would.
        let gap = PRECISION as i64 + 64;
        if self.top() - other.top() > gap {
            return self.clone();
        }
        if other.top() - self.top() > gap {
            return other.clone();
        }
        let exponent = self.exponent.min(other.exponent);
        let a = shift_left(&self.magnitude, (self.exponent - exponent) as u64);
        let b = shift_left(&other.magnitude, (other.exponent - exponent) as u64);
        let (negative, magnitude) = if self.negative == other.negative {
            (self.negative, add_magnitudes(&a, &b))
        } else {
            match compare_magnitudes(&a, &b) {
                Ordering::Equal => return Self::zero(),
                Ordering::Greater => (self.negative, sub_magnitudes(&a, &b)),
                Ordering::Less => (other.negative, sub_magnitudes(&b, &a)),
            }
        };
        Self {
            negative,
            magnitude,
            exponent,
        }
        .normalized()
    }

    pub fn sub(&self, other: &Self) -> Self {
        self.add(&other.clone().neg())
    }

    pub fn mul(&self, other: &Self) -> Self {
        if self.is_zero() || other.is_zero() {
            return Self::zero();
        }
        let mut out = vec![0u64; self.magnitude.len() + other.magnitude.len()];
        for (i, a) in self.magnitude.iter().enumerate() {
            let mut carry = 0u128;
            for (j, b) in other.magnitude.iter().enumerate() {
                let value = u128::from(out[i + j]) + u128::from(*a) * u128::from(*b) + carry;
                out[i + j] = value as u64;
                carry = value >> 64;
            }
            out[i + other.magnitude.len()] = carry as u64;
        }
        Self {
            negative: self.negative != other.negative,
            magnitude: out,
            exponent: self.exponent + other.exponent,
        }
        .normalized()
    }

    /// Division by a whole number above 0, cut to the precision.
    pub fn div_small(&self, divisor: u64) -> Self {
        if self.is_zero() {
            return Self::zero();
        }
        let extra = PRECISION + 64;
        let wide = shift_left(&self.magnitude, extra);
        let mut out = vec![0u64; wide.len()];
        let mut rest = 0u128;
        for index in (0..wide.len()).rev() {
            let value = (rest << 64) | u128::from(wide[index]);
            out[index] = (value / u128::from(divisor)) as u64;
            rest = value % u128::from(divisor);
        }
        Self {
            negative: self.negative,
            magnitude: out,
            exponent: self.exponent - extra as i64,
        }
        .normalized()
    }

    pub fn cmp(&self, other: &Self) -> Ordering {
        let difference = self.sub(other);
        if difference.is_zero() {
            Ordering::Equal
        } else if difference.negative {
            Ordering::Less
        } else {
            Ordering::Greater
        }
    }

    /// The nearest float, or close to it (the top 64 bits, rounded once more).
    pub fn to_f64(&self) -> f64 {
        if self.is_zero() {
            return 0.0;
        }
        let bits = self.bits();
        let (top, exponent) = if bits > 64 {
            let cut = bits - 64;
            (
                shift_right(&self.magnitude, cut)[0],
                self.exponent + cut as i64,
            )
        } else {
            (self.magnitude[0], self.exponent)
        };
        let mut value = top as f64;
        let mut exponent = exponent;
        while exponent > 600 {
            value *= 2f64.powi(600);
            exponent -= 600;
        }
        while exponent < -600 {
            value *= 2f64.powi(-600);
            exponent += 600;
        }
        value *= 2f64.powi(exponent as i32);
        if self.negative { -value } else { value }
    }
}

fn shift_left(limbs: &[u64], by: u64) -> Vec<u64> {
    let (words, bits) = ((by / 64) as usize, (by % 64) as u32);
    let mut out = vec![0u64; limbs.len() + words + 1];
    for (index, limb) in limbs.iter().enumerate() {
        out[index + words] |= limb << bits;
        if bits > 0 {
            out[index + words + 1] |= limb >> (64 - bits);
        }
    }
    out
}

fn shift_right(limbs: &[u64], by: u64) -> Vec<u64> {
    let (words, bits) = ((by / 64) as usize, (by % 64) as u32);
    if words >= limbs.len() {
        return Vec::new();
    }
    let mut out = vec![0u64; limbs.len() - words];
    for index in 0..out.len() {
        out[index] = limbs[index + words] >> bits;
        if bits > 0 && index + words + 1 < limbs.len() {
            out[index] |= limbs[index + words + 1] << (64 - bits);
        }
    }
    out
}

fn add_magnitudes(a: &[u64], b: &[u64]) -> Vec<u64> {
    let mut out = vec![0u64; a.len().max(b.len()) + 1];
    let mut carry = 0u128;
    for (index, slot) in out.iter_mut().enumerate() {
        let value = u128::from(*a.get(index).unwrap_or(&0))
            + u128::from(*b.get(index).unwrap_or(&0))
            + carry;
        *slot = value as u64;
        carry = value >> 64;
    }
    out
}

/// `a - b` for `a >= b`.
fn sub_magnitudes(a: &[u64], b: &[u64]) -> Vec<u64> {
    let mut out = vec![0u64; a.len()];
    let mut borrow = false;
    for (index, slot) in out.iter_mut().enumerate() {
        let (value, first) = a[index].overflowing_sub(*b.get(index).unwrap_or(&0));
        let (value, second) = value.overflowing_sub(u64::from(borrow));
        *slot = value;
        borrow = first || second;
    }
    out
}

fn compare_magnitudes(a: &[u64], b: &[u64]) -> Ordering {
    let length = a.len().max(b.len());
    for index in (0..length).rev() {
        let (x, y) = (*a.get(index).unwrap_or(&0), *b.get(index).unwrap_or(&0));
        if x != y {
            return x.cmp(&y);
        }
    }
    Ordering::Equal
}

/// `ln 2 = sum over k >= 1 of 1 / (k 2^k)`.
pub fn ln2() -> &'static Big {
    static LN2: OnceLock<Big> = OnceLock::new();
    LN2.get_or_init(|| {
        let mut sum = Big::zero();
        for k in 1..=(PRECISION as i64 + 80) {
            let term = Big::from_u64(1).shifted(-k).div_small(k as u64);
            sum = sum.add(&term);
        }
        sum
    })
}

/// `e^w` for an exact `w` of at most 2^24 in size.
pub fn exp(w: &Big) -> Big {
    if w.is_zero() {
        return Big::from_u64(1);
    }
    assert!(w.top() < 24, "the reference computes e^w for |w| < 2^24");
    let n = (w.to_f64() / std::f64::consts::LN_2).round() as i64;
    let multiple = ln2().mul(&Big::from_u64(n.unsigned_abs()));
    let r = if n < 0 {
        w.add(&multiple)
    } else {
        w.sub(&multiple)
    };
    let mut term = Big::from_u64(1);
    let mut sum = Big::from_u64(1);
    for k in 1.. {
        term = term.mul(&r).div_small(k);
        if term.is_zero() || term.top() < -(PRECISION as i64) - 16 {
            break;
        }
        sum = sum.add(&term);
    }
    sum.shifted(n)
}

/// A share in the reference: computed, or so small that it only counts by its weight.
#[derive(Clone)]
enum RefShare {
    Computed(Big),
    /// `e^w` with `w` below `-2^60`: two such weights differ by at least 256, so the larger
    /// one outweighs any number of the smaller ones.
    Vanishing(f64),
}

/// The number of tokens of a ranking with these weights (descending, equal weights next to
/// each other) that top-p keeps for `p`: the smallest `k` with
/// `sum_{i<k} e^w_i >= p * sum_i e^w_i`, decided in [`PRECISION`] bits, exact ties by their
/// counts.
pub fn kept(weights: &[f64], p: f64) -> usize {
    let n = weights.len();
    if p >= 1.0 {
        return n;
    }
    let shares = shares_of(weights);
    for k in 1..=n {
        if reaches(weights, &shares, k, p) {
            return k;
        }
    }
    n
}

fn shares_of(weights: &[f64]) -> Vec<Option<RefShare>> {
    thread_local! {
        static CACHE: std::cell::RefCell<HashMap<u64, Big>> = std::cell::RefCell::new(HashMap::new());
    }
    weights
        .iter()
        .map(|w| {
            if *w == f64::NEG_INFINITY {
                None
            } else if *w < -(2f64.powi(60)) {
                Some(RefShare::Vanishing(*w))
            } else {
                assert!(
                    *w > -(2f64.powi(24)),
                    "a weight between -2^60 and -2^24: {w}"
                );
                let share = CACHE.with(|cache| {
                    cache
                        .borrow_mut()
                        .entry(w.to_bits())
                        .or_insert_with(|| exp(&Big::from_f64(*w)))
                        .clone()
                });
                Some(RefShare::Computed(share))
            }
        })
        .collect()
}

/// Whether the first `k` tokens reach `p` of the whole.
fn reaches(weights: &[f64], shares: &[Option<RefShare>], k: usize, p: f64) -> bool {
    let p_big = Big::from_f64(p);
    // The coefficient of every distinct weight: (inside - p * count).
    let mut groups: Vec<(f64, u64, u64, Option<RefShare>)> = Vec::new();
    for (index, (weight, share)) in weights.iter().zip(shares).enumerate() {
        let inside = u64::from(index < k);
        match groups.last_mut() {
            Some(group) if group.0 == *weight => {
                group.1 += inside;
                group.2 += 1;
            }
            _ => groups.push((*weight, inside, 1, share.clone())),
        }
    }
    let mut sum = Big::zero();
    let mut size = Big::zero();
    let mut all_zero = true;
    let mut vanishing: Option<(f64, bool)> = None;
    for (weight, inside, count, share) in &groups {
        let coefficient = Big::from_u64(*inside).sub(&p_big.mul(&Big::from_u64(*count)));
        if coefficient.is_zero() {
            continue;
        }
        match share {
            None => {}
            Some(RefShare::Computed(share)) => {
                all_zero = false;
                let term = coefficient.mul(share);
                size = size.add(&term.clone().abs());
                sum = sum.add(&term);
            }
            // The largest vanishing weight with a coefficient decides among them.
            Some(RefShare::Vanishing(_))
                if vanishing.is_none_or(|(largest, _)| *weight > largest) =>
            {
                vanishing = Some((*weight, !coefficient.is_negative()));
            }
            Some(RefShare::Vanishing(_)) => {}
        }
    }
    if all_zero {
        return vanishing.is_none_or(|(_, positive)| positive);
    }
    // The terms are good to about 2^-(PRECISION - 20) of their sizes.
    let doubt = size.shifted(-(PRECISION as i64) + 40);
    let absolute = sum.clone().abs();
    assert!(
        absolute.cmp(&doubt) == Ordering::Greater,
        "the reference cannot tell the sign of D({k}) for {weights:?} and p = {p:e}"
    );
    !sum.is_negative()
}

impl Big {
    pub fn abs(mut self) -> Self {
        self.negative = false;
        self
    }
}

/// `e^w` of every weight divided by the sum over all of them, as floats; 0 for a weight
/// below `-2^60` or minus infinity next to a computed one.
pub fn normalised(weights: &[f64]) -> Vec<f64> {
    let shares = shares_of(weights);
    let mut whole = Big::zero();
    for share in shares.iter().flatten() {
        if let RefShare::Computed(share) = share {
            whole = whole.add(share);
        }
    }
    shares
        .iter()
        .map(|share| match share {
            Some(RefShare::Computed(share)) => ratio(share, &whole),
            _ => 0.0,
        })
        .collect()
}

/// `a / b` for numbers above 0, to about 52 bits, as a float that may lie below the normal
/// range.
pub fn ratio(a: &Big, b: &Big) -> f64 {
    let scale = |x: &Big| (x.clone().shifted(-x.top()).to_f64(), x.top());
    let ((a_value, a_top), (b_value, b_top)) = (scale(a), scale(b));
    let mut value = a_value / b_value;
    let mut exponent = a_top - b_top;
    while exponent < -600 {
        value *= 2f64.powi(-600);
        exponent += 600;
    }
    while exponent > 600 {
        value *= 2f64.powi(600);
        exponent -= 600;
    }
    value * 2f64.powi(exponent as i32)
}

/// `sum_{i < k} e^w_i / sum_i e^w_i` as a float, for weights without vanishing ones.
pub fn border(weights: &[f64], k: usize) -> f64 {
    let shares = shares_of(weights);
    let mut part = Big::zero();
    let mut whole = Big::zero();
    for (index, share) in shares.iter().enumerate() {
        if let Some(RefShare::Computed(share)) = share {
            whole = whole.add(share);
            if index < k {
                part = part.add(share);
            }
        }
    }
    ratio(&part, &whole)
}
