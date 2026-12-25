//! The rules on numbers and verdicts, tried on many generated cases against an independent
//! calculation with whole numbers of any size.
//!
//! 1. A verdict names a winner only when the data support it: the winner has the lower exact
//!    mean of the scores the interval is about, and an exact tie is never a difference. The
//!    verdict does not depend on the order of the variants or of their runs, and scaling
//!    every loss by a power of two leaves it as it is (and scales the numbers next to it),
//!    unless the scaled numbers leave the range of floats, where an honest refusal is
//!    allowed.
//! 2. Every area, value between two points, mean, difference of means and difference within
//!    pairs is the exact number rounded once to the nearest float, ties to even; the
//!    standard deviation is within 2^-50 of the exact one, relative. The cases cover
//!    cancellation, values next to and below the smallest normal float, both zeros, equal
//!    values, one and two values, huge gaps between steps and sums beyond the largest float.

mod common;

use big::{Int, Q};
use common::*;
use easylabs_compare::{
    CompareOptions, Comparison, CurvePoint, Design, Judgement, LossCurve, NotEstablishedReason,
    ScoreKind, Smoothing, Variant, compare, describe, paired, welch,
};
use std::cmp::Ordering;

/// Whole numbers of any size and fractions of them, written for these tests alone.
mod big {
    use std::cmp::Ordering;

    /// The power of two the numbers of a [`Q`] are counted in: `2^-K`. Every float is a
    /// whole multiple of `2^-1074`, and so is half of the sum of two floats with `K` above
    /// 1075.
    pub const K: u32 = 1100;

    /// A whole number: a sign and the digits of its size in base 2^32, lowest first, without
    /// zeros at the top.
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct Int {
        negative: bool,
        digits: Vec<u32>,
    }

    impl Int {
        pub fn from_u64(value: u64) -> Self {
            Self {
                negative: false,
                digits: vec![value as u32, (value >> 32) as u32],
            }
            .trimmed()
        }

        /// `value * 2^K`, exactly, for a finite float.
        pub fn units(value: f64) -> Self {
            let bits = value.to_bits();
            let biased = ((bits >> 52) & 0x7ff) as i64;
            let fraction = bits & ((1 << 52) - 1);
            let (mantissa, exponent) = if biased == 0 {
                (fraction, -1074)
            } else {
                (fraction | 1 << 52, biased - 1075)
            };
            let mut out = Self::from_u64(mantissa).shifted((exponent + i64::from(K)) as u32);
            out.negative = value < 0.0 && !out.digits.is_empty();
            out
        }

        fn trimmed(mut self) -> Self {
            while self.digits.last() == Some(&0) {
                self.digits.pop();
            }
            if self.digits.is_empty() {
                self.negative = false;
            }
            self
        }

        pub fn shifted(&self, bits: u32) -> Self {
            let (words, bits) = ((bits / 32) as usize, bits % 32);
            let mut digits = vec![0u32; words];
            let mut carry = 0u32;
            for digit in &self.digits {
                let wide = u64::from(*digit) << bits;
                digits.push(wide as u32 | carry);
                carry = (wide >> 32) as u32;
            }
            digits.push(carry);
            Self {
                negative: self.negative,
                digits,
            }
            .trimmed()
        }

        pub fn negated(&self) -> Self {
            Self {
                negative: !self.negative,
                digits: self.digits.clone(),
            }
            .trimmed()
        }

        pub fn add(&self, other: &Self) -> Self {
            if self.negative == other.negative {
                return Self {
                    negative: self.negative,
                    digits: add_sizes(&self.digits, &other.digits),
                }
                .trimmed();
            }
            match compare_sizes(&self.digits, &other.digits) {
                Ordering::Less => Self {
                    negative: other.negative,
                    digits: subtract_sizes(&other.digits, &self.digits),
                },
                _ => Self {
                    negative: self.negative,
                    digits: subtract_sizes(&self.digits, &other.digits),
                },
            }
            .trimmed()
        }

        pub fn times(&self, other: &Self) -> Self {
            let mut digits = vec![0u32; self.digits.len() + other.digits.len() + 1];
            for (i, a) in self.digits.iter().enumerate() {
                let mut carry = 0u64;
                for (j, b) in other.digits.iter().enumerate() {
                    let wide = u64::from(*a) * u64::from(*b) + u64::from(digits[i + j]) + carry;
                    digits[i + j] = wide as u32;
                    carry = wide >> 32;
                }
                let mut index = i + other.digits.len();
                while carry > 0 {
                    let wide = u64::from(digits[index]) + carry;
                    digits[index] = wide as u32;
                    carry = wide >> 32;
                    index += 1;
                }
            }
            Self {
                negative: self.negative != other.negative,
                digits,
            }
            .trimmed()
        }

        pub fn signum(&self) -> Ordering {
            match (self.digits.is_empty(), self.negative) {
                (true, _) => Ordering::Equal,
                (false, true) => Ordering::Less,
                (false, false) => Ordering::Greater,
            }
        }

        pub fn compare(&self, other: &Self) -> Ordering {
            self.add(&other.negated()).signum()
        }
    }

    fn compare_sizes(a: &[u32], b: &[u32]) -> Ordering {
        a.len()
            .cmp(&b.len())
            .then_with(|| a.iter().rev().cmp(b.iter().rev()))
    }

    fn add_sizes(a: &[u32], b: &[u32]) -> Vec<u32> {
        let mut out = Vec::with_capacity(a.len().max(b.len()) + 1);
        let mut carry = 0u64;
        for index in 0..a.len().max(b.len()) {
            let wide = u64::from(*a.get(index).unwrap_or(&0))
                + u64::from(*b.get(index).unwrap_or(&0))
                + carry;
            out.push(wide as u32);
            carry = wide >> 32;
        }
        out.push(carry as u32);
        out
    }

    /// `a - b` for `a >= b`.
    fn subtract_sizes(a: &[u32], b: &[u32]) -> Vec<u32> {
        let mut out = Vec::with_capacity(a.len());
        let mut borrow = 0i64;
        for (index, digit) in a.iter().enumerate() {
            let mut wide = i64::from(*digit) - i64::from(*b.get(index).unwrap_or(&0)) - borrow;
            borrow = 0;
            if wide < 0 {
                wide += 1 << 32;
                borrow = 1;
            }
            out.push(wide as u32);
        }
        out
    }

    /// The fraction `num * 2^-K / den`, with `den` above 0.
    #[derive(Clone, Debug)]
    pub struct Q {
        pub num: Int,
        pub den: Int,
    }

    impl Q {
        pub fn float(value: f64) -> Self {
            Self {
                num: Int::units(value),
                den: Int::from_u64(1),
            }
        }

        pub fn add(&self, other: &Self) -> Self {
            Self {
                num: self.num.times(&other.den).add(&other.num.times(&self.den)),
                den: self.den.times(&other.den),
            }
        }

        pub fn negated(&self) -> Self {
            Self {
                num: self.num.negated(),
                den: self.den.clone(),
            }
        }

        pub fn times(&self, factor: u64) -> Self {
            Self {
                num: self.num.times(&Int::from_u64(factor)),
                den: self.den.clone(),
            }
        }

        pub fn divided(&self, divisor: u64) -> Self {
            Self {
                num: self.num.clone(),
                den: self.den.times(&Int::from_u64(divisor)),
            }
        }

        pub fn compare(&self, other: &Self) -> Ordering {
            self.num
                .times(&other.den)
                .compare(&other.num.times(&self.den))
        }

        /// `self * other`.
        pub fn mul(&self, other: &Self) -> Self {
            Self {
                num: self.num.times(&other.num),
                den: self.den.times(&other.den).shifted(K),
            }
        }

        /// `self / other` for `other` above 0.
        pub fn over(&self, other: &Self) -> Self {
            assert_eq!(other.num.signum(), Ordering::Greater);
            Self {
                num: self.num.times(&other.den).shifted(K),
                den: self.den.times(&other.num),
            }
        }
    }
}

/// The next float above `value`.
fn next_up(value: f64) -> f64 {
    if value == 0.0 {
        f64::from_bits(1)
    } else if value > 0.0 {
        f64::from_bits(value.to_bits() + 1)
    } else {
        f64::from_bits(value.to_bits() - 1)
    }
}

fn next_down(value: f64) -> f64 {
    -next_up(-value)
}

/// Whether `value` is `exact` rounded to the nearest float, ties to even, with an infinity
/// for what lies at or beyond the largest float plus half its gap.
fn rounds_to(exact: &Q, value: f64) -> bool {
    // f64::MAX + 2^970, halfway to 2^1024.
    let edge = Q::float(f64::MAX).add(&Q {
        num: Int::from_u64(1).shifted(970 + big::K),
        den: Int::from_u64(1),
    });
    if value == f64::INFINITY {
        return exact.compare(&edge) != Ordering::Less;
    }
    if value == f64::NEG_INFINITY {
        return exact.compare(&edge.negated()) != Ordering::Greater;
    }
    let middle = |other: f64| {
        if other.is_infinite() {
            if other > 0.0 {
                edge.clone()
            } else {
                edge.negated()
            }
        } else {
            Q::float(value).add(&Q::float(other)).divided(2)
        }
    };
    let even = value.to_bits() & 1 == 0;
    let fits = |ordering: Ordering, wanted: Ordering| {
        ordering == wanted || (ordering == Ordering::Equal && even)
    };
    fits(exact.compare(&middle(next_down(value))), Ordering::Greater)
        && fits(exact.compare(&middle(next_up(value))), Ordering::Less)
}

/// The exact value of a curve at a step inside its range.
fn exact_value(points: &[CurvePoint], step: u64) -> Q {
    let after = points.iter().position(|point| point.step >= step).unwrap();
    let found = points[after];
    if found.step == step {
        return Q::float(found.value);
    }
    let before = points[after - 1];
    Q::float(before.value)
        .times(found.step - step)
        .add(&Q::float(found.value).times(step - before.step))
        .divided(found.step - before.step)
}

/// The exact area from `from` to `to`, trapezoid by trapezoid between the points inside
/// and the two ends.
fn exact_area(points: &[CurvePoint], from: u64, to: u64) -> Q {
    let mut corners: Vec<u64> = vec![from];
    corners.extend(
        points
            .iter()
            .map(|point| point.step)
            .filter(|step| *step > from && *step < to),
    );
    corners.push(to);
    let mut area = Q::float(0.0);
    for pair in corners.windows(2) {
        let height = exact_value(points, pair[0]).add(&exact_value(points, pair[1]));
        area = area.add(&height.times(pair[1] - pair[0]).divided(2));
    }
    area
}

/// Hard values: both zeros, the smallest floats, the edge of the normal range, numbers next
/// to 1, huge numbers whose halves cancel, and ordinary ones.
fn hard_value(rng: &mut Rng) -> f64 {
    let tiny = f64::from_bits(1);
    let palette = [
        0.0,
        -0.0,
        tiny,
        -tiny,
        3.0 * tiny,
        f64::MIN_POSITIVE,
        -f64::MIN_POSITIVE,
        f64::MIN_POSITIVE - tiny,
        1.0,
        -1.0,
        1.0 + f64::EPSILON,
        1.0 - f64::EPSILON / 2.0,
        2f64.powi(62),
        -2f64.powi(62),
        1e300,
        -1e300,
        f64::MAX / 2.0,
        f64::MAX,
        0.1,
        100.0,
        1e-300,
    ];
    if rng.range(0, 3) == 0 {
        rng.between(-10.0, 10.0)
    } else {
        rng.pick(&palette)
    }
}

#[test]
fn areas_and_values_between_points_are_the_exact_ones_rounded_once() {
    let mut rng = Rng::new(31);
    let (mut overflowed, mut between) = (0, 0);
    for case in 0..6000 {
        let n = rng.range(1, 7) as usize;
        let mut step = rng.range(0, 5);
        let mut points = Vec::with_capacity(n);
        for _ in 0..n {
            points.push(CurvePoint {
                step,
                value: hard_value(&mut rng),
            });
            step += rng.pick(&[1, 1, 2, 3, 5, 1000, 1 << 40]);
        }
        // A value repeated, or the negation of the one before, now and then.
        if n > 1 && case % 3 == 0 {
            let index = rng.range(1, n as u64 - 1) as usize;
            points[index].value = if case % 2 == 0 {
                points[index - 1].value
            } else {
                -points[index - 1].value
            };
        }
        let curve = LossCurve::new(points.clone()).unwrap();
        let (first, last) = (points[0].step, points[n - 1].step);
        let inside = |rng: &mut Rng| first + rng.range(0, last - first);
        for _ in 0..3 {
            let step = inside(&mut rng);
            let sample = curve.value_at(step).unwrap();
            let exact = exact_value(&points, step);
            assert!(
                rounds_to(&exact, sample.value),
                "case {case}, step {step}: {points:?} gave {}",
                sample.value
            );
            between += usize::from(!sample.exact);
            let (a, b) = (inside(&mut rng), inside(&mut rng));
            let (from, to) = (a.min(b), a.max(b));
            match curve.area(from, to) {
                None => assert_eq!(from, to),
                Some(area) => {
                    let exact = exact_area(&points, from, to);
                    assert!(
                        rounds_to(&exact, area),
                        "case {case}, {from} to {to}: {points:?} gave {area:e}"
                    );
                    overflowed += usize::from(area.is_infinite());
                }
            }
        }
    }
    assert!(overflowed > 20 && between > 1000, "{overflowed} {between}");
}

#[test]
fn a_moving_average_is_the_exact_mean_of_its_window_rounded_once() {
    let mut rng = Rng::new(37);
    let mut inexact = 0;
    for case in 0..3000 {
        let n = rng.range(1, 9) as usize;
        let points: Vec<CurvePoint> = (0..n)
            .map(|index| CurvePoint {
                step: index as u64 + 1,
                value: hard_value(&mut rng),
            })
            .collect();
        let window = rng.range(1, 6) as usize;
        let curve = LossCurve::new(points.clone()).unwrap();
        let smoothed = curve
            .smoothed(&Smoothing::MovingAverage { window })
            .unwrap();
        for (index, point) in smoothed.points().iter().enumerate() {
            let first = (index + 1).saturating_sub(window);
            let values: Vec<f64> = points[first..=index].iter().map(|p| p.value).collect();
            let exact = exact_mean(&values);
            assert!(
                rounds_to(&exact, point.value),
                "case {case}, window {window}, point {index}: {values:?} gave {:e}",
                point.value
            );
            assert!(point.value.is_finite(), "case {case}: {values:?}");
            inexact += usize::from(exact.compare(&Q::float(point.value)) != Ordering::Equal);
        }
    }
    assert!(inexact > 1000, "{inexact}");
}

/// Small whole numbers times a power of two, plus a huge part all values of a group share
/// now and then: groups whose means tie, nearly tie, or differ far below their size.
fn group(rng: &mut Rng, n: usize) -> Vec<f64> {
    let exponent = rng.pick(&[-1074, -1070, -1040, -600, -30, 0, 30, 900]);
    let unit = power_of_two(exponent);
    let shared = if rng.range(0, 3) == 0 {
        rng.pick(&[1e200, -1e200, 2f64.powi(62), f64::MAX / 4.0])
    } else {
        0.0
    };
    (0..n)
        .map(|_| shared + (rng.range(0, 40) as f64 - 20.0) * unit)
        .collect()
}

/// `2^exponent`, exactly, from -1074 to 1023.
fn power_of_two(exponent: i32) -> f64 {
    if exponent >= -1022 {
        f64::from_bits(((exponent + 1023) as u64) << 52)
    } else {
        f64::from_bits(1 << (exponent + 1074))
    }
}

fn exact_sum(values: &[f64]) -> Q {
    values
        .iter()
        .fold(Q::float(0.0), |sum, value| sum.add(&Q::float(*value)))
}

fn exact_mean(values: &[f64]) -> Q {
    exact_sum(values).divided(values.len() as u64)
}

/// Whether a score is so small that it may have been rounded below the normal range, or so
/// large that a result may overflow: there a refusal is honest.
fn may_be_refused(scores: &[f64]) -> bool {
    scores.iter().any(|score| {
        score.abs() >= 2f64.powi(1000) || (*score != 0.0 && score.abs() < 2f64.powi(-1000))
    })
}

/// Whether some value is so large or all are so small that a result may leave the range of
/// floats: there a refusal is honest.
fn near_the_edges(values: &[f64]) -> bool {
    let largest = values
        .iter()
        .fold(0.0_f64, |most, value| most.max(value.abs()));
    largest >= 2f64.powi(1000) || largest < 2f64.powi(-1000)
}

/// Whether `deviation` is within 2^-50 of the exact sample standard deviation, relative.
fn deviation_is_close(values: &[f64], deviation: f64) -> bool {
    let n = values.len() as u64;
    let sum = values
        .iter()
        .fold(Int::from_u64(0), |sum, value| sum.add(&Int::units(*value)));
    let mut squares = Int::from_u64(0);
    for value in values {
        let centred = Int::units(*value)
            .times(&Int::from_u64(n))
            .add(&sum.negated());
        squares = squares.add(&centred.times(&centred));
    }
    // deviation^2 = squares / (n^2 (n - 1)), both in units of 2^-2K.
    let shown = Int::units(deviation);
    let shown = shown.times(&shown).times(&Int::from_u64(n * n * (n - 1)));
    let scaled = squares.shifted(100);
    let low = Int::from_u64((1 << 50) - 1);
    let high = Int::from_u64((1 << 50) + 1);
    shown.times(&low.times(&low)).compare(&scaled) != Ordering::Greater
        && shown.times(&high.times(&high)).compare(&scaled) != Ordering::Less
}

#[test]
fn means_differences_and_spreads_are_exact_or_within_their_bound() {
    let mut rng = Rng::new(32);
    let mut checked = [0usize; 5];
    for case in 0..3000 {
        let (n_a, n_b) = (rng.range(1, 6) as usize, rng.range(1, 6) as usize);
        let a = if case % 4 == 0 {
            (0..n_a).map(|_| hard_value(&mut rng)).collect()
        } else {
            group(&mut rng, n_a)
        };
        let b = if case % 5 == 0 {
            let mut b = a.clone();
            rng.shuffle(&mut b);
            b
        } else {
            group(&mut rng, n_b)
        };
        let edges = near_the_edges(&a) || near_the_edges(&b);
        match describe(&a, 0.95) {
            Ok(stats) => {
                assert!(rounds_to(&exact_mean(&a), stats.mean), "case {case}: {a:?}");
                if let Some(deviation) = stats.std_dev.filter(|value| value.is_normal()) {
                    assert!(deviation_is_close(&a, deviation), "case {case}: {a:?}");
                    checked[0] += 1;
                }
            }
            Err(error) => assert!(edges, "case {case}: {a:?}: {error}"),
        }
        if a.len() < 2 || b.len() < 2 {
            continue;
        }
        let constant = |values: &[f64]| values.windows(2).all(|pair| pair[0] == pair[1]);
        match welch(&a, &b, 0.95) {
            Ok(interval) => {
                let exact = exact_mean(&b).add(&exact_mean(&a).negated());
                assert!(
                    rounds_to(&exact, interval.difference),
                    "case {case}: {a:?} {b:?}"
                );
                // The standard error shown: the root of var(a) / n_a + var(b) / n_b.
                let exact_values =
                    |values: &[f64]| values.iter().map(|value| Q::float(*value)).collect();
                let (qa, qb): (Vec<Q>, Vec<Q>) = (exact_values(&a), exact_values(&b));
                let square = variance(&qa)
                    .divided(a.len() as u64)
                    .add(&variance(&qb).divided(b.len() as u64));
                if interval.standard_error.is_normal() {
                    assert!(
                        root_is_close(&square, interval.standard_error),
                        "case {case}: {a:?} {b:?}: standard error {}",
                        interval.standard_error
                    );
                    checked[3] += 1;
                }
                checked[1] += 1;
            }
            Err(error) => assert!(
                edges || constant(&a) || constant(&b),
                "case {case}: {a:?} {b:?}: {error}"
            ),
        }
        if a.len() == b.len() {
            let differences = a
                .iter()
                .zip(&b)
                .fold(Q::float(0.0), |sum, (x, y)| {
                    sum.add(&Q::float(*y)).add(&Q::float(-*x))
                })
                .divided(a.len() as u64);
            match paired(&a, &b, 0.95) {
                Ok(interval) => {
                    assert!(
                        rounds_to(&differences, interval.difference),
                        "case {case}: {a:?} {b:?}"
                    );
                    // The standard error shown: the root of the variance of the pair
                    // differences over their number.
                    let steps: Vec<Q> = a
                        .iter()
                        .zip(&b)
                        .map(|(x, y)| Q::float(*y).add(&Q::float(-*x)))
                        .collect();
                    let square = variance(&steps).divided(a.len() as u64);
                    if interval.standard_error.is_normal() {
                        assert!(
                            root_is_close(&square, interval.standard_error),
                            "case {case}: {a:?} {b:?}: standard error {}",
                            interval.standard_error
                        );
                        checked[4] += 1;
                    }
                    checked[2] += 1;
                }
                Err(error) => assert!(
                    edges
                        || a.iter().zip(&b).all(|(x, y)| Q::float(*y)
                            .add(&Q::float(-*x))
                            .compare(&Q::float(b[0]).add(&Q::float(-a[0])))
                            == Ordering::Equal),
                    "case {case}: {a:?} {b:?}: {error}"
                ),
            }
        }
    }
    assert!(checked.iter().all(|count| *count > 200), "{checked:?}");
}

/// A finished run with exactly these losses at steps 1, 2, ...: the events are handed over
/// directly, since a loss written to a log line and read back can come back a step of a
/// float away, and these tests are about what the comparison does with the numbers it gets.
fn exact_record(
    run: &str,
    recipe: &easylabs_ir::Recipe,
    losses: &[f64],
) -> easylabs_compare::RunRecord {
    let mut recipe = recipe.clone();
    recipe.steps = losses.len() as u64;
    easylabs_compare::RunRecord::new(
        pinned_manifest(run, &recipe, &graph()),
        recipe,
        graph(),
        &raw_log(complete_events(run, losses)),
        &learning_limits(),
        &compare_limits(),
    )
    .unwrap()
}

/// A variant whose runs have seeds 1, 2, ... and the losses of `curves`.
fn variant_of(label: &str, lr: f64, curves: &[Vec<f64>]) -> Variant {
    Variant {
        label: label.into(),
        runs: curves
            .iter()
            .enumerate()
            .map(|(index, losses)| {
                let mut recipe = with_lr(lr);
                recipe.seed = index as u64 + 1;
                exact_record(&format!("{label}-{}", recipe.seed), &recipe, losses)
            })
            .collect(),
    }
}

/// The verdicts by pair of labels, in a form that does not depend on the order of the
/// variants, of their runs, or on the size of the values.
fn verdicts(comparison: &Comparison) -> Vec<((String, String), String)> {
    let mut out: Vec<_> = comparison
        .results
        .as_ref()
        .unwrap()
        .verdicts
        .iter()
        .map(|verdict| {
            let mut labels = [verdict.a.clone(), verdict.b.clone()];
            labels.sort();
            let text = match &verdict.judgement {
                Judgement::Different { better, .. } => format!("better {better}"),
                Judgement::NoDifferenceShown { .. } => "no difference shown".into(),
                Judgement::NotEstablished { reason } => {
                    let mut reason = reason.clone();
                    match &mut reason {
                        NotEstablishedReason::RunsNotFinished { runs }
                        | NotEstablishedReason::RunsStartLate { runs } => runs.sort(),
                        NotEstablishedReason::NoSpread { variants } => variants.sort(),
                        _ => {}
                    }
                    format!("{reason:?}")
                }
            };
            ((labels[0].clone(), labels[1].clone()), text)
        })
        .collect();
    out.sort();
    out
}

fn options(design: Design, score: ScoreKind) -> CompareOptions {
    let mut options = CompareOptions::standard();
    options.design = design;
    options.score = score;
    options
}

/// The curves of a comparison: per variant, per run, four losses; some variants tie with
/// another exactly (the same runs in another order), some differ by one step of a float.
fn generated_curves(rng: &mut Rng, count: usize) -> Vec<Vec<Vec<f64>>> {
    let mut variants: Vec<Vec<Vec<f64>>> = Vec::with_capacity(count);
    for index in 0..count {
        let runs = rng.range(3, 5) as usize;
        let kind = rng.range(0, 4);
        let curves = if index > 0 && kind == 0 {
            let mut copy = variants[0].clone();
            rng.shuffle(&mut copy);
            copy
        } else if index > 0 && kind == 1 {
            let mut copy = variants[0].clone();
            let last = copy[0].len() - 1;
            copy[0][last] = next_up(copy[0][last]);
            copy
        } else {
            let finals = group(rng, runs);
            let earlier: Vec<Vec<f64>> = (0..3).map(|_| group(rng, runs)).collect();
            (0..runs)
                .map(|run| {
                    vec![
                        earlier[0][run],
                        earlier[1][run],
                        earlier[2][run],
                        finals[run],
                    ]
                })
                .collect()
        };
        variants.push(curves);
    }
    variants
}

fn build(curves: &[Vec<Vec<f64>>], labels: &[&str]) -> Vec<Variant> {
    curves
        .iter()
        .zip(labels)
        .enumerate()
        .map(|(index, (runs, label))| variant_of(label, 0.001 * (index + 1) as f64, runs))
        .collect()
}

/// The exact scores of the runs of variant `index` of `curves` (losses at steps 1, 2, ...),
/// with their seeds 1, 2, ...
fn exact_scores_of(curves: &[Vec<Vec<f64>>], index: usize, score: ScoreKind) -> Vec<(u64, Q)> {
    curves[index]
        .iter()
        .enumerate()
        .map(|(run, losses)| {
            let last = losses.len() as u64;
            let points: Vec<CurvePoint> = losses
                .iter()
                .enumerate()
                .map(|(at, value)| CurvePoint {
                    step: at as u64 + 1,
                    value: *value,
                })
                .collect();
            let value = match score {
                ScoreKind::FinalLoss => exact_value(&points, last),
                ScoreKind::MeanLoss => exact_area(&points, 1, last).divided(last - 1),
            };
            (run as u64 + 1, value)
        })
        .collect()
}

/// Whether the largest minus the smallest of `values` lies below 2^-1000.
fn spread_below_floats(values: &[Q]) -> bool {
    let pick = |wanted: Ordering| {
        values
            .iter()
            .cloned()
            .reduce(|best, value| {
                if value.compare(&best) == wanted {
                    value
                } else {
                    best
                }
            })
            .unwrap()
    };
    let width = pick(Ordering::Greater).add(&pick(Ordering::Less).negated());
    width.compare(&Q::float(power_of_two(-1000))) == Ordering::Less
}

/// Whether the exact scores of a pair spread so little (below 2^-1000: within the groups
/// for independent groups, among the differences for pairs) that the standard error, or an
/// end of the interval, may lie below the smallest float: there a refusal is honest.
fn spreads_below_floats(a: &[(u64, Q)], b: &[(u64, Q)], design: Design) -> bool {
    match design {
        Design::PairedBySeed => {
            let differences: Vec<Q> = a
                .iter()
                .filter_map(|(seed, x)| {
                    let (_, y) = b.iter().find(|(other, _)| other == seed)?;
                    Some(y.add(&x.negated()))
                })
                .collect();
            differences.is_empty() || spread_below_floats(&differences)
        }
        _ => {
            let values =
                |pairs: &[(u64, Q)]| -> Vec<Q> { pairs.iter().map(|p| p.1.clone()).collect() };
            spread_below_floats(&values(a)) && spread_below_floats(&values(b))
        }
    }
}

#[test]
fn verdicts_need_the_data_and_keep_to_order_and_scale() {
    let mut rng = Rng::new(33);
    let labels = ["A", "B", "C"];
    let mut seen = std::collections::BTreeMap::<String, usize>::new();
    let mut scaled = 0;
    for case in 0..150 {
        let count = rng.range(2, 3) as usize;
        let curves = generated_curves(&mut rng, count);
        let design = if case % 2 == 0 {
            Design::Independent
        } else {
            Design::PairedBySeed
        };
        let score = if case % 4 < 2 {
            ScoreKind::FinalLoss
        } else {
            ScoreKind::MeanLoss
        };
        let options = options(design, score);
        let variants = build(&curves, &labels);
        let comparison = compare(&variants, &options, &compare_limits()).unwrap();
        let results = comparison.results.as_ref().unwrap();
        let base = verdicts(&comparison);

        // A winner only where the exact means of the exact scores say so, recomputed here
        // from the losses (not from the rounded scores the comparison shows); a tie is
        // never one.
        for verdict in &results.verdicts {
            let scores = |label: &str| {
                let index = labels.iter().position(|name| *name == label).unwrap();
                exact_scores_of(&curves, index, score)
            };
            let (a, b) = (scores(&verdict.a), scores(&verdict.b));
            let values = |pairs: &[(u64, Q)]| -> Vec<Q> {
                pairs.iter().map(|(_, value)| value.clone()).collect()
            };
            // mean(b) - mean(a), of all runs or of the pairs by seed.
            let exact = match design {
                Design::PairedBySeed => {
                    let mut sum = Q::float(0.0);
                    for (seed, x) in &a {
                        if let Some((_, y)) = b.iter().find(|(other, _)| other == seed) {
                            sum = sum.add(y).add(&x.negated());
                        }
                    }
                    sum
                }
                _ => mean_of(&values(&b)).add(&mean_of(&values(&a)).negated()),
            };
            let sign = exact.num.signum();
            if let Judgement::Different {
                better, interval, ..
            } = &verdict.judgement
            {
                assert_ne!(sign, Ordering::Equal, "case {case}: {verdict:?}");
                let expected = if sign == Ordering::Less {
                    &verdict.b
                } else {
                    &verdict.a
                };
                assert_eq!(better, expected, "case {case}: {verdict:?}");
                // The interval shown lies strictly on the side of 0 the verdict names.
                let strictly = if sign == Ordering::Less {
                    interval.high < 0.0
                } else {
                    interval.low > 0.0
                };
                assert!(strictly, "case {case}: {verdict:?}");
            }
            let key = match &verdict.judgement {
                Judgement::NotEstablished { reason } => format!("{reason:?}")
                    .split([' ', '{', '('])
                    .next()
                    .unwrap()
                    .to_owned(),
                Judgement::Different { .. } => "Different".into(),
                Judgement::NoDifferenceShown { .. } => "NoDifferenceShown".into(),
            };
            *seen.entry(key).or_default() += 1;
        }

        // The order of the variants and of their runs.
        let mut order: Vec<usize> = (0..count).collect();
        rng.shuffle(&mut order);
        let mut shuffled: Vec<Variant> =
            order.iter().map(|index| variants[*index].clone()).collect();
        for variant in &mut shuffled {
            rng.shuffle(&mut variant.runs);
        }
        let again = compare(&shuffled, &options, &compare_limits()).unwrap();
        assert_eq!(verdicts(&again), base, "case {case}");

        // Scaling every loss by 2^k.
        for _ in 0..6 {
            // Small factors and ones across the whole range of exponents.
            let k = if rng.range(0, 1) == 0 {
                rng.range(0, 120) as i32 - 60
            } else {
                rng.range(0, 2200) as i32 - 1100
            };
            let factor = |value: f64, k: i32| -> f64 {
                let (first, second) = (k / 2, k - k / 2);
                value
                    * power_of_two(first.clamp(-1074, 1023))
                    * power_of_two(second.clamp(-1074, 1023))
            };
            let all: Vec<f64> = curves.iter().flatten().flatten().copied().collect();
            // Only where every loss scales exactly: an inexact result would round below the
            // normal range, and scaling back would not give the loss again.
            let exact = all.iter().all(|value| {
                let up = factor(*value, k);
                up.is_finite() && factor(up, -k) == *value
            });
            if !exact {
                continue;
            }
            let scaled_curves: Vec<Vec<Vec<f64>>> = curves
                .iter()
                .map(|runs| {
                    runs.iter()
                        .map(|losses| losses.iter().map(|value| factor(*value, k)).collect())
                        .collect()
                })
                .collect();
            let scaled_all: Vec<f64> = scaled_curves.iter().flatten().flatten().copied().collect();
            let other = match compare(&build(&scaled_curves, &labels), &options, &compare_limits())
            {
                Ok(other) => other,
                Err(error) => {
                    assert!(near_the_edges(&scaled_all), "case {case}, 2^{k}: {error}");
                    continue;
                }
            };
            let found = verdicts(&other);
            // The scores of the two variants of a pair.
            let of_pair = |comparison: &Comparison, (a, b): &(String, String)| -> Vec<f64> {
                comparison
                    .results
                    .as_ref()
                    .unwrap()
                    .run_scores
                    .iter()
                    .filter(|run| &run.variant == a || &run.variant == b)
                    .map(|run| match score {
                        ScoreKind::FinalLoss => run.final_loss,
                        ScoreKind::MeanLoss => run.mean_loss.unwrap(),
                    })
                    .collect()
            };
            // Whether the exact scores of a pair spread so little that a standard error or
            // an end of an interval may lie below the smallest float.
            let tiny = |curves: &[Vec<Vec<f64>>], (a, b): &(String, String)| {
                let index = |label: &String| labels.iter().position(|name| name == label).unwrap();
                spreads_below_floats(
                    &exact_scores_of(curves, index(a), score),
                    &exact_scores_of(curves, index(b), score),
                    design,
                )
            };
            for (before, after) in base.iter().zip(&found) {
                if before != after {
                    let pair = &before.0;
                    assert!(
                        after.1.starts_with("NotComputable")
                            && (may_be_refused(&of_pair(&other, pair))
                                || tiny(&scaled_curves, pair))
                            || before.1.starts_with("NotComputable")
                                && (may_be_refused(&of_pair(&comparison, pair))
                                    || tiny(&curves, pair)),
                        "case {case}, 2^{k}: {before:?} became {after:?}"
                    );
                }
            } // The numbers next to the verdicts scale exactly where they stay normal.
            for (x, y) in results
                .verdicts
                .iter()
                .zip(&other.results.as_ref().unwrap().verdicts)
            {
                let (d, e) = (x.observed_difference, y.observed_difference);
                if d.is_normal() && e.is_normal() {
                    assert_eq!(factor(d, k), e, "case {case}, 2^{k}");
                }
            }
            scaled += 1;
        }
    }
    assert!(scaled > 200, "{scaled}");
    for kind in ["Different", "NoDifferenceShown", "NoSpread"] {
        assert!(seen.get(kind).is_some_and(|count| *count > 5), "{seen:?}");
    }
}

#[test]
fn a_variant_added_late_can_keep_a_verdict_on_the_mean_loss_open_but_never_change_it() {
    let mut rng = Rng::new(34);
    let mut seen = [0usize; 2];
    for case in 0..40 {
        let curves = generated_curves(&mut rng, 2);
        let options = options(Design::Independent, ScoreKind::MeanLoss);
        let pair = build(&curves, &["A", "B"]);
        let alone = compare(&pair, &options, &compare_limits()).unwrap();
        // A third variant that logs from step `start` on, or from the start.
        let start = rng.range(1, 3);
        let mut recipe = with_lr(0.01);
        recipe.steps = 4;
        let losses: Vec<f64> = (0..4).map(|_| rng.between(0.5, 2.0)).collect();
        let runs = (1..=3)
            .map(|seed| {
                let mut recipe = recipe.clone();
                recipe.seed = seed;
                let id = format!("C-{seed}");
                let mut events = complete_events(&id, &losses);
                events.drain(1..start as usize);
                record_events(&id, &recipe, &graph(), events)
            })
            .collect();
        let mut all = pair.clone();
        all.push(Variant {
            label: "C".into(),
            runs,
        });
        // At the level the pair had alone.
        let mut options_all = options.clone();
        options_all.confidence = 1.0 - (1.0 - options.confidence) * 3.0;
        let together = compare(&all, &options_all, &compare_limits()).unwrap();
        let verdict = together
            .results
            .as_ref()
            .unwrap()
            .verdicts
            .iter()
            .find(|verdict| verdict.a == "A" && verdict.b == "B")
            .unwrap();
        let expected = &alone.results.as_ref().unwrap().verdicts[0];
        if start > 1 {
            assert_eq!(
                verdict.judgement,
                Judgement::NotEstablished {
                    reason: NotEstablishedReason::RunsStartLate {
                        runs: vec!["C-1".into(), "C-2".into(), "C-3".into()],
                    },
                },
                "case {case}"
            );
            seen[0] += 1;
        } else {
            // The same, but for the correction the level of three pairs names.
            match (&verdict.judgement, &expected.judgement) {
                (
                    Judgement::Different {
                        better: x,
                        interval: i,
                        ..
                    },
                    Judgement::Different {
                        better: y,
                        interval: j,
                        ..
                    },
                ) => assert_eq!((x, i), (y, j), "case {case}"),
                (
                    Judgement::NoDifferenceShown { interval: i, .. },
                    Judgement::NoDifferenceShown { interval: j, .. },
                ) => assert_eq!(i, j, "case {case}"),
                (found, expected) => assert_eq!(found, expected, "case {case}"),
            }
            seen[1] += 1;
        }
    }
    assert!(seen.iter().all(|count| *count > 5), "{seen:?}");
}

/// A run of a test: its seed and its losses at its steps; the last step ends it.
#[derive(Clone, Debug)]
struct TestRun {
    seed: u64,
    steps: Vec<u64>,
    losses: Vec<f64>,
}

impl TestRun {
    fn points(&self) -> Vec<CurvePoint> {
        self.steps
            .iter()
            .zip(&self.losses)
            .map(|(step, value)| CurvePoint {
                step: *step,
                value: *value,
            })
            .collect()
    }

    /// The finished run, its events handed over directly, as in [`exact_record`].
    fn record(&self, label: &str, lr: f64) -> easylabs_compare::RunRecord {
        let last = *self.steps.last().unwrap();
        let mut recipe = with_lr(lr);
        recipe.seed = self.seed;
        recipe.steps = last;
        let id = format!("{label}-{}", self.seed);
        let mut events = vec![started(&id, 0)];
        events.extend(
            self.steps
                .iter()
                .zip(&self.losses)
                .map(|(at, loss)| step(*at, *loss, 0.1 / *at as f64)),
        );
        events.push(checkpoint(last));
        events.push(easylabs_ir::Event::Finished {
            step: last,
            loss: *self.losses.last().unwrap(),
        });
        easylabs_compare::RunRecord::new(
            pinned_manifest(&id, &recipe, &graph()),
            recipe,
            graph(),
            &raw_log(events),
            &learning_limits(),
            &compare_limits(),
        )
        .unwrap()
    }
}

/// The exact score of a run over the steps `first..=last`.
fn exact_score(run: &TestRun, (first, last): (u64, u64), score: ScoreKind) -> Q {
    let points = run.points();
    match score {
        ScoreKind::FinalLoss => exact_value(&points, last),
        ScoreKind::MeanLoss => exact_area(&points, first, last).divided(last - first),
    }
}

fn mean_of(values: &[Q]) -> Q {
    values
        .iter()
        .fold(Q::float(0.0), |sum, value| sum.add(value))
        .divided(values.len() as u64)
}

/// What [`compare_with_exact_scores`] saw.
#[derive(Default, Debug)]
struct Seen {
    different: usize,
    no_difference: usize,
    other: usize,
    /// Pairs whose exact difference is 0.
    ties: usize,
    /// Pairs where the means of the rounded scores of the runs point the other way than
    /// the exact means, or away from an exact tie.
    misleading_rounding: usize,
    /// Intervals whose half width was checked.
    widths: usize,
}

/// Compares the variants and checks every verdict against the exact scores of the runs,
/// recomputed here from the losses: the means shown, of the variants, of the steps and of
/// the verdicts, are the exact means rounded once; a winner has the exact lower mean of the
/// scores its interval is about; an interval shown for a difference lies strictly on its
/// side of 0, one shown for no difference holds 0, and its half width is the t quantile of
/// the closed forms times the exact standard error.
fn compare_with_exact_scores(
    case: &str,
    variants: &[(&str, Vec<TestRun>)],
    options: &CompareOptions,
    seen: &mut Seen,
) {
    let all = variants.iter().flat_map(|(_, runs)| runs);
    let first = all.clone().map(|run| run.steps[0]).max().unwrap();
    let last = all.map(|run| *run.steps.last().unwrap()).min().unwrap();
    let mut options = options.clone();
    options.at_steps = (first..=last).collect();
    let options = &options;
    let built: Vec<Variant> = variants
        .iter()
        .enumerate()
        .map(|(index, (label, runs))| Variant {
            label: (*label).into(),
            runs: runs
                .iter()
                .map(|run| run.record(label, 0.001 * (index + 1) as f64))
                .collect(),
        })
        .collect();
    let comparison = compare(&built, options, &compare_limits()).unwrap();
    let results = comparison
        .results
        .as_ref()
        .unwrap_or_else(|| panic!("{case}: {:?}", comparison.blockers));
    assert_eq!(
        (results.first_common_step, results.last_common_step),
        (first, last),
        "{case}"
    );
    let score = options.score;
    let exact = |label: &str| -> Vec<(u64, Q)> {
        let runs = &variants.iter().find(|(name, _)| *name == label).unwrap().1;
        runs.iter()
            .map(|run| (run.seed, exact_score(run, (first, last), score)))
            .collect()
    };
    let rounded = |label: &str| -> Vec<(u64, f64)> {
        results
            .run_scores
            .iter()
            .filter(|run| run.variant == label)
            .map(|run| {
                let value = match score {
                    ScoreKind::FinalLoss => run.final_loss,
                    ScoreKind::MeanLoss => run.mean_loss.unwrap(),
                };
                (run.seed, value)
            })
            .collect()
    };
    // The mean loss of each variant at each step, from the exact values of its runs there.
    for row in &results.at_steps {
        for (value, (label, runs)) in row.values.iter().zip(variants) {
            let exact: Vec<Q> = runs
                .iter()
                .map(|run| exact_value(&run.points(), row.step))
                .collect();
            let shown = value.mean.unwrap();
            assert!(
                rounds_to(&mean_of(&exact), shown),
                "{case}: {label} at step {} shows {shown:e}",
                row.step
            );
        }
    }
    for (report, (label, _)) in comparison.variants.iter().zip(variants) {
        let scores: Vec<Q> = exact(label).into_iter().map(|(_, q)| q).collect();
        let stats = report.score.as_ref().unwrap();
        assert!(
            rounds_to(&mean_of(&scores), stats.mean),
            "{case}: the mean of {label} is {:e}",
            stats.mean
        );
    }
    for verdict in &results.verdicts {
        let (a, b) = (exact(&verdict.a), exact(&verdict.b));
        let values = |pairs: &[(u64, Q)]| -> Vec<Q> { pairs.iter().map(|p| p.1.clone()).collect() };
        let (mean_a, mean_b) = (mean_of(&values(&a)), mean_of(&values(&b)));
        assert!(rounds_to(&mean_a, verdict.mean_a), "{case}: {verdict:?}");
        assert!(rounds_to(&mean_b, verdict.mean_b), "{case}: {verdict:?}");
        let over_all = mean_b.add(&mean_a.negated());
        assert!(
            rounds_to(&over_all, verdict.observed_difference),
            "{case}: {verdict:?}"
        );
        // The pairs by seed, exactly, and the same from the rounded scores.
        let pairs: Vec<(Q, Q)> = a
            .iter()
            .filter_map(|(seed, x)| {
                let (_, y) = b.iter().find(|(other, _)| other == seed)?;
                Some((x.clone(), y.clone()))
            })
            .collect();
        if let Some(means) = &verdict.paired_means {
            let left: Vec<Q> = pairs.iter().map(|p| p.0.clone()).collect();
            let right: Vec<Q> = pairs.iter().map(|p| p.1.clone()).collect();
            assert!(rounds_to(&mean_of(&left), means.mean_a), "{case}");
            assert!(rounds_to(&mean_of(&right), means.mean_b), "{case}");
            let differences: Vec<Q> = pairs.iter().map(|(x, y)| y.add(&x.negated())).collect();
            assert!(
                rounds_to(&mean_of(&differences), means.difference),
                "{case}"
            );
        }
        let differences: Vec<Q> = pairs.iter().map(|(x, y)| y.add(&x.negated())).collect();
        let (difference, from_rounded) = match verdict.design {
            Design::PairedBySeed => {
                let (ra, rb) = (rounded(&verdict.a), rounded(&verdict.b));
                let rounded_sum = ra.iter().fold(Q::float(0.0), |sum, (seed, x)| {
                    match rb.iter().find(|(other, _)| other == seed) {
                        Some((_, y)) => sum.add(&Q::float(*y)).add(&Q::float(-*x)),
                        None => sum,
                    }
                });
                (mean_of(&differences), rounded_sum)
            }
            _ => {
                let rounded_mean = |pairs: Vec<(u64, f64)>| {
                    exact_mean(&pairs.iter().map(|p| p.1).collect::<Vec<_>>())
                };
                (
                    over_all.clone(),
                    rounded_mean(rounded(&verdict.b))
                        .add(&rounded_mean(rounded(&verdict.a)).negated()),
                )
            }
        };
        let sign = difference.num.signum();
        seen.ties += usize::from(sign == Ordering::Equal);
        seen.misleading_rounding += usize::from(from_rounded.num.signum() != sign);
        match &verdict.judgement {
            Judgement::Different {
                better, interval, ..
            } => {
                assert_ne!(sign, Ordering::Equal, "{case}: {verdict:?}");
                let expected = if sign == Ordering::Less {
                    &verdict.b
                } else {
                    &verdict.a
                };
                assert_eq!(better, expected, "{case}: {verdict:?}");
                if sign == Ordering::Less {
                    assert!(interval.high < 0.0, "{case}: {verdict:?}");
                } else {
                    assert!(interval.low > 0.0, "{case}: {verdict:?}");
                }
                seen.different += 1;
            }
            Judgement::NoDifferenceShown { interval, .. } => {
                assert!(
                    interval.low <= 0.0 && interval.high >= 0.0,
                    "{case}: {verdict:?}"
                );
                seen.no_difference += 1;
            }
            Judgement::NotEstablished { .. } => seen.other += 1,
        }
        // The half width against t times the exact standard error, and Welch's degrees of
        // freedom against their exact formula.
        let (interval, confidence, degrees) = match &verdict.judgement {
            Judgement::Different {
                interval,
                confidence,
                degrees_of_freedom,
                ..
            }
            | Judgement::NoDifferenceShown {
                interval,
                confidence,
                degrees_of_freedom,
                ..
            } => (*interval, *confidence, *degrees_of_freedom),
            Judgement::NotEstablished { .. } => continue,
        };
        let square = if verdict.design == Design::PairedBySeed {
            assert_eq!(degrees, (differences.len() - 1) as f64, "{case}");
            variance(&differences).divided(differences.len() as u64)
        } else {
            let share_a = variance(&values(&a)).divided(a.len() as u64);
            let share_b = variance(&values(&b)).divided(b.len() as u64);
            let below = share_a
                .mul(&share_a)
                .divided(a.len() as u64 - 1)
                .add(&share_b.mul(&share_b).divided(b.len() as u64 - 1));
            let square = share_a.add(&share_b);
            assert!(
                within(&square.mul(&square).over(&below), degrees, 1e-12),
                "{case}: {verdict:?}"
            );
            square
        };
        let t = |whole: f64| {
            common::student::quantile(
                confidence,
                whole as u32,
                easylabs_compare::student_t_critical(confidence, whole).unwrap(),
            )
        };
        if let Some(half) = half_width(interval.low, interval.high) {
            let low = half / t(degrees.floor()) * (1.0 - 1e-9);
            let high = half / t(degrees.ceil()) * (1.0 + 1e-9);
            let (low, high) = (Q::float(low), Q::float(high));
            assert!(
                low.mul(&low).compare(&square) != Ordering::Greater
                    && high.mul(&high).compare(&square) != Ordering::Less,
                "{case}: {verdict:?}"
            );
            seen.widths += 1;
        }
    }
}

/// Runs with the curve `x, ..., x, x + k * u` at steps 1 to 5: the trapezoid rule gives
/// the mean loss `x + k * u / 8` exactly.
fn tail_runs(x: f64, u: f64, ks: &[i64]) -> Vec<TestRun> {
    ks.iter()
        .enumerate()
        .map(|(index, k)| TestRun {
            seed: index as u64 + 1,
            steps: (1..=5).collect(),
            losses: vec![x, x, x, x, x + *k as f64 * u],
        })
        .collect()
}

#[test]
fn the_mean_losses_of_runs_are_judged_exactly_not_after_rounding_each_run() {
    // Ten runs each; every mean loss is x + k u / 8. Rounded run by run, A becomes nine
    // times x and once x + u, B nine times x + u and once x: a difference of 0.8 u where
    // the exact one is 0, or even -u / 80.
    let (x, u) = (1.5, f64::EPSILON);
    let mut a = vec![4; 9];
    a.push(8);
    let mut b = vec![5; 9];
    b.push(-1);
    let mut lower = vec![5; 9];
    lower.push(-2);
    let mut seen = Seen::default();
    for design in [Design::Independent, Design::PairedBySeed] {
        for (first, second) in [("A", "B"), ("B", "A"), ("A", "C"), ("C", "A")] {
            let runs = |label: &str| match label {
                "A" => tail_runs(x, u, &a),
                "B" => tail_runs(x, u, &b),
                _ => tail_runs(x, u, &lower),
            };
            let variants = [(first, runs(first)), (second, runs(second))];
            let options = options(design, ScoreKind::MeanLoss);
            let case = format!("{design:?} {first} {second}");
            compare_with_exact_scores(&case, &variants, &options, &mut seen);
            let built: Vec<Variant> = variants
                .iter()
                .enumerate()
                .map(|(index, (label, runs))| Variant {
                    label: (*label).into(),
                    runs: runs
                        .iter()
                        .map(|run| run.record(label, 0.001 * (index + 1) as f64))
                        .collect(),
                })
                .collect();
            let comparison = compare(&built, &options, &compare_limits()).unwrap();
            let verdict = &comparison.results.as_ref().unwrap().verdicts[0];
            assert!(
                !matches!(verdict.judgement, Judgement::Different { .. }),
                "{case}: {verdict:?}"
            );
            let expected = match (first, second) {
                ("A", "B") | ("B", "A") => 0.0,
                ("A", _) => -(u / 80.0),
                _ => u / 80.0,
            };
            assert_eq!(verdict.observed_difference, expected, "{case}");
        }
    }
    assert_eq!(seen.ties, 4, "{seen:?}");
    assert_eq!(seen.misleading_rounding, 8, "{seen:?}");
}

/// A float with the given last bit of its mantissa, for ties to even both ways.
fn base_value(rng: &mut Rng) -> f64 {
    let x = rng.pick(&[
        1.5,
        1.0,
        0.75,
        3.0,
        -1.25,
        1e-300,
        2f64.powi(-1000),
        1e300,
        f64::MIN_POSITIVE * 3.0,
    ]);
    if rng.range(0, 1) == 0 { next_up(x) } else { x }
}

#[test]
fn verdicts_follow_the_exact_scores_of_the_runs_where_rounding_each_run_would_mislead() {
    let mut rng = Rng::new(35);
    let mut seen = Seen::default();
    for case in 0..360 {
        let x = base_value(&mut rng);
        let u = next_up(x.abs()) - x.abs();
        let design = if case % 2 == 0 {
            Design::Independent
        } else {
            Design::PairedBySeed
        };
        let family = case % 3;
        let (variants, score) = if family < 2 {
            // Most runs round the same way, one run makes up for them: the groups tie
            // exactly, or nearly, where rounding run by run gives a clear difference.
            let n = rng.range(3, 10) as usize;
            let (r, s) = (rng.range(0, 7) as i64, rng.range(0, 7) as i64);
            let mut ka = vec![r; n - 1];
            ka.push(rng.range(0, 32) as i64 - 16);
            let mut kb = vec![s; n - 1];
            let sum: i64 = ka.iter().sum();
            let shift = rng.pick(&[-1, 0, 0, 1]);
            kb.push(sum - s * (n as i64 - 1) + shift);
            let mut runs_b = tail_runs(x, u, &kb);
            if family == 1 {
                rng.shuffle(&mut runs_b);
                for (index, run) in runs_b.iter_mut().enumerate() {
                    run.seed = index as u64 + 1;
                }
            }
            (
                vec![("A", tail_runs(x, u, &ka)), ("B", runs_b)],
                ScoreKind::MeanLoss,
            )
        } else {
            // Runs logged at different steps: the start of the common range lies between
            // two points of some runs, so the scores have different divisors.
            let (n_a, n_b) = (rng.range(3, 6) as usize, rng.range(3, 6) as usize);
            let grids: [&[u64]; 5] = [&[1, 4, 7], &[1, 6, 7], &[2, 7], &[2, 3, 7], &[1, 2, 7]];
            let mut make = |count: usize| -> Vec<TestRun> {
                (0..count)
                    .map(|index| {
                        let steps = rng.pick(&grids).to_vec();
                        let losses = steps
                            .iter()
                            .map(|_| x + (rng.range(0, 12) as f64 - 6.0) * u)
                            .collect();
                        TestRun {
                            seed: index as u64 + 1,
                            steps,
                            losses,
                        }
                    })
                    .collect()
            };
            let (mut a, b) = (make(n_a), make(n_b));
            // Every comparison starts at step 2.
            a[0].steps = vec![2, 7];
            a[0].losses.truncate(2);
            let score = if rng.range(0, 3) == 0 {
                ScoreKind::FinalLoss
            } else {
                ScoreKind::MeanLoss
            };
            (vec![("A", a), ("B", b)], score)
        };
        let mut options = options(design, score);
        options.confidence = rng.pick(&[0.5, 0.8, 0.95]);
        compare_with_exact_scores(&format!("case {case}"), &variants, &options, &mut seen);
    }
    assert!(seen.ties > 30, "{seen:?}");
    assert!(seen.misleading_rounding > 30, "{seen:?}");
    assert!(seen.different > 20 && seen.no_difference > 20, "{seen:?}");
    assert!(seen.widths > 100, "{seen:?}");
}

#[test]
fn a_difference_whose_interval_rounds_to_touch_zero_is_not_claimed() {
    // In units of d: the differences 1, 2, 2, 4 have the mean 2.25 and the standard error
    // sqrt(4.75 / 12); the interval at 95% starts near 0.248 d, which rounds to 0.
    let d = f64::from_bits(1);
    let curves = |finals: [f64; 4]| -> Vec<Vec<f64>> {
        finals
            .iter()
            .map(|last| vec![1.0, 1.0, 1.0, *last])
            .collect()
    };
    for (first, second) in [("A", "B"), ("B", "A")] {
        let finals = |label: &str| {
            if label == "A" {
                curves([0.0; 4])
            } else {
                curves([d, 2.0 * d, 2.0 * d, 4.0 * d])
            }
        };
        let variants = [
            variant_of(first, 0.001, &finals(first)),
            variant_of(second, 0.002, &finals(second)),
        ];
        let options = options(Design::PairedBySeed, ScoreKind::FinalLoss);
        let comparison = compare(&variants, &options, &compare_limits()).unwrap();
        let verdict = &comparison.results.as_ref().unwrap().verdicts[0];
        assert_eq!(
            verdict.judgement,
            Judgement::NotEstablished {
                reason: NotEstablishedReason::NotComputable {
                    what: "interval apart from zero".into()
                }
            },
            "{first} {second}"
        );
        // The interval itself is still there for whoever asks for it.
        let (a, b) = ([0.0; 4], [d, 2.0 * d, 2.0 * d, 4.0 * d]);
        let interval = paired(&a, &b, 0.95).unwrap().interval;
        assert_eq!(interval.low, 0.0);
    }
    // Scaled up by 2^60, the same differences show an interval apart from 0, and the
    // verdict is given.
    let up = |value: f64| value * 2f64.powi(60);
    let variants = [
        variant_of("A", 0.001, &curves([0.0; 4])),
        variant_of(
            "B",
            0.002,
            &curves([up(d), up(2.0 * d), up(2.0 * d), up(4.0 * d)]),
        ),
    ];
    let options = options(Design::PairedBySeed, ScoreKind::FinalLoss);
    let comparison = compare(&variants, &options, &compare_limits()).unwrap();
    let verdict = &comparison.results.as_ref().unwrap().verdicts[0];
    assert!(
        matches!(&verdict.judgement, Judgement::Different { better, interval, .. }
            if better == "A" && interval.low > 0.0),
        "{verdict:?}"
    );
}

/// The exact sample variance (divisor `n - 1`) of `values`.
fn variance(values: &[Q]) -> Q {
    let mean = mean_of(values);
    values
        .iter()
        .fold(Q::float(0.0), |sum, value| {
            let deviation = value.add(&mean.negated());
            sum.add(&deviation.mul(&deviation))
        })
        .divided(values.len() as u64 - 1)
}

/// Whether `shown` is within 2^-50 of `sqrt(square)`, relative, checked on the squares.
fn root_is_close(square: &Q, shown: f64) -> bool {
    let shown = Q::float(shown).mul(&Q::float(shown));
    let scale = 1u64 << 48;
    shown.compare(&square.times(scale - 1).divided(scale)) != Ordering::Less
        && shown.compare(&square.times(scale + 1).divided(scale)) != Ordering::Greater
}

/// Whether `shown` is within `relative` of `exact`.
fn within(exact: &Q, shown: f64, relative: f64) -> bool {
    Q::float(shown * (1.0 - relative)).compare(exact) != Ordering::Greater
        && Q::float(shown * (1.0 + relative)).compare(exact) != Ordering::Less
}

/// The half width of an interval, where its ends lie in the normal range and close enough
/// to each other for their rounding to leave the half width within 2^-30.
fn half_width(low: f64, high: f64) -> Option<f64> {
    let half = high / 2.0 - low / 2.0;
    let centre = high / 2.0 + low / 2.0;
    (low.is_normal() && high.is_normal() && half >= centre.abs() * 2f64.powi(-20)).then_some(half)
}

#[test]
fn standard_errors_degrees_of_freedom_and_interval_ends_match_an_independent_calculation() {
    use common::student::quantile;
    let mut rng = Rng::new(36);
    let mut checked = [0usize; 6];
    for case in 0..1500 {
        let (n_a, n_b) = (rng.range(2, 6) as usize, rng.range(2, 6) as usize);
        let draw = |rng: &mut Rng, n: usize| -> Vec<f64> {
            if case % 4 == 0 {
                (0..n).map(|_| hard_value(rng)).collect()
            } else if case % 4 == 1 {
                (0..n).map(|_| rng.between(-10.0, 10.0)).collect()
            } else {
                group(rng, n)
            }
        };
        let (a, b) = (draw(&mut rng, n_a), draw(&mut rng, n_b));
        let confidence = rng.pick(&[1e-9, 0.3, 0.8, 0.9, 0.95, 0.99, 0.999]);
        let t = |degrees: f64| {
            let whole = degrees as u32;
            quantile(
                confidence,
                whole,
                easylabs_compare::student_t_critical(confidence, degrees).unwrap(),
            )
        };
        let floats = |values: &[f64]| -> Vec<Q> { values.iter().map(|v| Q::float(*v)).collect() };

        // A group: the spread within 2^-50 where it is normal, within 2^-1074 below that,
        // and the interval of the mean t * spread / sqrt(n) to each side.
        if let Ok(stats) = describe(&a, confidence)
            && let (Some(deviation), Some(interval)) = (stats.std_dev, stats.interval)
        {
            let exact = variance(&floats(&a));
            if deviation.is_normal() {
                assert!(root_is_close(&exact, deviation), "case {case}: {a:?}");
                checked[0] += 1;
            } else {
                let tiny = f64::from_bits(1);
                let low = Q::float((deviation - tiny).max(0.0));
                let high = Q::float(deviation + tiny);
                assert!(
                    low.mul(&low).compare(&exact) != Ordering::Greater
                        && high.mul(&high).compare(&exact) != Ordering::Less,
                    "case {case}: {a:?} gave {deviation:e}"
                );
                checked[1] += 1;
            }
            if let Some(half) = half_width(interval.low, interval.high)
                && deviation.is_normal()
            {
                let expected = t((a.len() - 1) as f64) * deviation / (a.len() as f64).sqrt();
                assert!(
                    (half - expected).abs() <= 1e-9 * expected,
                    "case {case}: {a:?}: {half:e} against {expected:e}"
                );
                checked[2] += 1;
            }
        }

        // Welch: the standard error from the exact variances, the degrees of freedom from
        // the exact Welch-Satterthwaite formula, and the half width between the quantiles
        // of the whole degrees of freedom around them.
        if let Ok(interval) = welch(&a, &b, confidence) {
            let share_a = variance(&floats(&a)).divided(a.len() as u64);
            let share_b = variance(&floats(&b)).divided(b.len() as u64);
            let square = share_a.add(&share_b);
            if interval.standard_error.is_normal() {
                assert!(
                    root_is_close(&square, interval.standard_error),
                    "case {case}: {a:?} {b:?}: {interval:?}"
                );
                let below = share_a
                    .mul(&share_a)
                    .divided(a.len() as u64 - 1)
                    .add(&share_b.mul(&share_b).divided(b.len() as u64 - 1));
                let degrees = square.mul(&square).over(&below);
                assert!(
                    within(&degrees, interval.degrees_of_freedom, 1e-12),
                    "case {case}: {a:?} {b:?}: {interval:?}"
                );
                checked[3] += 1;
                if let Some(half) = half_width(interval.interval.low, interval.interval.high) {
                    let df = interval.degrees_of_freedom;
                    let error = interval.standard_error;
                    let upper = t(df.floor()) * error * (1.0 + 1e-9);
                    let lower = t(df.ceil()) * error * (1.0 - 1e-9);
                    assert!(
                        half >= lower && half <= upper,
                        "case {case}: {a:?} {b:?}: {half:e} not in [{lower:e}, {upper:e}]"
                    );
                    checked[4] += 1;
                }
            }
        }

        // Pairs: the standard error of the exact differences, n - 1 degrees of freedom.
        if a.len() == b.len()
            && let Ok(interval) = paired(&a, &b, confidence)
        {
            let differences: Vec<Q> = a
                .iter()
                .zip(&b)
                .map(|(x, y)| Q::float(*y).add(&Q::float(-*x)))
                .collect();
            assert_eq!(interval.degrees_of_freedom, (a.len() - 1) as f64);
            if interval.standard_error.is_normal() {
                let square = variance(&differences).divided(a.len() as u64);
                assert!(
                    root_is_close(&square, interval.standard_error),
                    "case {case}: {a:?} {b:?}: {interval:?}"
                );
                if let Some(half) = half_width(interval.interval.low, interval.interval.high) {
                    let expected = t((a.len() - 1) as f64) * interval.standard_error;
                    assert!(
                        (half - expected).abs() <= 1e-9 * expected,
                        "case {case}: {a:?} {b:?}: {half:e} against {expected:e}"
                    );
                }
                checked[5] += 1;
            }
        }
    }
    assert!(checked.iter().all(|count| *count > 30), "{checked:?}");
}
