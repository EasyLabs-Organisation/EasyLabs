//! The gradient of every operation that works element by element is the exact derivative
//! times the gradient that reaches it, rounded once to `f32`:
//!
//! - a gradient of zero gives zero, whatever the element holds, so an unused path never
//!   spoils a used one;
//! - where the exact value lies beyond the largest `f32` it is infinite, with its sign;
//! - at an infinite input it is the limit of the derivative;
//! - where the derivative is infinite (the logarithm and the root at zero, a quotient by
//!   zero) it is infinite, and where none exists (a NaN in, the logarithm or the root of a
//!   negative number, the divisor of 0/0 and of inf/inf, relu of NaN) it is NaN;
//! - relu passes the gradient to positive inputs only, abs has the slope 0 at 0;
//! - neg, add, sub, min and max pass the gradient on as Burn does: min and max whole to
//!   the operand they return, the left one on a tie or a NaN.
//!
//! Every operation meets every number of a set from zero of both signs over subnormal and
//! huge numbers to infinities and NaN, under every gradient of a second set, element by
//! element and with broadcasting. Each component is compared with the derivative this file
//! works out in `f64` on its own, within a bound relative to that component.

mod common;

use common::tensor_ops::engine_ops;
use easylabs_api::{Binary, Ops, TensorHandle, Unary};

/// The numbers every operation meets.
const VALUES: [f32; 25] = [
    0.0,
    -0.0,
    1e-45,
    -1e-45,
    1e-39,
    -1e-39,
    1e-30,
    1e-20,
    0.5,
    1.0,
    -1.0,
    -11.0,
    10.0,
    88.0,
    89.0,
    -89.0,
    -90.0,
    1e20,
    1e30,
    3e38,
    f32::MAX,
    -f32::MAX,
    f32::INFINITY,
    f32::NEG_INFINITY,
    f32::NAN,
];

/// The gradients that reach the operations.
const GRADIENTS: [f32; 7] = [0.0, 1.0, 0.5, -3.0, 1e-30, 1e30, -1e-45];

/// The bound on the error of a component, relative to its exact value: two units in the
/// last place of an `f32`.
const CLOSE: f64 = 2.5e-7;

/// The bound for GELU, whose derivative is put together from the normal distribution and its
/// density, each with an error of its own.
const GELU_CLOSE: f64 = 1e-6;

/// The smallest positive `f32`: the error a subnormal result may have on top.
const SMALLEST: f64 = 1.401_298_464_324_817e-45;

const UNARY: [Unary; 9] = [
    Unary::Neg,
    Unary::Abs,
    Unary::Exp,
    Unary::Log,
    Unary::Sqrt,
    Unary::Tanh,
    Unary::Sigmoid,
    Unary::Relu,
    Unary::Gelu,
];

const BINARY: [Binary; 6] = [
    Binary::Add,
    Binary::Subtract,
    Binary::Multiply,
    Binary::Divide,
    Binary::Minimum,
    Binary::Maximum,
];

// ---------------------------------------------------------------------------------------
// The derivatives, in f64
// ---------------------------------------------------------------------------------------

/// The share of the standard normal distribution above `z`, for `z` of at least 0.
fn upper_tail(z: f64) -> f64 {
    if z >= 3.0 {
        // The continued fraction of the ratio of the tail to the density.
        let mut fraction = z;
        for k in (1..=200).rev() {
            fraction = z + f64::from(k) / fraction;
        }
        density(z) / fraction
    } else {
        // 1 - erf(t), with the series of erf that has no cancellation.
        let t = z / std::f64::consts::SQRT_2;
        let (mut term, mut sum) = (t, t);
        for n in 1..200 {
            term *= 2.0 * t * t / f64::from(2 * n + 1);
            sum += term;
        }
        let erf = 2.0 / std::f64::consts::PI.sqrt() * (-t * t).exp() * sum;
        0.5 * (1.0 - erf)
    }
}

/// The density of the standard normal distribution.
fn density(x: f64) -> f64 {
    (-0.5 * x * x).exp() / (2.0 * std::f64::consts::PI).sqrt()
}

/// The derivative of `x Φ(x)`: `Φ(x) + x φ(x)`.
fn gelu_slope(x: f64) -> f64 {
    if x.is_nan() {
        return f64::NAN;
    }
    if x.is_infinite() {
        return if x > 0.0 { 1.0 } else { 0.0 };
    }
    let below = if x < 0.0 {
        upper_tail(-x)
    } else {
        1.0 - upper_tail(x)
    };
    below + x * density(x)
}

/// The gradient a function of one number passes back at `x` for the gradient `g`.
fn unary_exact(operation: Unary, x: f64, g: f64) -> f64 {
    if g == 0.0 {
        return 0.0;
    }
    let slope = match operation {
        Unary::Neg => -1.0,
        // Positive inputs only; NaN has no sign.
        Unary::Relu if x.is_nan() => f64::NAN,
        Unary::Relu => f64::from(u8::from(x > 0.0)),
        Unary::Abs if x == 0.0 => 0.0,
        Unary::Abs if x.is_nan() => f64::NAN,
        Unary::Abs => x.signum(),
        Unary::Exp => x.exp(),
        Unary::Log | Unary::Sqrt if x.is_nan() || x < 0.0 => f64::NAN,
        Unary::Log => 1.0 / x.abs(),
        Unary::Sqrt => 0.5 / x.abs().sqrt(),
        Unary::Tanh => {
            let c = x.cosh();
            1.0 / (c * c)
        }
        Unary::Sigmoid => {
            let c = (x / 2.0).cosh();
            0.25 / (c * c)
        }
        Unary::Gelu => gelu_slope(x),
    };
    g * slope
}

/// The gradients a function of two numbers passes back at `a` and `b` for `g`.
fn binary_exact(operation: Binary, a: f64, b: f64, g: f64) -> (f64, f64) {
    if g == 0.0 {
        return (0.0, 0.0);
    }
    match operation {
        Binary::Add => (g, g),
        Binary::Subtract => (g, -g),
        Binary::Multiply => (g * b, g * a),
        // `-g a / b^2`, divided twice so that no square is formed.
        Binary::Divide => (g / b, -((g * a) / b) / b),
        // The right one only where it is strictly smaller or larger.
        Binary::Minimum if b < a => (0.0, g),
        Binary::Maximum if a < b => (0.0, g),
        Binary::Minimum | Binary::Maximum => (g, 0.0),
    }
}

// ---------------------------------------------------------------------------------------
// Comparing
// ---------------------------------------------------------------------------------------

/// Requires `found` to be `exact` rounded to `f32`: within `close` of it relative to its
/// size and one subnormal unit, infinite with its sign beyond the largest `f32`, zero
/// where it is zero and NaN where it is NaN.
fn assert_component(found: f32, exact: f64, close: f64, label: &str) {
    let largest = f64::from(f32::MAX);
    let what = || format!("{label}: {found}, exactly {exact}");
    if exact.is_nan() {
        assert!(found.is_nan(), "{}", what());
    } else if exact == 0.0 {
        assert_eq!(found, 0.0, "{}", what());
    } else if exact.abs() > largest * (1.0 + close) {
        let infinity = if exact > 0.0 {
            f32::INFINITY
        } else {
            f32::NEG_INFINITY
        };
        assert_eq!(found, infinity, "{}", what());
    } else if found.is_infinite() {
        // Only right at the largest f32.
        assert!(
            exact.abs() > largest * (1.0 - close) && (found > 0.0) == (exact > 0.0),
            "{}",
            what()
        );
    } else {
        let error = (f64::from(found) - exact).abs();
        assert!(error <= close * exact.abs() + SMALLEST, "{}", what());
    }
}

/// Requires `found` to be the sum of the `f32` gradients `terms` (each the exact one,
/// rounded), added in any order: within a bound relative to the sum of their sizes, which
/// is the relative bound of the sum where all have one sign.
fn assert_sum(found: f32, terms: &[f32], label: &str) {
    let largest = f64::from(f32::MAX);
    let wide: Vec<f64> = terms.iter().map(|term| f64::from(*term)).collect();
    let exact: f64 = wide.iter().sum();
    let what = || format!("{label}: {found}, exactly {exact}, terms {terms:?}");
    let finite = wide.iter().filter(|term| term.is_finite());
    let (rising, falling): (f64, f64) = finite.fold((0.0, 0.0), |(up, down), term| {
        if *term > 0.0 {
            (up + term, down)
        } else {
            (up, down + term)
        }
    });
    let size = rising - falling;
    let bound = terms.len() as f64 * 2f64.powi(-24) * size + SMALLEST;
    if exact.is_nan() {
        assert!(found.is_nan(), "{}", what());
    } else if exact.is_infinite() {
        // Finite terms of the other sign may pass the largest f32 first: then NaN.
        let other_side = if exact > 0.0 { -falling } else { rising };
        assert!(
            found == exact as f32 || (found.is_nan() && other_side + bound >= largest),
            "{}",
            what()
        );
    } else if found.is_infinite() {
        // A partial sum of one sign may pass the largest f32 on the way.
        assert!(rising.max(-falling) + bound >= largest, "{}", what());
    } else if found.is_nan() {
        // Both signs past the largest f32 on the way.
        assert!(
            rising + bound >= largest && -falling + bound >= largest,
            "{}",
            what()
        );
    } else {
        assert!(
            (f64::from(found) - exact).abs() <= bound + CLOSE * exact.abs(),
            "{}",
            what()
        );
    }
}

/// `exact` rounded to `f32`, as an operation that follows the rule gives it.
fn rounded(exact: f64) -> f32 {
    exact as f32
}

/// Equal in every bit, every NaN equal to every NaN.
fn same(one: f32, other: f32) -> bool {
    one.to_bits() == other.to_bits() || (one.is_nan() && other.is_nan())
}

/// The sum of `result` times `weights`, a loss whose gradient with respect to `result` is
/// `weights`.
fn weighted_sum(ops: &mut dyn Ops, result: TensorHandle, weights: TensorHandle) -> TensorHandle {
    let weighted = ops.mul(result, weights).unwrap();
    ops.sum(weighted).unwrap()
}

// ---------------------------------------------------------------------------------------
// The operations
// ---------------------------------------------------------------------------------------

#[test]
fn every_operation_of_one_operand_passes_back_the_exact_gradient() {
    let pairs: Vec<(f32, f32)> = VALUES
        .iter()
        .flat_map(|x| GRADIENTS.iter().map(move |g| (*x, *g)))
        .collect();
    let inputs: Vec<f32> = pairs.iter().map(|pair| pair.0).collect();
    let gradients: Vec<f32> = pairs.iter().map(|pair| pair.1).collect();
    let mut compared = 0;
    for operation in UNARY {
        let mut ops = engine_ops(0);
        let ops = ops.as_mut();
        let start = ops.tensor_f32(&[inputs.len()], &inputs).unwrap();
        let plain = ops.unary(operation, start).unwrap();
        let plain = ops.read(plain).unwrap();
        let x = ops.watch(start).unwrap();
        let result = ops.unary(operation, x).unwrap();
        let values = ops.read(result).unwrap();
        let weights = ops.tensor_f32(&[gradients.len()], &gradients).unwrap();
        let total = weighted_sum(ops, result, weights);
        let found = ops.gradients(total, &[x]).unwrap()[0];
        let found = ops.read(found).unwrap();
        let close = match operation {
            Unary::Gelu => GELU_CLOSE,
            _ => CLOSE,
        };
        for (place, (x, g)) in pairs.iter().enumerate() {
            let label = format!("{operation:?} at {x} with gradient {g}");
            // Recording changes no value.
            assert!(same(values[place], plain[place]), "{label}: value");
            let exact = unary_exact(operation, f64::from(*x), f64::from(*g));
            assert_component(found[place], exact, close, &label);
            compared += 1;
        }
    }
    assert_eq!(compared, UNARY.len() * VALUES.len() * GRADIENTS.len());
}

#[test]
fn every_operation_of_two_operands_passes_back_the_exact_gradients() {
    let mut triples = Vec::new();
    for a in VALUES {
        for b in VALUES {
            for g in GRADIENTS {
                triples.push((a, b, g));
            }
        }
    }
    let count = triples.len();
    let left: Vec<f32> = triples.iter().map(|triple| triple.0).collect();
    let right: Vec<f32> = triples.iter().map(|triple| triple.1).collect();
    let gradients: Vec<f32> = triples.iter().map(|triple| triple.2).collect();
    for operation in BINARY {
        let mut ops = engine_ops(0);
        let ops = ops.as_mut();
        let a = ops.tensor_f32(&[count], &left).unwrap();
        let b = ops.tensor_f32(&[count], &right).unwrap();
        let plain = ops.binary(operation, a, b).unwrap();
        let plain = ops.read(plain).unwrap();
        let (a, b) = (ops.watch(a).unwrap(), ops.watch(b).unwrap());
        let result = ops.binary(operation, a, b).unwrap();
        let values = ops.read(result).unwrap();
        let weights = ops.tensor_f32(&[count], &gradients).unwrap();
        let total = weighted_sum(ops, result, weights);
        let found = ops.gradients(total, &[a, b]).unwrap();
        let (for_a, for_b) = (ops.read(found[0]).unwrap(), ops.read(found[1]).unwrap());
        for (place, (x, y, g)) in triples.iter().enumerate() {
            let label = format!("{operation:?} of {x} and {y} with gradient {g}");
            assert!(same(values[place], plain[place]), "{label}: value");
            let (da, db) = binary_exact(operation, f64::from(*x), f64::from(*y), f64::from(*g));
            assert_component(for_a[place], da, CLOSE, &format!("{label}, first"));
            assert_component(for_b[place], db, CLOSE, &format!("{label}, second"));
        }
    }
}

#[test]
fn with_broadcasting_every_operand_gets_the_sum_of_its_exact_gradients() {
    // `a` of shape [n, 1] against `b` of shape [1, n]: every number meets every other, and
    // each gets the sum of the gradients of its row or column, each with its own weight.
    let n = VALUES.len();
    let weights: Vec<f32> = (0..n * n)
        .map(|place| GRADIENTS[(place / n + 3 * (place % n)) % GRADIENTS.len()])
        .collect();
    let mut sums = 0;
    for operation in BINARY {
        let mut ops = engine_ops(0);
        let ops = ops.as_mut();
        let a = ops.tensor_f32(&[n, 1], &VALUES).unwrap();
        let b = ops.tensor_f32(&[1, n], &VALUES).unwrap();
        let plain = ops.binary(operation, a, b).unwrap();
        let plain = ops.read(plain).unwrap();
        let (a, b) = (ops.watch(a).unwrap(), ops.watch(b).unwrap());
        let result = ops.binary(operation, a, b).unwrap();
        assert_eq!(ops.shape(result).unwrap(), vec![n, n]);
        let values = ops.read(result).unwrap();
        let factors = ops.tensor_f32(&[n, n], &weights).unwrap();
        let total = weighted_sum(ops, result, factors);
        let found = ops.gradients(total, &[a, b]).unwrap();
        let (for_a, for_b) = (ops.read(found[0]).unwrap(), ops.read(found[1]).unwrap());
        // The gradient of every element, rounded to f32 as the rule gives it.
        let mut of_a = vec![vec![0.0f32; n]; n];
        let mut of_b = vec![vec![0.0f32; n]; n];
        for row in 0..n {
            for column in 0..n {
                let place = row * n + column;
                let (x, y) = (VALUES[row], VALUES[column]);
                let label = format!("{operation:?} of {x} and {y}");
                assert!(same(values[place], plain[place]), "{label}: value");
                let g = f64::from(weights[place]);
                let (da, db) = binary_exact(operation, f64::from(x), f64::from(y), g);
                of_a[row][column] = rounded(da);
                of_b[column][row] = rounded(db);
            }
        }
        for (place, value) in VALUES.iter().enumerate() {
            let label = format!("{operation:?}, the first operand {value}");
            assert_sum(for_a[place], &of_a[place], &label);
            let label = format!("{operation:?}, the second operand {value}");
            assert_sum(for_b[place], &of_b[place], &label);
            sums += 2;
        }
    }
    assert_eq!(sums, 2 * BINARY.len() * VALUES.len());
}

// ---------------------------------------------------------------------------------------
// Expressions whose gradients are worked out by hand
// ---------------------------------------------------------------------------------------

/// The value of `function` at `x` and its gradient with respect to `x`, for the gradient
/// `g` of the value.
fn derive_at(
    x: f32,
    g: f32,
    function: impl FnOnce(&mut dyn Ops, TensorHandle) -> TensorHandle,
) -> (f32, f32) {
    let mut ops = engine_ops(0);
    let ops = ops.as_mut();
    let start = ops.tensor_f32(&[1], &[x]).unwrap();
    let x = ops.watch(start).unwrap();
    let result = function(ops, x);
    let value = ops.read(result).unwrap()[0];
    let weight = ops.tensor_f32(&[1], &[g]).unwrap();
    let total = weighted_sum(ops, result, weight);
    let gradient = ops.gradients(total, &[x]).unwrap()[0];
    (value, ops.read(gradient).unwrap()[0])
}

/// The gradients of `a / b` with respect to both, for the gradient 1.
fn quotient_gradients(a: f32, b: f32) -> (f32, f32, f32) {
    let mut ops = engine_ops(0);
    let ops = ops.as_mut();
    let left = ops.tensor_f32(&[1], &[a]).unwrap();
    let right = ops.tensor_f32(&[1], &[b]).unwrap();
    let (left, right) = (ops.watch(left).unwrap(), ops.watch(right).unwrap());
    let quotient = ops.div(left, right).unwrap();
    let value = ops.read(quotient).unwrap()[0];
    let total = ops.sum(quotient).unwrap();
    let gradients = ops.gradients(total, &[left, right]).unwrap();
    (
        value,
        ops.read(gradients[0]).unwrap()[0],
        ops.read(gradients[1]).unwrap()[0],
    )
}

#[test]
fn finite_expressions_have_the_gradients_the_rule_gives() {
    let close = |found: f32, exact: f64, label: &str| assert_component(found, exact, CLOSE, label);

    // `c log(x)` at c = x = 1e-39: the logarithm passes back c / x = 1, not the reciprocal
    // of x alone, which lies beyond f32.
    let (_, gradient) = derive_at(1e-39, 1.0, |ops, x| {
        let c = ops.tensor_f32(&[1], &[1e-39]).unwrap();
        let logarithm = ops.log(x).unwrap();
        ops.mul(c, logarithm).unwrap()
    });
    close(gradient, 1.0, "c log(x)");

    // `exp(log(x))` at 1e-39: the exponential passes back e^log(x), a subnormal number
    // computed in f64, and the logarithm divides it by x. The logarithm of x is rounded
    // to f32 on the way, by up to 3.8e-6 of 1: the gradient is 1 within that.
    let (value, gradient) = derive_at(1e-39, 1.0, |ops, x| {
        let logarithm = ops.log(x).unwrap();
        ops.exp(logarithm).unwrap()
    });
    assert!((f64::from(value) / 1e-39 - 1.0).abs() < 1e-5, "{value}");
    assert!(
        (f64::from(gradient) - 1.0).abs() < 1e-5,
        "exp(log(x)): {gradient}"
    );

    // `exp(x)` at 89 lies beyond f32; its gradient for 0.5 does not: 0.5 e^89.
    let (value, gradient) = derive_at(89.0, 0.5, |ops, x| ops.exp(x).unwrap());
    assert_eq!(value, f32::INFINITY);
    close(gradient, 0.5 * 89f64.exp(), "exp(89), gradient 0.5");
    let (_, gradient) = derive_at(89.0, 1.0, |ops, x| ops.exp(x).unwrap());
    assert_eq!(gradient, f32::INFINITY, "exp(89), gradient 1");

    // A quotient by its divisor: -a / b^2 without forming the square.
    let (value, for_a, for_b) = quotient_gradients(1e-30, 1e-30);
    assert_eq!(value, 1.0);
    close(for_a, 1e30, "a / b at 1e-30, by a");
    close(for_b, -1e30, "a / b at 1e-30, by b");
    let (_, _, for_b) = quotient_gradients(0.0, 1e-30);
    assert_eq!(for_b, 0.0, "0 / 1e-30, by b");
    let (_, for_a, for_b) = quotient_gradients(1e30, 1e30);
    close(for_a, 1e-30, "a / b at 1e30, by a");
    close(for_b, -1e-30, "a / b at 1e30, by b");
    // By zero the slope is infinite; for the divisor of 0/0 and inf/inf there is none.
    let (_, for_a, for_b) = quotient_gradients(2.0, 0.0);
    assert_eq!((for_a, for_b), (f32::INFINITY, f32::NEG_INFINITY));
    let (_, _, for_b) = quotient_gradients(0.0, 0.0);
    assert!(for_b.is_nan(), "0 / 0, by b: {for_b}");
    let (_, _, for_b) = quotient_gradients(f32::INFINITY, f32::INFINITY);
    assert!(for_b.is_nan(), "inf / inf, by b: {for_b}");

    // The logarithm of -1 has no derivative: NaN, never a number.
    let (value, gradient) = derive_at(-1.0, 1.0, |ops, x| ops.log(x).unwrap());
    assert!(
        value.is_nan() && gradient.is_nan(),
        "log(-1): {value}, {gradient}"
    );
    // The root of 0 has an infinite slope, which a gradient of 0 does not reach.
    let (_, gradient) = derive_at(0.0, 1.0, |ops, x| ops.sqrt(x).unwrap());
    assert_eq!(gradient, f32::INFINITY);
    let (_, gradient) = derive_at(0.0, 0.0, |ops, x| ops.sqrt(x).unwrap());
    assert_eq!(gradient, 0.0);
    // abs has the slope 0 at 0.
    let (_, gradient) = derive_at(0.0, 1.0, |ops, x| ops.abs(x).unwrap());
    assert_eq!(gradient, 0.0);
}

#[test]
fn an_expression_whose_intermediate_derivative_lies_beyond_f32_gets_an_infinite_gradient() {
    // `log(exp(x))` at -90: exp gives e^-90, about 8.2e-40, and the logarithm passes back
    // its reciprocal, about 1.2e39, which no f32 holds. The derivative of the whole is 1,
    // but every gradient on the way is an f32: it becomes infinite, and stays so, never
    // a finite number that is wrong.
    let (value, gradient) = derive_at(-90.0, 1.0, |ops, x| {
        let raised = ops.exp(x).unwrap();
        ops.log(raised).unwrap()
    });
    assert!((value + 90.0).abs() < 1e-3, "{value}");
    assert_eq!(gradient, f32::INFINITY);

    // `min(log(exp(x)), 100)` at 90: exp(90) passes the largest f32, so the logarithm is
    // infinite and the minimum takes 100, a constant. The function as computed in f32 is
    // that constant there, and its gradient is 0.
    let (value, gradient) = derive_at(90.0, 1.0, |ops, x| {
        let raised = ops.exp(x).unwrap();
        let logarithm = ops.log(raised).unwrap();
        let limit = ops.tensor_f32(&[1], &[100.0]).unwrap();
        ops.minimum(logarithm, limit).unwrap()
    });
    assert_eq!((value, gradient), (100.0, 0.0));
}
