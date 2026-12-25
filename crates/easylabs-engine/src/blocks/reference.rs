//! The references of the standard layers: what each layer computes, once more in `f64`
//! and written apart from [`Ops`](easylabs_api::Ops), with a bound on how far an `f32`
//! computation of it may be off.
//!
//! Every number is carried as a [`Bound`]: the exact value of the definition and the most
//! an `f32` computation of it can be away from that value. An operation carries the error
//! of its operands through with the largest slope it has between their bounds, and adds
//! the rounding of `f32` to its result: half a spacing of `f32`, at most `u = 2^-24` of
//! its size, plus the smallest normal number for results that fall below the normal
//! range. A sum of `n` terms, added in whatever order, rounds by at most
//! `γ(n - 1) = (n - 1) u / (1 - (n - 1) u)` of the sum of the sizes of its terms; that
//! holds for a matrix product too, with or without fused multiply-adds. The functions of
//! the library (`exp`, `log`, `erf`) are held to four times `u` of their size, `erf` also to
//! `2^-22` absolute and `log` near 1 to `2^-21`, more than the polynomial approximations a
//! graphics card uses are off.
//!
//! Where a bound reaches the largest `f32`, the computation may overflow, and where a
//! divisor may be 0 it may divide by it: there the reference does not judge, and gives no
//! values for that point. Neither does it judge where a bound is no longer small next to
//! the numbers it belongs to (see [`TELLING`]): agreeing within it would show nothing.

use easylabs_api::{BlockError, Expected, HostTensor, HostValues};
use std::collections::BTreeMap;

/// The rounding of one `f32` operation, relative to its result: `2^-24`.
const UNIT: f64 = 1.0 / 16_777_216.0;

/// The rounding of the `f64` that computes the exact value, relative to the size it
/// handles, with room to spare: `2^-50`.
const OWN_ROUNDING: f64 = 1.0 / 1_125_899_906_842_624.0;

/// The rounding of a result below the normal range of `f32`, also where a device flushes
/// it to 0: the smallest normal `f32`.
const TINY: f64 = f32::MIN_POSITIVE as f64;

/// How many units of rounding a function of the library may be off.
const LIBRARY: f64 = 4.0;

/// How far `erf` of a graphics card may be off in absolute terms: `2^-22`.
const ERF_ABSOLUTE: f64 = 1.0 / 4_194_304.0;

/// How many units of rounding the logarithm of a graphics card may be off in absolute terms
/// for numbers near 1, where it is near 0 itself: `2^-21`.
const LOG_NEAR_ONE: f64 = 8.0;

/// The smallest size that `f32` rounds to infinity: `2^128 - 2^103`.
const OVERFLOW: f64 = 3.402_823_567_797_336_6e38;

/// How large the bound of a number may be next to the largest number of its output: 1/256.
/// Beyond it the reference does not judge the point. So wherever it judges, an output whose
/// every number is off by a hundredth of its size is found, at the latest at the largest.
const TELLING: f64 = 1.0 / 256.0;

/// The size below which a number counts as 0 for [`TELLING`]: far below every number a
/// model computes with, far above the smallest normal numbers the bounds add up.
const NOTHING: f64 = 1e-30;

/// A number an `f32` computation gives: the exact `value` of what it computes and the
/// most the `f32` result can be away from it. An `error` of infinity says that the
/// computation may not give a finite number at all.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Bound {
    pub value: f64,
    pub error: f64,
}

/// The answer a layer reference gives; see [`easylabs_api::Layer::reference`].
pub(super) type Answer = Option<Result<BTreeMap<String, Expected>, BlockError>>;

/// `x`, or infinity where `x` is not a number: a product of 0 and an unbounded error.
fn carried(x: f64) -> f64 {
    if x.is_nan() { f64::INFINITY } else { x }
}

/// `γ(n) = n u / (1 - n u)`, the relative rounding of a sum of `n + 1` terms.
fn gamma(count: usize) -> f64 {
    let share = count as f64 * UNIT;
    if share >= 0.5 {
        return f64::INFINITY;
    }
    share / (1.0 - share)
}

impl Bound {
    /// A number given in `f32`, without error.
    pub fn exact(value: f32) -> Self {
        Self {
            value: f64::from(value),
            error: 0.0,
        }
    }

    /// A number the reference cannot bound, so that it does not judge the point.
    pub fn unbounded() -> Self {
        Self {
            value: 0.0,
            error: f64::INFINITY,
        }
    }

    /// A constant that is `exact` by definition and `stored` in `f32`.
    pub fn constant(exact: f64, stored: f32) -> Self {
        Self {
            value: exact,
            error: (f64::from(stored) - exact).abs(),
        }
    }

    /// The result of one `f32` operation with the exact value `value`, `carried` from the
    /// errors of its operands, and `rounding` units of rounding.
    fn rounded(value: f64, carried_error: f64, rounding: f64) -> Self {
        let carried_error = carried(carried_error);
        let size = value.abs() + carried_error;
        let error = carried_error + (rounding * UNIT + OWN_ROUNDING) * size + TINY;
        if !(size < OVERFLOW && error.is_finite() && value.is_finite()) {
            return Self {
                value: if value.is_finite() { value } else { 0.0 },
                error: f64::INFINITY,
            };
        }
        Self { value, error }
    }

    pub fn add(self, other: Self) -> Self {
        Self::rounded(self.value + other.value, self.error + other.error, 1.0)
    }

    pub fn sub(self, other: Self) -> Self {
        Self::rounded(self.value - other.value, self.error + other.error, 1.0)
    }

    pub fn mul(self, other: Self) -> Self {
        let error = self.value.abs() * other.error
            + other.value.abs() * self.error
            + self.error * other.error;
        Self::rounded(self.value * other.value, error, 1.0)
    }

    /// The quotient; unbounded where the divisor may be 0.
    pub fn div(self, other: Self) -> Self {
        let lowest = other.value.abs() - other.error;
        // Not a number counts as possibly 0.
        if lowest.is_nan() || lowest <= 0.0 {
            return Self::unbounded();
        }
        let error = (self.value.abs() * other.error + other.value.abs() * self.error)
            / (other.value.abs() * lowest);
        Self::rounded(self.value / other.value, error, 1.0)
    }

    pub fn sqrt(self) -> Self {
        let value = self.value.max(0.0);
        let lowest = (value - self.error).max(0.0);
        let root = value.sqrt();
        // The root moves most at the low end of the bounds.
        Self::rounded(root, root - lowest.sqrt(), 1.0)
    }

    /// The error function, as the library of `f32` computes it.
    pub fn erf(self) -> Self {
        let nearest = (self.value.abs() - self.error).max(0.0);
        let steepest = std::f64::consts::FRAC_2_SQRT_PI * (-nearest * nearest).exp();
        let mut result = Self::rounded(erf(self.value), steepest * self.error, LIBRARY);
        result.error += ERF_ABSOLUTE;
        result
    }

    /// The sigmoid `1 / (1 + exp(-x))`. A library computes it as a quotient of exponentials
    /// or as `exp(-log(1 + exp(-x)))`. On the second way the result is off by as large a
    /// share of itself as the logarithm is off in absolute terms.
    pub fn sigmoid(self) -> Self {
        // The slope `s(x) s(-x)` falls to both sides of 0.
        let nearest = (self.value.abs() - self.error).max(0.0);
        let steepest = sigmoid(nearest) * sigmoid(-nearest);
        // The size of the logarithm: `-x` and a little more on the left, near 0 on the right.
        let logarithm = (-self.value).max(0.0) + (-self.value.abs()).exp().ln_1p();
        let rounding = 2.0 * LIBRARY + 2.0 + LOG_NEAR_ONE + LIBRARY * logarithm;
        Self::rounded(sigmoid(self.value), steepest * self.error, rounding)
    }

    /// The cosine and the sine of the angle, computed in `f64` from the angle in `f32` and
    /// then rounded. An angle off by `d` moves both by at most `d`, and by at most 2.
    pub fn cos_sin(self) -> (Self, Self) {
        let (sine, cosine) = self.value.sin_cos();
        let moved = self.error.min(2.0);
        (
            Self::rounded(cosine, moved, 1.0),
            Self::rounded(sine, moved, 1.0),
        )
    }
}

/// The sum of `terms`, added in any order in `f32`.
pub(super) fn sum(terms: &[Bound]) -> Bound {
    let value: f64 = terms.iter().map(|term| term.value).sum();
    let error: f64 = terms.iter().map(|term| term.error).sum();
    let sizes: f64 = terms.iter().map(|term| term.value.abs() + term.error).sum();
    let rounding = gamma(terms.len().saturating_sub(1)) * sizes
        + OWN_ROUNDING * sizes
        + terms.len() as f64 * TINY;
    let error = carried(error + rounding);
    let reach = value.abs() + error;
    // Not a number counts as beyond.
    if reach.is_nan() || reach >= OVERFLOW {
        return Bound::unbounded();
    }
    Bound { value, error }
}

/// The sum of the products of `left` and `right`, element by element.
pub(super) fn dot(left: impl Iterator<Item = Bound>, right: impl Iterator<Item = Bound>) -> Bound {
    let products: Vec<Bound> = left.zip(right).map(|(a, b)| a.mul(b)).collect();
    sum(&products)
}

/// The mean of `terms`: their sum divided by their number.
pub(super) fn mean(terms: &[Bound]) -> Bound {
    sum(terms).div(Bound::exact(terms.len() as f32))
}

/// The Gaussian error linear unit `x (1 + erf(x / sqrt 2)) / 2`, in the steps the
/// library takes: divide by `sqrt 2` as an `f32`, `erf`, add 1, multiply by `x`, halve.
pub(super) fn gelu(x: Bound) -> Bound {
    let root = Bound::constant(std::f64::consts::SQRT_2, std::f32::consts::SQRT_2);
    let inner = x.div(root).erf();
    let lifted = inner.add(Bound::exact(1.0));
    x.mul(lifted).div(Bound::exact(2.0))
}

/// The shares of a softmax over `row`, where only the places `visible` takes part and
/// the others get exactly 0.
///
/// The `f32` computation subtracts the largest score, takes `exp`, sums and divides. A
/// common shift of all scores leaves the shares as they are, so what moves a share is how
/// far each exponent is off on its own, `a_k`: by the error of its score, by the rounding
/// of the difference to the largest score and, where the library goes through the logarithm
/// of the sum, by the rounding of that logarithm. With the exact shares `p` the share `i`
/// then moves by
///
/// `p_i sum over the others k of p_k (exp(a_i) - exp(a_k)) / sum over all k of p_k exp(a_k)`.
///
/// With `A_k` the most `a_k` can be, the difference is at most `2 sinh(max(A_i, A_k))`, and
/// the sum below is at least `exp(-A)` with the mean `A` of the `A_k` weighted by `p`. A
/// share is never off by more than the way from it to 0 or to 1. The rounding of `exp`, of
/// the sum and of the division adds `γ(n)` and a few units of the share.
pub(super) fn softmax(row: &[Bound], visible: impl Fn(usize) -> bool) -> Vec<Bound> {
    let seen: Vec<usize> = (0..row.len()).filter(|place| visible(*place)).collect();
    let largest = seen
        .iter()
        .map(|place| row[*place].value)
        .fold(f64::NEG_INFINITY, f64::max);
    let worst = seen
        .iter()
        .map(|place| row[*place].error)
        .fold(0.0, f64::max);
    let mut shares = vec![Bound::exact(0.0); row.len()];
    if !worst.is_finite() {
        for place in seen {
            shares[place] = Bound::unbounded();
        }
        return shares;
    }
    let count = seen.len() as f64;
    // How far each score lies below the largest, and how far its exponent may be off.
    let exponents: Vec<(f64, f64)> = seen
        .iter()
        .map(|place| {
            let distance = largest - row[*place].value;
            let rounded = 2.0 * UNIT * (distance + 2.0 * worst + count.ln() + 1.0);
            let own = OWN_ROUNDING * (1.0 + distance);
            (distance, row[*place].error + rounded + own)
        })
        .collect();
    let total: f64 = exponents
        .iter()
        .map(|(distance, _)| (-distance).exp())
        .sum();
    let mean: f64 = exponents
        .iter()
        .map(|(distance, off)| (-distance).exp() / total * off)
        .sum();
    let rounding = (2.0 * LIBRARY + 4.0) * UNIT + gamma(seen.len()) + OWN_ROUNDING;
    for (own, (distance, off)) in exponents.iter().enumerate() {
        let value = (-distance).exp() / total;
        let mut others = 0.0;
        let mut moved = 0.0;
        for (other, (further, other_off)) in exponents.iter().enumerate() {
            if other == own {
                continue;
            }
            others += (-further).exp() / total;
            // The exponentials of the two shares and of the bounds in one: far below the
            // largest score none of them counts, however far it may be off.
            let reach = off.max(*other_off);
            moved += (reach + mean - distance - further).exp() * -(-2.0 * reach).exp_m1()
                / (total * total);
        }
        let moved = moved.min(value.max(others));
        shares[seen[own]] = Bound {
            value,
            error: moved + (value + moved) * rounding + TINY,
        };
    }
    shares
}

/// The sigmoid of `x`, without a loss of digits on either side.
fn sigmoid(x: f64) -> f64 {
    if x >= 0.0 {
        1.0 / (1.0 + (-x).exp())
    } else {
        x.exp() / (1.0 + x.exp())
    }
}

/// The error function `erf(x)`, to about `1e-15`: its power series below 2, one less
/// the continued fraction of `erfc` above.
fn erf(value: f64) -> f64 {
    if value.is_nan() {
        value
    } else if value.abs() < 2.0 {
        erf_series(value)
    } else {
        value.signum() * (1.0 - erfc_continued_fraction(value.abs()))
    }
}

/// `2/sqrt(pi) * sum (-1)^n x^(2n+1) / (n! (2n+1))`, for `|x| < 2`.
fn erf_series(value: f64) -> f64 {
    let square = value * value;
    let mut term = value;
    let mut total = value;
    for n in 1..120_u32 {
        term *= -square / f64::from(n);
        let addend = term / f64::from(2 * n + 1);
        total += addend;
        if addend.abs() <= 1e-18 * total.abs() {
            break;
        }
    }
    total * std::f64::consts::FRAC_2_SQRT_PI
}

/// `erfc(x) = exp(-x^2) / sqrt(pi) / (x + (1/2) / (x + 1 / (x + (3/2) / (x + ...))))`,
/// for `x >= 2`, evaluated from the back.
fn erfc_continued_fraction(value: f64) -> f64 {
    const LEVELS: u32 = 200;
    let mut fraction = value;
    for level in (1..=LEVELS).rev() {
        fraction = value + f64::from(level) / 2.0 / fraction;
    }
    (-value * value).exp() / std::f64::consts::PI.sqrt() / fraction
}

/// The values the reference gives for `bounds`, the numbers of one output, each with its
/// bound as the allowance; no values where one of them is not bounded, or not small next to
/// the largest number (see [`TELLING`]).
pub(super) fn expected(bounds: &[Bound]) -> Option<Expected> {
    let largest = bounds
        .iter()
        .map(|bound| bound.value.abs())
        .fold(NOTHING, f64::max);
    let judged = bounds.iter().all(|bound| {
        bound.value.abs() + bound.error < OVERFLOW && bound.error <= TELLING * largest
    });
    judged.then(|| {
        Expected::new(
            bounds.iter().map(|bound| bound.value).collect(),
            bounds.iter().map(|bound| bound.error).collect(),
        )
    })
}

/// The answer of a layer reference with the single output `name`: an error where the
/// inputs do not fit, no values where the reference does not judge this point.
pub(super) fn answer(name: &str, computed: Result<Vec<Bound>, BlockError>) -> Answer {
    match computed {
        Err(error) => Some(Err(error)),
        Ok(bounds) => {
            let expected = expected(&bounds)?;
            Some(Ok(BTreeMap::from([(name.to_owned(), expected)])))
        }
    }
}

/// Fails unless `values`, the tensor `name`, holds `count` numbers.
pub(super) fn sized<T>(name: &str, values: &[T], count: usize) -> Result<(), BlockError> {
    if values.len() == count {
        return Ok(());
    }
    Err(BlockError::Invalid {
        reason: format!(
            "the reference was given {} values for \"{name}\", {count} are needed",
            values.len()
        ),
    })
}

/// A broadcast shape, and for every element of it the places in the two tensors it is
/// taken from.
pub(super) type Broadcast = (Vec<usize>, Vec<(usize, usize)>);

/// The shape both shapes broadcast to, and for every element of it the places in the
/// two tensors it is taken from.
pub(super) fn broadcast(left: &[usize], right: &[usize]) -> Result<Broadcast, BlockError> {
    let rank = left.len().max(right.len());
    let padded = |shape: &[usize]| -> Vec<usize> {
        let mut padded = vec![1; rank - shape.len()];
        padded.extend_from_slice(shape);
        padded
    };
    let (left, right) = (padded(left), padded(right));
    let mut shape = Vec::with_capacity(rank);
    for (one, other) in left.iter().zip(&right) {
        shape.push(match (*one, *other) {
            (a, b) if a == b => a,
            (1, b) => b,
            (a, 1) => a,
            _ => {
                return Err(BlockError::Invalid {
                    reason: format!("the shapes {left:?} and {right:?} cannot be combined"),
                });
            }
        });
    }
    let count: usize = shape.iter().product();
    let mut places = Vec::with_capacity(count);
    for flat in 0..count {
        let (mut rest, mut one, mut other) = (flat, 0, 0);
        let (mut one_stride, mut other_stride) = (1, 1);
        for axis in (0..rank).rev() {
            let index = rest % shape[axis];
            rest /= shape[axis];
            if left[axis] != 1 {
                one += index * one_stride;
            }
            if right[axis] != 1 {
                other += index * other_stride;
            }
            one_stride *= left[axis];
            other_stride *= right[axis];
        }
        places.push((one, other));
    }
    Ok((shape, places))
}

/// The shape and the floating point values of the tensor `name` of `tensors`.
pub(super) fn floats<'a>(
    tensors: &'a BTreeMap<String, HostTensor>,
    name: &str,
) -> Result<(&'a [usize], &'a [f32]), BlockError> {
    let missing = || BlockError::Invalid {
        reason: format!("the reference was given no floating point tensor \"{name}\""),
    };
    let tensor = tensors.get(name).ok_or_else(missing)?;
    match tensor.values() {
        HostValues::F32(values) => Ok((tensor.shape(), values)),
        HostValues::I64(_) => Err(missing()),
    }
}

/// The shape and the whole numbers of the tensor `name` of `tensors`.
pub(super) fn wholes<'a>(
    tensors: &'a BTreeMap<String, HostTensor>,
    name: &str,
) -> Result<(&'a [usize], &'a [i64]), BlockError> {
    let missing = || BlockError::Invalid {
        reason: format!("the reference was given no tensor of whole numbers \"{name}\""),
    };
    let tensor = tensors.get(name).ok_or_else(missing)?;
    match tensor.values() {
        HostValues::I64(values) => Ok((tensor.shape(), values)),
        HostValues::F32(_) => Err(missing()),
    }
}

/// Every value without error.
pub(super) fn exact(values: &[f32]) -> Vec<Bound> {
    values.iter().map(|value| Bound::exact(*value)).collect()
}

/// The matrix `name` of `[from, to]` among the trainable tensors `params` and, if `bias`
/// names one, the bias of `to`.
pub(super) fn product_params<'a>(
    params: &'a BTreeMap<String, HostTensor>,
    name: &str,
    bias: Option<&str>,
    from: usize,
    to: usize,
) -> Result<(&'a [f32], Option<&'a [f32]>), BlockError> {
    let (_, weight) = floats(params, name)?;
    sized(name, weight, from * to)?;
    let bias = match bias {
        Some(bias_name) => {
            let (_, bias) = floats(params, bias_name)?;
            sized(bias_name, bias, to)?;
            Some(bias)
        }
        None => None,
    };
    Ok((weight, bias))
}

/// The row of a table of `vocabulary` rows of `width` numbers for every token id, copied as
/// it is. The table is the trainable tensor `name`, the ids the input `input`.
pub(super) fn looked_up(
    (name, table): (&str, &[f32]),
    (input, ids): (&str, &[i64]),
    vocabulary: usize,
    width: usize,
) -> Result<Vec<Bound>, BlockError> {
    sized(name, table, vocabulary * width)?;
    let mut rows = Vec::with_capacity(ids.len() * width);
    for id in ids {
        let row = usize::try_from(*id)
            .ok()
            .filter(|row| *row < vocabulary)
            .ok_or_else(|| BlockError::Input {
                input: input.to_owned(),
                reason: format!("holds the token {id}, the vocabulary has {vocabulary} entries"),
            })?;
        rows.extend(exact(&table[row * width..(row + 1) * width]));
    }
    Ok(rows)
}

/// `rows` of `input`, each of `from` numbers, times the matrix `weight` of
/// `[from, to]`, plus `bias` where there is one: `rows` of `to` numbers.
pub(super) fn affine(
    input: &[Bound],
    from: usize,
    weight: &[f32],
    to: usize,
    bias: Option<&[f32]>,
) -> Vec<Bound> {
    let mut result = Vec::with_capacity(input.len() / from.max(1) * to);
    for row in input.chunks(from.max(1)) {
        for column in 0..to {
            let product = dot(
                row.iter().copied(),
                (0..from).map(|k| Bound::exact(weight[k * to + column])),
            );
            result.push(match bias {
                Some(bias) => product.add(Bound::exact(bias[column])),
                None => product,
            });
        }
    }
    result
}

/// The angle the rotary position embedding turns the pair `pair` of a head of `width`
/// features by at `position`: `position * theta^(-2 pair / width)`, worked out from that
/// definition alone.
///
/// Published models compute it in `f32`, and so does the block: the exponent
/// `2 pair / width`, the power of `theta`, its inverse and the product with the position,
/// which `f32` holds exactly. Each of the four rounds once; a rounded exponent moves the
/// power by up to `ln(theta)` times as much. The first pair has the exponent 0, the power 1
/// and so the position itself as its angle: there nothing rounds.
fn angle(position: usize, pair: usize, width: usize, theta: f32) -> Bound {
    let exponent = 2.0 * pair as f64 / width as f64;
    let logarithm = f64::from(theta).ln() * exponent;
    let value = position as f64 * (-logarithm).exp();
    let share = if pair == 0 {
        0.0
    } else {
        (logarithm * UNIT).exp() * (1.0 + gamma(3)) - 1.0
    };
    let own = OWN_ROUNDING * (1.0 + logarithm);
    Bound {
        value,
        error: value * (share + own),
    }
}

/// `lines` of `width` numbers, position after position of sequences of `length`, with every
/// head of `head_width` numbers turned by the rotary position embedding of the base `theta`:
/// the pair `(a, b)` of the features `i` and `i + head_width / 2` becomes
/// `(a cos t - b sin t, a sin t + b cos t)` with the angle `t` of the position and the pair.
pub(super) fn rotated(
    lines: &[Bound],
    width: usize,
    head_width: usize,
    length: usize,
    theta: f32,
) -> Vec<Bound> {
    let half = head_width / 2;
    let mut result = lines.to_vec();
    for (row, line) in result.chunks_mut(width.max(1)).enumerate() {
        let position = row % length.max(1);
        for pair in 0..half {
            let (cosine, sine) = angle(position, pair, head_width, theta).cos_sin();
            for head in line.chunks_mut(head_width) {
                let (first, second) = (head[pair], head[pair + half]);
                head[pair] = first.mul(cosine).sub(second.mul(sine));
                head[pair + half] = first.mul(sine).add(second.mul(cosine));
            }
        }
    }
    result
}

/// How the features of an attention are split.
#[derive(Debug, Clone, Copy)]
pub(super) struct Heads {
    /// The number of query heads.
    pub queries: usize,
    /// The number of heads of keys and values; query head `h` reads the head
    /// `h / (queries / sources)` of them.
    pub sources: usize,
    /// The width of one head.
    pub width: usize,
    /// The number of positions of a sequence.
    pub length: usize,
}

/// The causal mix of attention, for every query head and position: the scores
/// `q . k / sqrt(width)` of itself and of every earlier position, their softmax, and the sum
/// of the values with those shares. `queries` holds one line of all query heads per position,
/// `keys` and `values` one line of all their heads; the result has the form of `queries`.
pub(super) fn attended(
    queries: &[Bound],
    keys: &[Bound],
    values: &[Bound],
    heads: Heads,
) -> Vec<Bound> {
    let Heads {
        queries: count,
        sources,
        width,
        length,
    } = heads;
    let share = count / sources.max(1);
    let scale = Bound::constant(1.0 / (width as f64).sqrt(), 1.0 / (width as f32).sqrt());
    let mut mixed = vec![Bound::exact(0.0); queries.len()];
    for sequence in 0..queries.len() / (length * count * width).max(1) {
        for head in 0..count {
            let source = head / share.max(1);
            let asked = |position: usize, feature: usize| {
                ((sequence * length + position) * count + head) * width + feature
            };
            let read = |position: usize, feature: usize| {
                ((sequence * length + position) * sources + source) * width + feature
            };
            for looking in 0..length {
                let scores: Vec<Bound> = (0..length)
                    .map(|seen| {
                        dot(
                            (0..width).map(|feature| queries[asked(looking, feature)]),
                            (0..width).map(|feature| keys[read(seen, feature)]),
                        )
                        .mul(scale)
                    })
                    .collect();
                let shares = softmax(&scores, |seen| seen <= looking);
                for feature in 0..width {
                    mixed[asked(looking, feature)] = dot(
                        shares.iter().copied(),
                        (0..length).map(|seen| values[read(seen, feature)]),
                    );
                }
            }
        }
    }
    mixed
}

/// Whether `shape` holds `rows` lines of `width` numbers and `values` fills it.
pub(super) fn lines(shape: &[usize], values: usize) -> Result<(usize, usize), BlockError> {
    let width = shape.last().copied().unwrap_or(0);
    let count: usize = shape.iter().product();
    if width == 0 || count != values {
        return Err(BlockError::Invalid {
            reason: format!(
                "the reference was given {values} values for the shape {shape:?}, which needs \
                 a last axis of at least 1"
            ),
        });
    }
    Ok((count / width, width))
}

/// What a norm divides a line by whose largest size is `largest`: 1 inside the range it
/// squares as it is, the largest size, at least `floor`, outside it.
fn scale_of(largest: f32, floor: f32) -> f32 {
    const SQUARED_AS_IS: f32 = 1_099_511_627_776.0;
    if largest > SQUARED_AS_IS {
        largest
    } else if largest < SQUARED_AS_IS.recip() {
        largest.max(floor)
    } else {
        1.0
    }
}

/// Layer normalization of one line: `gain (x - mean) / sqrt(variance + epsilon) + bias`,
/// in the steps the norm takes in `f32`. Lines of very large or very small values are
/// first divided by their largest size; that leaves the exact value as it is and moves
/// the rounding.
pub(super) fn layer_norm(line: &[f32], gain: &[f32], bias: &[f32], epsilon: f32) -> Vec<Bound> {
    let largest = line
        .iter()
        .fold(0.0_f32, |most, value| most.max(value.abs()));
    let scale = Bound::exact(scale_of(largest, epsilon.sqrt().max(f32::MIN_POSITIVE)));
    let scaled: Vec<Bound> = line
        .iter()
        .map(|value| divided(Bound::exact(*value), scale))
        .collect();
    let center = mean(&scaled);
    let centered: Vec<Bound> = scaled.iter().map(|value| value.sub(center)).collect();
    let squares: Vec<Bound> = centered.iter().map(|value| value.mul(*value)).collect();
    let variance = mean(&squares);
    let root_epsilon = Bound::constant(f64::from(epsilon).sqrt(), epsilon.sqrt());
    let floor = divided(root_epsilon, scale);
    // The block divides the variance and the floor by the larger of their roots and
    // multiplies the root back: in exact numbers that changes nothing, in `f32` it
    // rounds a few times more.
    let unit = variance.value.sqrt().max(floor.value);
    let unit = Bound::exact(if unit > 0.0 { unit as f32 } else { 1.0 });
    let share = variance.div(unit).div(unit);
    let lowered = floor.div(unit);
    let total = share.add(lowered.mul(lowered));
    let deviation = total.sqrt().mul(unit);
    centered
        .iter()
        .zip(gain.iter().zip(bias))
        .map(|(value, (gain, bias))| {
            value
                .div(deviation)
                .mul(Bound::exact(*gain))
                .add(Bound::exact(*bias))
        })
        .collect()
}

/// Root mean square normalization of one line: `gain x / sqrt(mean(x^2) + epsilon)`, in
/// the steps the norm takes in `f32`.
pub(super) fn rms_norm(line: &[f32], gain: &[f32], epsilon: f32) -> Vec<Bound> {
    let largest = line
        .iter()
        .fold(0.0_f32, |most, value| most.max(value.abs()));
    let scale = Bound::exact(scale_of(largest, epsilon.sqrt().max(f32::MIN_POSITIVE)));
    let scaled: Vec<Bound> = line
        .iter()
        .map(|value| divided(Bound::exact(*value), scale))
        .collect();
    let share = divided(divided(Bound::exact(epsilon), scale), scale);
    let squares: Vec<Bound> = scaled.iter().map(|value| value.mul(*value)).collect();
    let size = mean(&squares).add(share).sqrt();
    scaled
        .iter()
        .zip(gain)
        .map(|(value, gain)| value.div(size).mul(Bound::exact(*gain)))
        .collect()
}

/// `value / scale`, exact where the scale is 1.
fn divided(value: Bound, scale: Bound) -> Bound {
    if scale.value == 1.0 {
        value
    } else {
        value.div(scale)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_error_function_meets_known_values() {
        for (x, expected) in [
            (0.5, 0.520_499_877_813_046_5),
            (1.0, 0.842_700_792_949_714_9),
            (2.0, 0.995_322_265_018_952_7),
            (3.0, 0.999_977_909_503_001_4),
            (-1.0, -0.842_700_792_949_714_9),
        ] {
            assert!((erf(x) - expected).abs() < 1e-14, "erf({x}) = {}", erf(x));
        }
        // The series below 2 and the continued fraction above meet: the slope at 2 is
        // 2 exp(-4) / sqrt(pi).
        let slope = std::f64::consts::FRAC_2_SQRT_PI * (-4.0_f64).exp();
        assert!((erf(2.0 - 1e-9) - (erf(2.0) - 1e-9 * slope)).abs() < 1e-14);
    }

    #[test]
    fn a_sum_is_held_to_the_rounding_of_its_terms() {
        let terms = exact(&[1.0, 1e-8, -1.0]);
        let total = sum(&terms);
        assert_eq!(total.value, 1e-8_f32 as f64);
        // An f32 sum in the order given loses the small term entirely.
        assert!(total.error >= 1e-8_f32 as f64);
        assert!(total.error < 1e-6);
    }

    #[test]
    fn a_quotient_by_a_number_that_may_be_zero_is_not_bounded() {
        let zero_or_not = Bound {
            value: 1e-3,
            error: 1e-3,
        };
        assert!(Bound::exact(1.0).div(zero_or_not).error.is_infinite());
        assert!(expected(&[Bound::exact(1.0).div(zero_or_not)]).is_none());
    }

    #[test]
    fn softmax_gives_hidden_places_exactly_nothing() {
        let shares = softmax(&exact(&[1.0, 2.0, 3.0]), |place| place < 2);
        assert_eq!(
            shares[2],
            Bound {
                value: 0.0,
                error: 0.0
            }
        );
        let total: f64 = shares.iter().map(|share| share.value).sum();
        assert!((total - 1.0).abs() < 1e-15);
        assert!(shares[0].error > 0.0 && shares[0].error < 1e-6);
    }

    #[test]
    fn shares_of_softmax_stay_within_their_bound_for_every_score_within_its_own() {
        // A share only grows with its own score and only falls with the others, so it is
        // farthest off where every score lies at one end of its bound.
        let mut generator = easylabs_api::Generator::new(3);
        for round in 0..200 {
            let count: usize = 2 + round % 5;
            let row: Vec<Bound> = (0..count)
                .map(|_| Bound {
                    value: f64::from(generator.uniform(-6.0, 6.0)),
                    error: f64::from(generator.uniform(0.0, 2.0)),
                })
                .collect();
            let shares = softmax(&row, |_| true);
            for corner in 0..1_u32 << count {
                let powers: Vec<f64> = row
                    .iter()
                    .enumerate()
                    .map(|(place, score)| match (corner >> place) & 1 {
                        1 => (score.value + score.error).exp(),
                        _ => (score.value - score.error).exp(),
                    })
                    .collect();
                let total: f64 = powers.iter().sum();
                for (power, share) in powers.iter().zip(&shares) {
                    let moved = (power / total - share.value).abs();
                    assert!(moved <= share.error, "{moved} beyond {share:?} of {row:?}");
                }
            }
        }
    }

    #[test]
    fn a_share_next_to_1_is_known_well_although_its_scores_are_not() {
        let loose = |value: f64| Bound { value, error: 0.1 };
        let shares = softmax(&[loose(50.0), loose(10.0)], |_| true);
        assert!((shares[0].value - 1.0).abs() < 1e-15);
        assert!(shares[0].error < 2e-6, "{shares:?}");
        assert!(shares[1].error < shares[1].value, "{shares:?}");
    }

    #[test]
    fn the_sigmoid_meets_known_values() {
        for (x, expected) in [
            (0.0, 0.5),
            (1.0, 0.731_058_578_630_004_9),
            (-1.0, 0.268_941_421_369_995_1),
            (-100.0, 3.720_075_976_020_836e-44),
        ] {
            let found = Bound::exact(x).sigmoid();
            let off = (found.value - expected).abs();
            assert!(off <= 1e-14 * expected, "sigmoid({x}) = {found:?}");
            assert!(found.error <= 3e-5 * expected + 2.0 * TINY, "{found:?}");
        }
    }

    #[test]
    fn the_rotation_turns_by_the_angles_of_its_definition() {
        // One head of four features, the base 100000: at position 1 the pair (0, 2) turns by
        // 1 and the pair (1, 3) by 100000^(-2/4) = 0.0031622776601683795.
        let lines = exact(&[0.5, -2.0, 3.25, 4.0, 1.0, 0.0, 0.0, 1.0]);
        let turned = rotated(&lines, 4, 4, 2, 100_000.0);
        for (found, given) in turned[..4].iter().zip(&lines) {
            assert_eq!(found.value, given.value, "position 0 turns by nothing");
        }
        let expected = [
            0.540_302_305_868_139_7,
            -0.003_162_272_389_708_25,
            0.841_470_984_807_896_5,
            0.999_995_000_004_166_7,
        ];
        for (found, expected) in turned[4..].iter().zip(expected) {
            assert!((found.value - expected).abs() < 1e-15, "{turned:?}");
            assert!(found.error < 1e-6, "{turned:?}");
        }
    }

    #[test]
    fn numbers_whose_bound_is_not_small_next_to_the_largest_are_not_judged() {
        let output = |error: f64| {
            let small = Bound { value: 1e-3, error };
            expected(&[Bound::exact(2.0), small])
        };
        assert!(output(2.0 * TELLING).is_some());
        assert!(output(2.1 * TELLING).is_none());
        // An output of zeros is judged: every bound is as small as `f32` can hold.
        let zero = Bound::exact(0.0).add(Bound::exact(0.0));
        assert!(expected(&[zero, zero]).is_some());
    }
}
