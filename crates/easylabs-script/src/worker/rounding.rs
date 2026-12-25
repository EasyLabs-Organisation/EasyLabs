//! How plain numbers with a point are computed: to the nearest `f64`, or, to see what the
//! roundings of a call do to its result, a little beside it.
//!
//! The script language has no numbers more exact than `f64`, so a call cannot simply be
//! computed again with more digits. Instead it is computed again a few times with every
//! rounded result moved to a neighbouring `f64`, up or down at random (known as stochastic
//! arithmetic, or CESTAC). Where the digits of a result are lost, as where a small number is
//! added to a large one and the large one is taken away again, the results of these calls
//! lie far apart.
//!
//! Comparisons, `floor` and the like do not bend but jump. In a moved call they come out as
//! they did in the call before it ([`Numbers::Noted`]): a schedule with `if step / total <
//! 0.3` gives one of its two rates at the edge, and either is right there.

use crate::protocol::Numbers;
use std::cell::{Cell, RefCell};

/// The most decisions noted in one call. A call that takes more is computed again with
/// decisions of its own from there on.
const MOST_NOTED: usize = 1 << 20;

/// How a decision came out.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Decision {
    /// Whether a comparison holds.
    Holds(bool),
    /// A whole number a number with a point was turned into, as a number with a point.
    Step(f64),
}

/// How the plain numbers of the current call are computed.
#[derive(Debug, Default)]
pub(crate) struct Rounding {
    numbers: Cell<Numbers>,
    /// The state of the generator that chooses between up and down.
    random: Cell<u64>,
    rounded: Cell<bool>,
    /// The decisions of the last noted call, in order, and the next one to repeat.
    decisions: RefCell<Vec<Decision>>,
    next: Cell<usize>,
}

impl Rounding {
    /// Starts a call that computes plain numbers this way.
    pub(crate) fn begin(&self, numbers: Numbers) {
        self.numbers.set(numbers);
        self.next.set(0);
        match numbers {
            Numbers::Plain => {}
            Numbers::Noted => {
                self.rounded.set(false);
                self.decisions.borrow_mut().clear();
            }
            Numbers::Nudged(seed) => self.random.set(seed),
        }
    }

    /// Forgets every call so far.
    pub(crate) fn forget(&self) {
        self.begin(Numbers::Plain);
        self.random.set(0);
        self.rounded.set(false);
        *self.decisions.borrow_mut() = Vec::new();
    }

    /// Whether a result of the last noted call was rounded.
    pub(crate) fn rounded(&self) -> bool {
        self.rounded.get()
    }

    /// The result `value` of an operation; `exact` says whether it is the exact one.
    pub(crate) fn result(&self, value: f64, exact: impl FnOnce() -> bool) -> f64 {
        match self.numbers.get() {
            Numbers::Plain => value,
            _ if value.is_nan() || exact() => value,
            Numbers::Noted => {
                self.rounded.set(true);
                value
            }
            Numbers::Nudged(_) => nudged(value, self.up()),
        }
    }

    /// Whether a comparison holds: `own` as the numbers compare now, or as it came out in
    /// the noted call.
    pub(crate) fn holds(&self, own: bool) -> bool {
        match self.decision(Decision::Holds(own)) {
            Decision::Holds(holds) => holds,
            Decision::Step(_) => own,
        }
    }

    /// The step a number falls on, as `floor` gives it: `own` as it is now, or as it came
    /// out in the noted call.
    pub(crate) fn step(&self, own: f64) -> f64 {
        match self.decision(Decision::Step(own)) {
            Decision::Step(step) => step,
            Decision::Holds(_) => own,
        }
    }

    fn decision(&self, own: Decision) -> Decision {
        match self.numbers.get() {
            Numbers::Plain => own,
            Numbers::Noted => {
                let mut decisions = self.decisions.borrow_mut();
                if decisions.len() < MOST_NOTED {
                    decisions.push(own);
                }
                own
            }
            Numbers::Nudged(_) => {
                let place = self.next.get();
                self.next.set(place + 1);
                self.decisions.borrow().get(place).copied().unwrap_or(own)
            }
        }
    }

    /// Up or down, at random (the generator SplitMix64).
    fn up(&self) -> bool {
        let state = self.random.get().wrapping_add(0x9E37_79B9_7F4A_7C15);
        self.random.set(state);
        let mixed = (state ^ (state >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        let mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        (mixed ^ (mixed >> 31)) & 1 == 1
    }
}

/// `value` moved to a neighbour. Beyond the ends of the range the neighbour is the last
/// number a result can be: an infinite result may stand for the largest `f64`, one below
/// the smallest normal `f64`, which has few digits or none, for that smallest one.
fn nudged(value: f64, up: bool) -> f64 {
    if value.is_infinite() {
        return if up { value } else { f64::MAX.copysign(value) };
    }
    if value.abs() < f64::MIN_POSITIVE {
        return if up {
            f64::MIN_POSITIVE.copysign(value)
        } else {
            value
        };
    }
    if up {
        value.next_up()
    } else {
        value.next_down()
    }
}

/// Whether `a + b`, computed as `sum`, is exact.
pub(crate) fn exact_sum(a: f64, b: f64, sum: f64) -> bool {
    if !(a.is_finite() && b.is_finite()) {
        return true;
    }
    let moved = sum - a;
    (a - (sum - moved)) + (b - moved) == 0.0
}

/// Whether `a * b`, computed as `product`, is exact.
pub(crate) fn exact_product(a: f64, b: f64, product: f64) -> bool {
    if a == 0.0 || b == 0.0 || !(a.is_finite() && b.is_finite()) {
        return true;
    }
    // Below the normal range the error itself may be too small to hold.
    product.abs() >= f64::MIN_POSITIVE && a.mul_add(b, -product) == 0.0
}

/// Whether `a / b`, computed as `quotient`, is exact. A division by 0 gives an infinity by
/// definition, not by rounding.
pub(crate) fn exact_quotient(a: f64, b: f64, quotient: f64) -> bool {
    if a == 0.0 || b == 0.0 || !(a.is_finite() && b.is_finite()) {
        return true;
    }
    quotient.abs() >= f64::MIN_POSITIVE && (-quotient).mul_add(b, a) == 0.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_results_are_told_from_rounded_ones() {
        assert!(exact_sum(0.5, 0.25, 0.75));
        assert!(!exact_sum(0.1, 0.2, 0.1 + 0.2));
        assert!(!exact_sum(1e16, 1.0, 1e16 + 1.0));
        assert!(!exact_sum(f64::MAX, f64::MAX, f64::INFINITY));
        assert!(exact_product(3.0, 0.5, 1.5));
        assert!(!exact_product(0.1, 0.1, 0.1 * 0.1));
        assert!(!exact_product(1e-200, 1e-200, 0.0));
        assert!(!exact_product(1e200, 1e200, f64::INFINITY));
        assert!(exact_quotient(3.0, 4.0, 0.75));
        assert!(!exact_quotient(1.0, 3.0, 1.0 / 3.0));
        assert!(exact_quotient(1.0, 0.0, f64::INFINITY));
    }

    #[test]
    fn a_nudged_call_moves_rounded_results_and_repeats_decisions() {
        let rounding = Rounding::default();
        rounding.begin(Numbers::Noted);
        assert_eq!(rounding.result(0.75, || true), 0.75);
        assert!(!rounding.rounded());
        assert_eq!(rounding.result(0.1, || false), 0.1);
        assert!(rounding.rounded());
        assert!(rounding.holds(true));
        assert_eq!(rounding.step(2.0), 2.0);
        rounding.begin(Numbers::Nudged(7));
        assert_eq!(rounding.result(0.75, || true), 0.75);
        let moved = rounding.result(0.1, || false);
        assert!(moved == 0.1_f64.next_up() || moved == 0.1_f64.next_down());
        assert!(rounding.holds(false), "the decision of the noted call");
        assert_eq!(rounding.step(3.0), 2.0);
        assert_eq!(rounding.step(3.0), 3.0, "nothing is noted any more");
        rounding.begin(Numbers::Plain);
        assert!(!rounding.holds(false));
        assert_eq!(rounding.result(0.1, || false), 0.1);
    }

    #[test]
    fn forgotten_calls_leave_no_decision_and_no_rounding() {
        let rounding = Rounding::default();
        rounding.begin(Numbers::Noted);
        assert_eq!(rounding.result(0.1, || false), 0.1);
        assert!(rounding.holds(true));
        rounding.forget();
        assert!(!rounding.rounded());
        rounding.begin(Numbers::Nudged(7));
        assert!(!rounding.holds(false), "the comparison as it is now");
    }

    #[test]
    fn a_result_beyond_the_range_moves_to_its_last_number() {
        assert_eq!(nudged(f64::INFINITY, false), f64::MAX);
        assert_eq!(nudged(f64::NEG_INFINITY, false), f64::MIN);
        assert_eq!(nudged(0.0, true), f64::MIN_POSITIVE);
        assert_eq!(nudged(-0.0, true), -f64::MIN_POSITIVE);
        assert_eq!(nudged(0.0, false), 0.0);
    }
}
