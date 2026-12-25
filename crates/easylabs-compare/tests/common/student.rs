//! Student's t distribution for whole degrees of freedom from its closed forms
//! (Abramowitz and Stegun 26.7.3 and 26.7.4), written for the tests alone: with `r = t /
//! sqrt(v)`, `s = r / sqrt(1 + r^2)` and `c = 1 / sqrt(1 + r^2)`,
//!
//! - for even `v`: `P(|T| < t) = s * sum_{k < v/2} a_k c^(2k)` with `a_k = prod_{j <= k}
//!   (2j - 1) / (2j)`, and since the whole series sums to `1 / s`, `P(|T| >= t) = s *
//!   sum_{k >= v/2} a_k c^(2k)`;
//! - for odd `v`: `P(|T| < t) = 2/pi * (atan r + s c sum_{k < (v-1)/2} b_k c^(2k))` with
//!   `b_k = prod_{j <= k} (2j) / (2j + 1)`, and since `s c sum_k b_k c^(2k) = pi/2 - atan
//!   r`, `P(|T| >= t) = 2/pi * s c sum_{k >= (v-1)/2} b_k c^(2k)`.
//!
//! Every sum has positive terms only, so each side keeps its relative precision; the
//! quantile is found by bisection on the side that is not close to 1.

/// `P(|T| < t)` for `v` whole degrees of freedom.
pub fn inside(t: f64, v: u32) -> f64 {
    let r = t / f64::from(v).sqrt();
    let h = 1f64.hypot(r);
    let (s, c) = (r / h, 1.0 / h);
    let c2 = c * c;
    if v.is_multiple_of(2) {
        let (mut term, mut sum) = (1.0, 1.0);
        for k in 1..v / 2 {
            term *= f64::from(2 * k - 1) / f64::from(2 * k) * c2;
            sum += term;
        }
        s * sum
    } else {
        let mut sum = if v > 1 { 1.0 } else { 0.0 };
        let mut term = 1.0;
        for k in 1..v.saturating_sub(1) / 2 {
            term *= f64::from(2 * k) / f64::from(2 * k + 1) * c2;
            sum += term;
        }
        std::f64::consts::FRAC_2_PI * (r.atan() + s * c * sum)
    }
}

/// `P(|T| >= t)` for `v` whole degrees of freedom, from the rest of the series.
pub fn outside(t: f64, v: u32) -> f64 {
    let r = t / f64::from(v).sqrt();
    let h = 1f64.hypot(r);
    let (s, c) = (r / h, 1.0 / h);
    let c2 = c * c;
    let (first, ratio): (u32, fn(u32) -> f64) = if v.is_multiple_of(2) {
        (v / 2, |k| f64::from(2 * k - 1) / f64::from(2 * k))
    } else {
        ((v - 1) / 2, |k| f64::from(2 * k) / f64::from(2 * k + 1))
    };
    // The coefficient and power of the first term the finite sum leaves out.
    let mut term = 1.0;
    for k in 1..=first {
        term *= ratio(k) * c2;
    }
    let mut sum = 0.0;
    let mut k = first;
    while term > sum * 1e-18 && term > 0.0 {
        sum += term;
        k += 1;
        term *= ratio(k) * c2;
    }
    if v.is_multiple_of(2) {
        s * sum
    } else {
        std::f64::consts::FRAC_2_PI * s * c * sum
    }
}

/// The two-sided quantile at `confidence` for `v` whole degrees of freedom, by bisection to
/// the last bit; `near` is where to start looking (any positive number will do, a good one
/// saves time).
pub fn quantile(confidence: f64, v: u32, near: f64) -> f64 {
    // Inside up to a confidence of 0.999, where the outside 1 - P still has 13 digits;
    // outside beyond.
    let below = |t: f64| {
        if confidence <= 0.999 {
            inside(t, v) < confidence
        } else {
            outside(t, v) > 1.0 - confidence
        }
    };
    let mut high = if near > 0.0 && near.is_finite() {
        near * 2.0
    } else {
        1.0
    };
    while below(high) {
        high *= 2.0;
    }
    let mut low = high / 4.0;
    while low > 0.0 && !below(low) {
        high = low;
        low /= 4.0;
    }
    loop {
        let middle = low + (high - low) / 2.0;
        if middle <= low || middle >= high {
            return middle;
        }
        if below(middle) {
            low = middle;
        } else {
            high = middle;
        }
    }
}
