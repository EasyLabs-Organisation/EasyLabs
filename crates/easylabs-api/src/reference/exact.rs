//! Exact sums of floating point numbers.
//!
//! A sum is kept as a list of `f64` partial sums that do not overlap: their exact total is
//! the exact sum of every addend, however far apart the addends are and in whatever order
//! they come. Every `f32`, and every product of two of them, is an exact `f64`, so sums,
//! means and matrix products of `f32` lose nothing before the one rounding at the end.

/// The exact sum of a list of numbers.
pub(super) struct ExactSum {
    /// Partial sums that do not overlap, in order of increasing size; empty for 0.
    partials: Vec<f64>,
    /// Set once an addend was infinite or not a number: then the plain sum, which is
    /// infinite or not a number as well.
    special: Option<f64>,
}

impl ExactSum {
    /// The exact sum of `values`.
    pub fn of(values: impl IntoIterator<Item = f64>) -> Self {
        let mut sum = Self {
            partials: Vec::new(),
            special: None,
        };
        for value in values {
            sum.add(value);
        }
        sum
    }

    /// Adds `value` exactly.
    pub fn add(&mut self, value: f64) {
        if !value.is_finite() || self.special.is_some() {
            self.special = Some(self.special.unwrap_or(0.0) + value);
            return;
        }
        let mut value = value;
        let mut kept = 0;
        for place in 0..self.partials.len() {
            let mut other = self.partials[place];
            if value.abs() < other.abs() {
                std::mem::swap(&mut value, &mut other);
            }
            let high = value + other;
            if !high.is_finite() {
                // Only sums beyond the range of `f64` get here, far beyond any sum of
                // `f32` this implementation can hold.
                self.special = Some(high);
                return;
            }
            let low = other - (high - value);
            if low != 0.0 {
                self.partials[kept] = low;
                kept += 1;
            }
            value = high;
        }
        self.partials.truncate(kept);
        self.partials.push(value);
    }

    /// The sum rounded once to the nearest `f64`, and the sign of what that rounding left
    /// out: -1, 0 or 1.
    fn nearest(&self) -> (f64, f64) {
        if let Some(special) = self.special {
            return (special, 0.0);
        }
        let partials = &self.partials;
        let mut place = partials.len();
        if place == 0 {
            return (0.0, 0.0);
        }
        // From the largest partial down, until a smaller one no longer fits without
        // rounding; the partials below it only decide a tie.
        place -= 1;
        let mut high = partials[place];
        let mut low = 0.0;
        while place > 0 {
            let larger = high;
            place -= 1;
            let smaller = partials[place];
            high = larger + smaller;
            low = smaller - (high - larger);
            if low != 0.0 {
                break;
            }
        }
        // `high + low` lies halfway between two `f64` and rounded to even; the partials
        // further down say to which side the exact sum lies.
        if place > 0
            && ((low < 0.0 && partials[place - 1] < 0.0)
                || (low > 0.0 && partials[place - 1] > 0.0))
        {
            let twice = low * 2.0;
            let moved = high + twice;
            if twice == moved - high {
                high = moved;
            }
        }
        // The partials of the exact sum minus `high` do not overlap either, so the largest
        // of them has the sign of their total.
        let remainder = Self::of(partials.iter().copied().chain([-high]));
        // Only the last partial can be 0, where the addends above it cancelled.
        let largest = remainder
            .partials
            .iter()
            .rev()
            .find(|partial| **partial != 0.0)
            .copied()
            .unwrap_or(0.0);
        // Not `signum`, which gives 1 for 0.
        let left_out = if largest > 0.0 {
            1.0
        } else if largest < 0.0 {
            -1.0
        } else {
            0.0
        };
        (high, left_out)
    }

    /// The sum rounded once to `f64`.
    pub fn to_f64(&self) -> f64 {
        self.nearest().0
    }

    /// The sign of the exact sum: -1, 0 or 1.
    fn sign(&self) -> f64 {
        if let Some(special) = self.special {
            return special.signum();
        }
        // The partials do not overlap, so the largest has the sign of their total.
        match self.partials.iter().rev().find(|partial| **partial != 0.0) {
            Some(largest) if *largest > 0.0 => 1.0,
            Some(_) => -1.0,
            None => 0.0,
        }
    }

    /// The sign of the exact sum minus `count` times `value`: whether the sum divided by
    /// `count` lies above, at or below `value`.
    fn compare_quotient(&self, count: f64, value: f64) -> f64 {
        let product = count * value;
        // The rounding error of the product, exactly, from a fused multiply and add.
        let error = count.mul_add(value, -product);
        let mut rest = Self {
            partials: self.partials.clone(),
            special: self.special,
        };
        rest.add(-product);
        rest.add(-error);
        rest.sign()
    }

    /// The sum divided by `count` and rounded once to `f32`: a mean of `count` numbers.
    pub fn quotient_to_f32(&self, count: usize) -> f32 {
        let count = count as f64;
        if self.special.is_some() || count == 0.0 {
            return (self.to_f64() / count) as f32;
        }
        // Within a few steps of `f64` of the exact quotient, far less than a step of
        // `f32`: the result is this rounding or one of its neighbours, whichever lies
        // nearest to the exact quotient. Every point halfway between two `f32` is an `f64`.
        let rounded = (self.to_f64() / count) as f32;
        if !rounded.is_finite() {
            return rounded;
        }
        let halfway = |one: f32, other: f32| (f64::from(one) + f64::from(other)) / 2.0;
        let even = |one: f32, other: f32| if one.to_bits() & 1 == 0 { one } else { other };
        let (below, above) = (rounded.next_down(), rounded.next_up());
        let upper = halfway(rounded, above);
        let side = self.compare_quotient(count, upper);
        if side > 0.0 {
            return above;
        }
        if side == 0.0 {
            return even(rounded, above);
        }
        let lower = halfway(below, rounded);
        let side = self.compare_quotient(count, lower);
        if side < 0.0 {
            below
        } else if side == 0.0 {
            even(below, rounded)
        } else {
            rounded
        }
    }

    /// The sum rounded once to `f32`.
    pub fn to_f32(&self) -> f32 {
        let (nearest, left_out) = self.nearest();
        let rounded = nearest as f32;
        if !rounded.is_finite() && nearest.is_finite() {
            // `nearest` may be the point halfway between the largest `f32` and the bound
            // from which on a sum is infinite, 2^128 - 2^103, which rounds up to infinity
            // as a tie; an exact sum just below it rounds to the largest `f32`.
            let bound = f64::from(f32::MAX) + 2f64.powi(103);
            if nearest.abs() == bound && left_out == -nearest.signum() {
                return f32::MAX.copysign(rounded);
            }
            return rounded;
        }
        if !rounded.is_finite() || f64::from(rounded) == nearest || left_out == 0.0 {
            return rounded;
        }
        // `nearest` lies within half a step of `f64` of the exact sum, and every point
        // halfway between two `f32` is an `f64`: the two roundings differ only where
        // `nearest` is such a point and the exact sum lies to one side of it.
        let other = if f64::from(rounded) < nearest {
            rounded.next_up()
        } else {
            rounded.next_down()
        };
        let halfway = (nearest - f64::from(rounded)).abs() == (f64::from(other) - nearest).abs();
        if !halfway {
            return rounded;
        }
        let upwards = left_out > 0.0;
        match (upwards, f64::from(other) > f64::from(rounded)) {
            (true, true) | (false, false) => other,
            _ => rounded,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::ExactSum;

    #[test]
    fn cancelling_addends_leave_the_small_ones() {
        assert_eq!(ExactSum::of([1e20, 1.0, -1e20]).to_f32(), 1.0);
        assert_eq!(ExactSum::of([1e308, 1e-308, -1e308]).to_f64(), 1e-308);
    }

    #[test]
    fn a_sum_halfway_between_two_f32_rounds_by_what_lies_beyond() {
        let half = 2f64.powi(-24);
        // 1 + 2^-24 lies halfway between 1 and the next f32 and rounds to even, 1.
        assert_eq!(ExactSum::of([1.0, half]).to_f32(), 1.0);
        // A little more and it rounds up.
        assert_eq!(
            ExactSum::of([1.0, half, 2f64.powi(-80)]).to_f32(),
            1.0f32.next_up()
        );
        // A little less and it stays.
        assert_eq!(ExactSum::of([1.0, half, -2f64.powi(-80)]).to_f32(), 1.0);
        // Exactly halfway, reached through addends that cancel, it rounds to even.
        assert_eq!(
            ExactSum::of([1.0f64.next_up(), half, -2f64.powi(-52)]).to_f32(),
            1.0
        );
        // Halfway above an odd last bit it rounds up, to even.
        let odd = 1.0 + 2f64.powi(-23);
        assert_eq!(
            ExactSum::of([odd, half]).to_f32(),
            1.0f32.next_up().next_up()
        );
    }

    #[test]
    fn special_values_give_the_plain_sum() {
        assert!(ExactSum::of([f64::INFINITY, 1.0]).to_f32().is_infinite());
        assert!(
            ExactSum::of([f64::INFINITY, f64::NEG_INFINITY])
                .to_f32()
                .is_nan()
        );
        assert_eq!(ExactSum::of([]).to_f32(), 0.0);
    }
}
