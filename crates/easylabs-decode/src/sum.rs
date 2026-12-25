//! A sum that keeps the rounding error of each addition. Top-p compares sums exactly in
//! the module top_p.

/// A sum of many numbers that keeps the rounding error of each addition (Neumaier).
#[derive(Debug, Default, Clone, Copy)]
pub(crate) struct CarefulSum {
    sum: f64,
    compensation: f64,
}

impl CarefulSum {
    /// Adds `value`.
    pub(crate) fn add(&mut self, value: f64) {
        let total = self.sum + value;
        if total.is_finite() {
            self.compensation += if self.sum.abs() >= value.abs() {
                (self.sum - total) + value
            } else {
                (value - total) + self.sum
            };
        }
        self.sum = total;
    }

    /// The sum; infinite or not a number if an addition was.
    pub(crate) fn value(&self) -> f64 {
        if self.sum.is_finite() {
            self.sum + self.compensation
        } else {
            self.sum
        }
    }
}
