//! Numbers computed in `f64` with a bound for how far the same computation in `f32` may
//! lie from them: what a recomputation of a block's own source is made of.
//!
//! A formula and a script are computed once more on the host, step by step, each element
//! as a [`Bounded`]. Both use this module, so that a formula and the script made from it are
//! held to the same bounds.
//!
//! Every element carries two bounds. The rounding bound grows by the rounding of `f32` at
//! every step and by what earlier roundings become through the step. The range bound grows
//! where a value falls below the smallest normal `f32`, where an engine may keep it with
//! few digits or set it to 0, and by what that becomes. A value that is infinite, not a
//! number or close enough to the largest `f32` to be infinite there no longer
//! [stays finite](Bounded::stays_finite): a later step such as `tanh` may hide that in a
//! finite result, so whoever recomputes has to refuse a result that depends on it.

use crate::{Binary, Reduction, Unary, reference::gelu_exact};

/// The rounding of one step in `f32`: half the spacing of `f32` at 1, 2^-24.
pub const UNIT: f64 = 5.960_464_477_539_063e-8;

/// The rounding of a function such as `exp` or `log` in `f32`, relative to the result:
/// engines compute them to a few spacings of `f32`.
pub const FUNCTION: f64 = 16.0 * UNIT;

/// The rounding of `log`, `tanh` and `sigmoid` near 0, where the error of an engine is
/// a few spacings of `f32` at 1 rather than at the result: 2^-18.
pub const FUNCTION_FLOOR: f64 = 3.814_697_265_625e-6;

/// The largest share of a result that may be lost to the range of `f32`: 2^-10.
pub const LOST: f64 = 9.765_625e-4;

/// How many times the bounds a comparison allows: the bounds hold for one way of
/// computing in `f32`, and an engine may order its sums and functions otherwise.
pub const MARGIN: f64 = 8.0;

/// The largest share of a tensor result, or of the largest value the source is given if
/// that is larger, that the rounding bound of an element may reach: 2^-6. Beyond it the
/// computation in `f32` does not determine the result; such a source is refused, as one
/// that adds a small number to a large one and takes the large one away again.
pub const UNDETERMINED: f64 = 1.0 / 64.0;

/// The steepest slope of the Gaussian error linear unit, rounded up.
const STEEPEST_GELU: f64 = 1.13;

/// One element computed in `f64`, with its bounds.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Bounded {
    /// The value.
    pub value: f64,
    /// How far rounding in `f32` may have moved the element.
    pub rounding: f64,
    /// How far values below the smallest normal `f32` may have moved it.
    pub range: f64,
    /// The step at which the range of `f32` was first left on the way to this element:
    /// a number the caller gives every step.
    pub origin: Option<usize>,
}

impl Bounded {
    /// A value `f32` holds exactly.
    pub fn exact(value: f64) -> Self {
        Self {
            value,
            rounding: 0.0,
            range: 0.0,
            origin: None,
        }
    }

    /// A plain number that becomes `single` where it meets a tensor; `error` is how far
    /// the number itself may lie from the exact one.
    pub fn of_number(value: f64, single: f32, error: f64) -> Self {
        let mut element = Self::exact(value);
        if value.abs() < f64::from(f32::MIN_POSITIVE) {
            element.range = value.abs() + error;
        } else {
            element.rounding = (value - f64::from(single)).abs() + error;
        }
        element
    }

    /// How far the element may lie from its value in all.
    pub fn error(&self) -> f64 {
        self.rounding + self.range
    }

    /// Whether the computation in `f32` gives a finite number here for certain. It lies
    /// within the bounds of this value: where they reach beyond the largest `f32`, it may
    /// already be infinite there, as `exp` of an argument that rounds up in `f32`.
    pub fn stays_finite(&self) -> bool {
        let reach = self.value.abs() + MARGIN * self.error();
        self.value.is_finite() && at_most(reach, f64::from(f32::MAX))
    }

    /// Whether the element and `other` lie so far apart that rounding can neither turn their
    /// order nor make them equal: further than a comparison allows the two of them together.
    pub fn apart_from(&self, other: &Self) -> bool {
        (self.value - other.value).abs() > MARGIN * (self.error() + other.error())
    }

    /// The element after step `at`: a value below the smallest normal `f32` adds to the
    /// range bound.
    pub fn settled(mut self, at: usize) -> Self {
        if self.value != 0.0 && self.value.abs() < f64::from(f32::MIN_POSITIVE) {
            self.range += self.value.abs();
            self.origin.get_or_insert(at);
        }
        self
    }

    /// `function` applied to the element at step `at`. `exp` and `sigmoid` are never 0 in
    /// exact arithmetic; a result below the smallest normal `f32`, and possibly below the
    /// smallest `f64`, keeps few of its digits in `f32` or none.
    pub fn unary(self, function: Unary, at: usize) -> Self {
        let (value, error) = (self.value, self.error());
        let moved = |error: f64| match function {
            // Neither monotone nor convex: its steepest slope bounds the change.
            Unary::Gelu => STEEPEST_GELU * error,
            // The root is taken of no less than 0, as an operand below 0 gives no number
            // in `f32` either; for `log` an end at or below 0 is unbounded.
            Unary::Sqrt => spread(
                f64::sqrt,
                value,
                error,
                ((value - error).max(0.0), value + error),
            ),
            _ => spread(
                |x| apply(function, x),
                value,
                error,
                (value - error, value + error),
            ),
        };
        let result = apply(function, value);
        let own = match function {
            Unary::Neg | Unary::Relu | Unary::Abs => 0.0,
            Unary::Sqrt => UNIT * result.abs(),
            Unary::Exp => FUNCTION * result.abs(),
            Unary::Log | Unary::Tanh | Unary::Sigmoid => FUNCTION * result.abs() + FUNCTION_FLOOR,
            Unary::Gelu => FUNCTION * result.abs() + FUNCTION_FLOOR * value.abs(),
        };
        let mut element = self.moved(result, moved(error), moved(self.rounding), own);
        let positive = matches!(function, Unary::Exp | Unary::Sigmoid);
        if positive && element.value < f64::from(f32::MIN_POSITIVE) {
            element.range += f64::from(f32::MIN_POSITIVE);
            element.origin.get_or_insert(at);
        }
        element
    }

    /// The element times itself.
    pub fn square(self) -> Self {
        let square = |x: f64| x * x;
        let moved = |error: f64| {
            spread(
                square,
                self.value,
                error,
                (self.value - error, self.value + error),
            )
        };
        let result = square(self.value);
        self.moved(
            result,
            moved(self.error()),
            moved(self.rounding),
            UNIT * result.abs(),
        )
    }

    /// The element with the value `value`, which all bounds together move by `whole`, the
    /// rounding bound alone by `rounded` and the step itself by `own`.
    fn moved(self, value: f64, whole: f64, rounded: f64, own: f64) -> Self {
        Self {
            value,
            rounding: rounded + own,
            range: (whole - rounded).max(0.0),
            origin: self.origin,
        }
    }

    /// `operator` applied to this element and `other`. The smaller or the larger of two
    /// elements that lie [apart](Self::apart_from) is one of them for certain, so it is as far
    /// off as that one, however far off the other one is.
    pub fn binary(self, operator: Binary, other: Self) -> Self {
        let (left, right) = (self, other);
        let origin = left.origin.or(right.origin);
        let (a, b) = (left.value, right.value);
        let (whole, rounded, value) = match operator {
            Binary::Add | Binary::Subtract => {
                let value = if operator == Binary::Add {
                    a + b
                } else {
                    a - b
                };
                (
                    left.error() + right.error(),
                    left.rounding + right.rounding,
                    value,
                )
            }
            Binary::Multiply => {
                let product = |one: f64, other: f64| b.abs() * one + a.abs() * other + one * other;
                (
                    product(left.error(), right.error()),
                    product(left.rounding, right.rounding),
                    a * b,
                )
            }
            Binary::Divide => {
                let value = a / b;
                let quotient = |one: f64, other: f64| {
                    let room = b.abs() - other;
                    if room > 0.0 {
                        (one + value.abs() * other) / room
                    } else {
                        f64::INFINITY
                    }
                };
                (
                    quotient(left.error(), right.error()),
                    quotient(left.rounding, right.rounding),
                    value,
                )
            }
            Binary::Minimum | Binary::Maximum => {
                let value = if operator == Binary::Minimum {
                    a.min(b)
                } else {
                    a.max(b)
                };
                if left.apart_from(&right) {
                    return if value == a { left } else { right };
                }
                (
                    left.error().max(right.error()),
                    left.rounding.max(right.rounding),
                    value,
                )
            }
        };
        let own = match operator {
            Binary::Minimum | Binary::Maximum => 0.0,
            _ => UNIT * value.abs(),
        };
        Self {
            value,
            rounding: rounded + own,
            range: (whole - rounded).max(0.0),
            origin,
        }
    }

    /// Folds `elements` into one; `None` for no elements, of which only the sum has a
    /// value.
    pub fn fold(reduction: Reduction, elements: &[Self]) -> Option<Self> {
        if elements.is_empty() {
            return None;
        }
        let origin = elements.iter().find_map(|element| element.origin);
        let count = elements.len() as f64;
        let sum = |field: fn(&Self) -> f64| -> f64 { elements.iter().map(field).sum() };
        let total = sum(|element| element.value);
        let sizes = sum(|element| element.value.abs());
        // An engine adds in `f32` in some order: every partial sum is rounded once.
        let adding = count * UNIT * sizes;
        Some(match reduction {
            Reduction::Sum => Self {
                value: total,
                rounding: sum(|element| element.rounding) + adding + UNIT * total.abs(),
                range: sum(|element| element.range),
                origin,
            },
            Reduction::Mean => Self {
                value: total / count,
                rounding: (sum(|element| element.rounding) + adding) / count
                    + 2.0 * UNIT * (total / count).abs(),
                range: sum(|element| element.range) / count,
                origin,
            },
            Reduction::Max => {
                let largest = elements.iter().copied().reduce(|one, other| {
                    if other.value > one.value || one.value.is_nan() {
                        other
                    } else {
                        one
                    }
                })?;
                // Only an element that rounding could make the largest one moves the result.
                let mut folded = largest;
                for element in elements {
                    if !largest.apart_from(element) {
                        folded.rounding = folded.rounding.max(element.rounding);
                        folded.range = folded.range.max(element.range);
                        folded.origin = folded.origin.or(element.origin);
                    }
                }
                folded
            }
        })
    }

    /// The logarithm of the softmax of `line`, the elements along one axis: for each element
    /// the logarithm of the share its exponential has in the sum of all exponentials.
    ///
    /// With `m` the largest of the `n` elements, `D_i = m - x_i`, `S` the sum of all
    /// `exp(-D_j)` and `L = ln S`, the result is `y_i = -D_i - L`. An engine computes it in
    /// these steps in `f32`, so that no exponential leaves the range. `u` is [`UNIT`], `F` is
    /// [`FUNCTION`]. Every `D_j` is at least 0 and one of them is 0, so `S` lies between 1
    /// and `n`, and `L` between 0 and `ln n`.
    ///
    /// - Elements that are off by `d_j`, at most `e_j`, move `y_i` by `d_i - ln Σ p_j exp(d_j)`,
    ///   where the shares `p_j = exp(-D_j) / S` add up to 1. The logarithm lies between the
    ///   smallest and the largest `d_j`, so `y_i` moves by at most `e_i` plus the largest `e_j`.
    /// - Taking `m` away rounds `D_i` by `u D_i`. In the sum these roundings move `L` by at
    ///   most `u Σ p_j D_j`. The entropy of the shares, `H = Σ p_j (D_j + L)`, is at most
    ///   `ln n`, so that is `u (H - L)`, at most `u ln n`: an element far below the largest
    ///   one is rounded by much and counts for little.
    /// - Every exponential is off by the share `F`, and `L` by at most as much. One that falls
    ///   below the smallest normal `f32` is lost next to a sum of at least 1 and lies far
    ///   within the next bound.
    /// - Adding `n` positive numbers in any order moves the sum by at most the share
    ///   `n u / (1 - n u)`, and `L` by as much. From `n u = 1` on nothing bounds it.
    /// - The logarithm is off by `F L` and [`FUNCTION_FLOOR`], the last difference by
    ///   `u (D_i + L)`.
    ///
    /// Products of two of these errors are left out, as everywhere in this module;
    /// [`MARGIN`] covers them.
    ///
    /// The bound does not shrink with `y_i`: where one element takes nearly the whole, `S`
    /// rounds to 1 in `f32` and `y_i` to 0. That is why a result closer to 0 than the smallest
    /// normal `f32` is given as 0 here; it counts as rounded, not as lost to the range.
    pub fn log_softmax(line: &[Self]) -> Vec<Self> {
        let largest = line
            .iter()
            .map(|element| element.value)
            .fold(f64::NEG_INFINITY, f64::max);
        let worst = line.iter().map(Self::error).fold(0.0, f64::max);
        let total: f64 = line
            .iter()
            .map(|element| (element.value - largest).exp())
            .sum();
        let logarithm = total.ln();
        let count = line.len() as f64;
        let adding = if count * UNIT < 1.0 {
            count * UNIT / (1.0 - count * UNIT)
        } else {
            f64::INFINITY
        };
        let summing = UNIT * count.ln() + FUNCTION * (1.0 + logarithm) + FUNCTION_FLOOR + adding;
        line.iter()
            .map(|element| {
                let distance = largest - element.value;
                let own = UNIT * (2.0 * distance + logarithm) + summing;
                let exact = -distance - logarithm;
                let (value, dropped) = if exact.abs() < f64::from(f32::MIN_POSITIVE) {
                    (0.0, exact.abs())
                } else {
                    (exact, 0.0)
                };
                let rounding = element.error() + worst + own + dropped;
                Self {
                    value,
                    rounding: if rounding.is_nan() {
                        f64::INFINITY
                    } else {
                        rounding
                    },
                    range: 0.0,
                    origin: element.origin,
                }
            })
            .collect()
    }
}

/// Whether `value` is at most `bound`; never where either is not a number, so that an
/// infinite or undefined error is no bound.
pub fn at_most(value: f64, bound: f64) -> bool {
    value <= bound
}

/// How far `function` moves when its operand moves by up to `error` from `value`: the
/// larger change at the two `ends` its operand can reach, which bounds the change in
/// between for a function that is monotone or convex. Unbounded where the function has no
/// value at an end.
pub fn spread(function: impl Fn(f64) -> f64, value: f64, error: f64, ends: (f64, f64)) -> f64 {
    if error == 0.0 {
        return 0.0;
    }
    if !error.is_finite() {
        return f64::INFINITY;
    }
    let at = function(value);
    let change = |moved: f64| {
        let difference = (function(moved) - at).abs();
        if difference.is_nan() {
            f64::INFINITY
        } else {
            difference
        }
    };
    change(ends.1).max(change(ends.0))
}

/// `function` at `value` in `f64`.
fn apply(function: Unary, value: f64) -> f64 {
    match function {
        Unary::Neg => -value,
        Unary::Abs => value.abs(),
        Unary::Exp => value.exp(),
        Unary::Log => value.ln(),
        Unary::Sqrt => value.sqrt(),
        Unary::Tanh => value.tanh(),
        Unary::Sigmoid => 1.0 / (1.0 + (-value).exp()),
        Unary::Relu => value.max(0.0),
        Unary::Gelu => gelu_exact(value),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_function_moves_an_error_by_its_slope() {
        let moved = Bounded {
            value: 3.0,
            rounding: 0.1,
            range: 0.0,
            origin: None,
        }
        .square();
        assert!((moved.rounding - (0.61 + 9.0 * UNIT)).abs() < 1e-12);
        assert_eq!(moved.range, 0.0);
    }

    #[test]
    fn the_root_of_a_value_lost_below_the_range_may_be_lost_too() {
        let lost = Bounded {
            value: 1.0e-48,
            rounding: 0.0,
            range: 1.0e-48,
            origin: Some(0),
        };
        let root = lost.unary(Unary::Sqrt, 1);
        assert!((root.range - 1.0e-24).abs() < 1.0e-30, "{root:?}");
        assert_eq!(root.origin, Some(0));
        let logarithm = lost.unary(Unary::Log, 1);
        assert!(logarithm.range.is_infinite(), "{logarithm:?}");
        assert!(!logarithm.stays_finite());
    }

    #[test]
    fn a_value_beyond_the_range_no_longer_stays_finite_whatever_follows() {
        let huge = Bounded::exact(100.0).unary(Unary::Exp, 0);
        assert!(!huge.stays_finite(), "{huge:?}");
        assert!(Bounded::exact(80.0).unary(Unary::Exp, 0).stays_finite());
        // Within its rounding of the largest f32.
        assert!(
            !Bounded::exact(88.722_839)
                .unary(Unary::Exp, 0)
                .stays_finite()
        );
        let nothing = Bounded::exact(-1.0).unary(Unary::Log, 0);
        assert!(!nothing.stays_finite(), "{nothing:?}");
    }

    /// An element with the value `value` that rounding may have moved by `rounding`.
    fn rounded(value: f64, rounding: f64) -> Bounded {
        Bounded {
            rounding,
            ..Bounded::exact(value)
        }
    }

    #[test]
    fn the_one_of_two_that_is_never_chosen_adds_no_error() {
        // 0 is exact, and the f32 next to 0.1 is not: the smaller one is 0 all the same.
        let zero = Bounded::exact(0.0);
        let tenth = Bounded::of_number(0.1, 0.1, 0.0);
        assert!(tenth.rounding > 0.0);
        for (operator, one, other, chosen) in [
            (Binary::Minimum, zero, tenth, zero),
            (Binary::Minimum, tenth, zero, zero),
            (Binary::Maximum, zero, tenth, tenth),
            (Binary::Maximum, tenth, zero, tenth),
        ] {
            assert_eq!(one.binary(operator, other), chosen, "{operator:?}");
        }
        let line = [rounded(-5.0, 0.1), rounded(2.0, 1.0e-3), rounded(1.0, 0.01)];
        let largest = Bounded::fold(Reduction::Max, &line);
        assert_eq!(largest, Some(line[1]));
    }

    #[test]
    fn of_values_that_rounding_may_turn_the_larger_error_counts() {
        // Less than eight times the two errors together lie between them.
        let (near, wide) = (rounded(1.0, 1.0e-3), rounded(1.02, 2.0e-3));
        assert!(!near.apart_from(&wide) && !wide.apart_from(&near));
        let smaller = near.binary(Binary::Minimum, wide);
        assert_eq!((smaller.value, smaller.rounding), (1.0, 2.0e-3));
        let larger = near.binary(Binary::Maximum, wide);
        assert_eq!((larger.value, larger.rounding), (1.02, 2.0e-3));
        let line = [
            rounded(1.0, 0.01),
            rounded(1.02, 2.0e-3),
            rounded(-5.0, 0.1),
        ];
        let largest = Bounded::fold(Reduction::Max, &line).unwrap();
        assert_eq!((largest.value, largest.rounding), (1.02, 0.01));
        // A value that left the range is never far enough away to be left out.
        let beyond = rounded(f64::INFINITY, f64::INFINITY);
        let smaller = beyond.binary(Binary::Minimum, Bounded::exact(1.0));
        assert!(!smaller.stays_finite(), "{smaller:?}");
    }

    /// The logarithm of the softmax in `f32`, in the steps of an engine.
    fn log_softmax_in_f32(line: &[f32]) -> Vec<f32> {
        let largest = line.iter().copied().fold(f32::NEG_INFINITY, f32::max);
        let total: f32 = line.iter().map(|score| (score - largest).exp()).sum();
        line.iter()
            .map(|score| (score - largest) - total.ln())
            .collect()
    }

    /// The elements of `line`, as `f32` holds them.
    fn exactly(line: &[f32]) -> Vec<Bounded> {
        line.iter()
            .map(|value| Bounded::exact(f64::from(*value)))
            .collect()
    }

    #[test]
    fn the_bound_of_the_log_softmax_holds_its_result_in_f32() {
        let mut lines: Vec<Vec<f32>> = vec![
            vec![7.5],
            vec![0.0, 0.0],
            // Two that are nearly equal, near 0 and far from it: the next f32 after 1000 is
            // 6e-5 away.
            vec![1.0e-7, -1.0e-7],
            vec![1000.0, 1000.0_f32.next_up()],
            // One that takes nearly everything: the sum is 1 in f32.
            vec![0.0, 20.0],
            vec![-60.0, 40.0, 40.0],
            // Exponentials far below the smallest f32.
            vec![0.0, 200.0, -1.0e6],
            // Very large and very small elements.
            vec![1.0e38, -1.0e38],
            vec![1.0e30, 0.0, -1.0e-30],
            vec![f32::MIN_POSITIVE, 0.0, -1.0e-40],
        ];
        // Many of the same size, where adding rounds the most.
        for count in [100_u16, 10_000] {
            let wave = |step: u16| (f32::from(step) * 0.37).sin() * 0.01;
            lines.push((0..count).map(wave).collect());
        }
        for line in lines {
            let single = log_softmax_in_f32(&line);
            let bounded = Bounded::log_softmax(&exactly(&line));
            assert_eq!(bounded.len(), line.len());
            for (place, (single, bounded)) in single.iter().zip(&bounded).enumerate() {
                let off = (f64::from(*single) - bounded.value).abs();
                assert!(bounded.stays_finite(), "{bounded:?}");
                assert!(
                    off <= bounded.error(),
                    "element {place} of {} elements from {}: {single} is off by {off:e}, the \
                     bound is {:e}",
                    line.len(),
                    line[0],
                    bounded.error()
                );
            }
        }
    }

    #[test]
    fn the_log_softmax_of_two_equal_elements_is_the_logarithm_of_a_half() {
        let half = Bounded::log_softmax(&exactly(&[3.0, 3.0]));
        assert!((half[0].value + std::f64::consts::LN_2).abs() < 1.0e-15);
        assert_eq!(half[0], half[1]);
        // L = ln 2 = 0.693, D = 0 and n = 2. In units of 2^-24: u L = 0.693, u ln n = 0.693,
        // F (1 + L) = 16 * 1.693 = 27.09, the floor 2^-18 = 64 and the sum 2. Together 94.48.
        let units = half[0].rounding / UNIT;
        assert!((units - 94.48).abs() < 0.01, "{units}");
    }

    #[test]
    fn a_distance_beyond_the_largest_f32_no_longer_stays_finite() {
        let line = Bounded::log_softmax(&exactly(&[3.0e38, -3.0e38]));
        assert!(line[0].stays_finite(), "{:?}", line[0]);
        assert!(!line[1].stays_finite(), "{:?}", line[1]);
        // Nor does anything next to an element whose own error has no bound.
        let lost = [rounded(1.0, f64::INFINITY), Bounded::exact(0.0)];
        for element in Bounded::log_softmax(&lost) {
            assert!(!element.stays_finite(), "{element:?}");
        }
    }

    #[test]
    fn an_error_of_one_element_moves_the_log_softmax_of_all() {
        let exact = Bounded::log_softmax(&exactly(&[1.0, 0.0]));
        let moved = Bounded::log_softmax(&[rounded(1.0, 0.25), Bounded::exact(0.0)]);
        // Its own error and the largest one; for the other element only the largest one.
        assert!((moved[0].rounding - exact[0].rounding - 0.5).abs() < 1.0e-12);
        assert!((moved[1].rounding - exact[1].rounding - 0.25).abs() < 1.0e-12);
        // The bound holds the exact result at both ends of the error.
        for end in [0.75, 1.25] {
            let other = Bounded::log_softmax(&[Bounded::exact(end), Bounded::exact(0.0)]);
            for (moved, other) in moved.iter().zip(&other) {
                assert!((moved.value - other.value).abs() <= moved.rounding);
            }
        }
    }

    #[test]
    fn a_line_with_one_large_element_gives_0_that_is_rounded_and_not_lost() {
        // ln(1 + exp(-100)) is 3.7e-44, below the smallest normal f32.
        let line = Bounded::log_softmax(&exactly(&[100.0, 0.0]));
        assert_eq!((line[0].value, line[0].range), (0.0, 0.0));
        assert!(line[0].rounding > FUNCTION_FLOOR);
        assert_eq!(line[0].settled(3), line[0]);
    }

    #[test]
    fn every_bound_holds_the_result_of_f32() {
        // Two steps of f32 after each other, against the f64 value and its bound.
        let functions = [
            Unary::Neg,
            Unary::Abs,
            Unary::Exp,
            Unary::Log,
            Unary::Sqrt,
            Unary::Tanh,
            Unary::Sigmoid,
            Unary::Relu,
        ];
        for step in 1..200_u16 {
            let x = f32::from(step) * 0.037;
            for function in functions {
                let single = match function {
                    Unary::Neg => -(x * 0.3),
                    Unary::Abs => (x * 0.3).abs(),
                    Unary::Exp => (x * 0.3).exp(),
                    Unary::Log => (x * 0.3).ln(),
                    Unary::Sqrt => (x * 0.3).sqrt(),
                    Unary::Tanh => (x * 0.3).tanh(),
                    Unary::Sigmoid => 1.0 / (1.0 + (-(x * 0.3)).exp()),
                    _ => (x * 0.3).max(0.0),
                };
                let exact = Bounded::exact(f64::from(x))
                    .binary(Binary::Multiply, Bounded::of_number(0.3, 0.3, 0.0))
                    .unary(function, 0);
                let off = (f64::from(single) - exact.value).abs();
                assert!(off <= exact.error(), "{function:?}({x} * 0.3): {off:e}");
            }
        }
    }
}
