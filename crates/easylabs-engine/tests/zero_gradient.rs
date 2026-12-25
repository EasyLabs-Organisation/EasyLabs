//! A gradient of zero stays zero through every operation that works element by element,
//! whatever the elements hold.
//!
//! The derivative of such an operation multiplies the gradient by a factor: the other
//! operand of a product, the result of `exp`, the reciprocal of the input of `log`. Where
//! that factor is infinite or NaN, zero times it is NaN, and through every layer that mixes
//! positions a later position spoils the gradients of the earlier ones. So for every
//! operation and every pair of numbers from zero of both signs over subnormal and huge
//! numbers to infinities and NaN, the values are those computed without derivatives, in
//! every bit; a gradient of zero gives exactly zero; and a gradient of one gives the
//! derivative, worked out in `f64`, where the input and the result are finite: within
//! rounding where it is a finite `f32`, infinite or NaN where it lies beyond `f32` or does
//! not exist.
//!
//! The same holds for the two products of the derivative of a matrix product on the
//! processor: a term whose gradient is zero counts as zero, so a position whose gradient
//! is zero adds nothing to the gradient of a matrix that all positions share, whatever it
//! holds; with finite factors the gradient is the plain product, bit for bit.

mod common;

use common::tensor_ops::engine_ops;
use easylabs_api::{Binary, Ops, TensorHandle, Unary};

/// The numbers every operation meets.
const VALUES: [f32; 20] = [
    0.0,
    -0.0,
    1e-45,
    -1e-45,
    1e-39,
    -1e-39,
    1e-20,
    0.5,
    1.0,
    -1.0,
    88.0,
    89.0,
    -89.0,
    1e20,
    3e38,
    f32::MAX,
    -f32::MAX,
    f32::INFINITY,
    f32::NEG_INFINITY,
    f32::NAN,
];

/// Equal in every bit, every NaN equal to every NaN.
fn same(one: f32, other: f32) -> bool {
    one.to_bits() == other.to_bits() || (one.is_nan() && other.is_nan())
}

/// Requires `found`, the gradient for one of the weight 1, to be the derivative `exact`.
fn assert_derivative(found: f32, exact: f64, label: &str) {
    if exact.is_finite() && exact.abs() <= f64::from(f32::MAX) {
        let allowed = 1e-6 * exact.abs().max(1.0);
        assert!(
            (f64::from(found) - exact).abs() <= allowed,
            "{label}: {found}, exactly {exact}"
        );
    } else {
        // Beyond f32, or without a derivative: not finite, never a silent number.
        assert!(!found.is_finite(), "{label}: {found}, exactly {exact}");
    }
}

/// The weights of the outputs: 0 for the first half, 1 for the second.
fn weights(ops: &mut dyn Ops, count: usize) -> TensorHandle {
    let numbers: Vec<f32> = (0..2 * count)
        .map(|place| if place < count { 0.0 } else { 1.0 })
        .collect();
    ops.tensor_f32(&[2 * count], &numbers).unwrap()
}

/// The derivative of a function of one number at `x`, in `f64`, or `None` where this test
/// does not work it out.
fn unary_derivative(operation: Unary, x: f64) -> Option<f64> {
    Some(match operation {
        Unary::Neg => -1.0,
        Unary::Abs if x == 0.0 => 0.0,
        Unary::Abs => x.signum(),
        Unary::Exp => x.exp(),
        Unary::Log => 1.0 / x,
        Unary::Sqrt => 0.5 / x.sqrt(),
        Unary::Tanh => 1.0 - x.tanh() * x.tanh(),
        Unary::Sigmoid => {
            let s = 1.0 / (1.0 + (-x).exp());
            s * (1.0 - s)
        }
        Unary::Relu => match x > 0.0 {
            true => 1.0,
            false => 0.0,
        },
        // Its derivative is compared over the whole range in `extreme_values`.
        Unary::Gelu => return None,
    })
}

#[test]
fn a_gradient_of_zero_stays_zero_through_every_operation_of_one_operand() {
    let operations = [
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
    let count = VALUES.len();
    let doubled: Vec<f32> = VALUES.iter().chain(VALUES.iter()).copied().collect();
    let mut derived = 0;
    for operation in operations {
        let mut ops = engine_ops(0);
        let ops = ops.as_mut();
        let constant = ops.tensor_f32(&[2 * count], &doubled).unwrap();
        let expected = ops.unary(operation, constant).unwrap();
        let expected = ops.read(expected).unwrap();
        let x = ops.watch(constant).unwrap();
        let result = ops.unary(operation, x).unwrap();
        let weights = weights(ops, count);
        let weighted = ops.mul(result, weights).unwrap();
        let total = ops.sum(weighted).unwrap();
        let found = ops.read(result).unwrap();
        let gradient = ops.gradients(total, &[x]).unwrap()[0];
        let gradient = ops.read(gradient).unwrap();
        for (place, value) in doubled.iter().enumerate() {
            let label = format!("{operation:?} of {value}");
            assert!(
                same(found[place], expected[place]),
                "{label}: {} instead of {}",
                found[place],
                expected[place]
            );
            if place < count {
                assert_eq!(gradient[place], 0.0, "{label}, weight 0");
                continue;
            }
            if !value.is_finite() || !found[place].is_finite() {
                continue;
            }
            if let Some(exact) = unary_derivative(operation, f64::from(*value)) {
                assert_derivative(gradient[place], exact, &format!("{label}, weight 1"));
                derived += 1;
            }
        }
    }
    // The finite inputs with finite results of the eight operations worked out here.
    assert!(derived > 80, "{derived}");
}

/// The derivatives of a function of two numbers at `a` and `b`, in `f64`, or `None` where
/// this test does not work them out.
fn binary_derivatives(operation: Binary, a: f64, b: f64) -> Option<(f64, f64)> {
    match operation {
        Binary::Add => Some((1.0, 1.0)),
        Binary::Subtract => Some((1.0, -1.0)),
        Binary::Multiply => Some((b, a)),
        // Burn derives a quotient by its divisor through the square of the divisor, which
        // leaves the normal range of f32 below about 1e-19 and above about 2e19: that
        // derivative is only compared in between.
        Binary::Divide if (2e-19..=1.8e19).contains(&b.abs()) => Some((1.0 / b, -a / (b * b))),
        Binary::Divide => None,
        Binary::Minimum | Binary::Maximum if a == b => None,
        Binary::Minimum => Some(if a < b { (1.0, 0.0) } else { (0.0, 1.0) }),
        Binary::Maximum => Some(if a > b { (1.0, 0.0) } else { (0.0, 1.0) }),
    }
}

#[test]
fn a_gradient_of_zero_stays_zero_through_every_operation_of_two_operands() {
    let operations = [
        Binary::Add,
        Binary::Subtract,
        Binary::Multiply,
        Binary::Divide,
        Binary::Minimum,
        Binary::Maximum,
    ];
    let pairs: Vec<(f32, f32)> = VALUES
        .iter()
        .flat_map(|a| VALUES.iter().map(move |b| (*a, *b)))
        .collect();
    let count = pairs.len();
    let left: Vec<f32> = pairs
        .iter()
        .chain(pairs.iter())
        .map(|pair| pair.0)
        .collect();
    let right: Vec<f32> = pairs
        .iter()
        .chain(pairs.iter())
        .map(|pair| pair.1)
        .collect();
    let mut derived = 0;
    for operation in operations {
        let mut ops = engine_ops(0);
        let ops = ops.as_mut();
        let a = ops.tensor_f32(&[2 * count], &left).unwrap();
        let b = ops.tensor_f32(&[2 * count], &right).unwrap();
        let expected = ops.binary(operation, a, b).unwrap();
        let expected = ops.read(expected).unwrap();
        let (a, b) = (ops.watch(a).unwrap(), ops.watch(b).unwrap());
        let result = ops.binary(operation, a, b).unwrap();
        let weights = weights(ops, count);
        let weighted = ops.mul(result, weights).unwrap();
        let total = ops.sum(weighted).unwrap();
        let found = ops.read(result).unwrap();
        let gradients = ops.gradients(total, &[a, b]).unwrap();
        let (for_a, for_b) = (
            ops.read(gradients[0]).unwrap(),
            ops.read(gradients[1]).unwrap(),
        );
        for place in 0..2 * count {
            let (x, y) = (left[place], right[place]);
            let label = format!("{operation:?} of {x} and {y}");
            assert!(
                same(found[place], expected[place]),
                "{label}: {} instead of {}",
                found[place],
                expected[place]
            );
            if place < count {
                assert_eq!(for_a[place], 0.0, "{label}, weight 0, first");
                assert_eq!(for_b[place], 0.0, "{label}, weight 0, second");
                continue;
            }
            if !x.is_finite() || !y.is_finite() || !found[place].is_finite() {
                continue;
            }
            if let Some((da, db)) = binary_derivatives(operation, f64::from(x), f64::from(y)) {
                assert_derivative(for_a[place], da, &format!("{label}, weight 1, first"));
                assert_derivative(for_b[place], db, &format!("{label}, weight 1, second"));
                derived += 1;
            }
        }
    }
    assert!(derived > 1_000, "{derived}");
}

#[test]
fn a_quotient_by_a_tiny_divisor_has_an_infinite_derivative_not_a_silent_zero() {
    // 0 / 1e-45 is 0, but its derivative by the dividend is 1 / 1e-45, beyond f32; the
    // root of 0 is 0 with an infinite derivative; the logarithm of 1e-45 is about -103 with
    // a derivative beyond f32. With a gradient of one these stay infinite, with zero, zero.
    let mut ops = engine_ops(0);
    let ops = ops.as_mut();
    let start = ops.tensor_f32(&[2], &[0.0, 0.0]).unwrap();
    let a = ops.watch(start).unwrap();
    let divisor = ops.tensor_f32(&[2], &[1e-45, 1e-45]).unwrap();
    let quotient = ops.div(a, divisor).unwrap();
    let root = ops.sqrt(a).unwrap();
    let tiny = ops.tensor_f32(&[2], &[1e-45, 1e-45]).unwrap();
    let x = ops.watch(tiny).unwrap();
    let logarithm = ops.log(x).unwrap();
    let weights = ops.tensor_f32(&[2], &[0.0, 1.0]).unwrap();
    let mut parts = Vec::new();
    for result in [quotient, root, logarithm] {
        let weighted = ops.mul(result, weights).unwrap();
        parts.push(ops.sum(weighted).unwrap());
    }
    let sum = ops.add(parts[0], parts[1]).unwrap();
    let total = ops.add(sum, parts[2]).unwrap();
    let gradients = ops.gradients(total, &[a, x]).unwrap();
    let for_a = ops.read(gradients[0]).unwrap();
    let for_x = ops.read(gradients[1]).unwrap();
    assert_eq!(for_a[0], 0.0, "{for_a:?}");
    assert_eq!(for_a[1], f32::INFINITY, "{for_a:?}");
    assert_eq!(for_x[0], 0.0, "{for_x:?}");
    assert_eq!(for_x[1], f32::INFINITY, "{for_x:?}");
}

/// Factors a matrix product meets here: zeros of both signs, the smallest number, ordinary
/// and large numbers whose products with [`GRADIENTS`] stay inside `f32`, infinities and
/// NaN.
const FACTORS: [f32; 9] = [
    0.0,
    -0.0,
    1e-45,
    0.5,
    -1.5,
    1e30,
    f32::INFINITY,
    f32::NEG_INFINITY,
    f32::NAN,
];

/// Gradients that reach the result of a matrix product here.
const GRADIENTS: [f32; 7] = [0.0, -0.0, 1e-45, 1.0, -2.0, f32::INFINITY, f32::NAN];

/// The gradients of `left` and `right` for the loss `sum(product * weights)`: the gradient
/// that reaches the product is `weights`.
fn product_gradients(
    ops: &mut dyn Ops,
    left: (&[usize], &[f32]),
    right: (&[usize], &[f32]),
    weights: (&[usize], &[f32]),
) -> (Vec<f32>, Vec<f32>) {
    let one = ops.tensor_f32(left.0, left.1).unwrap();
    let other = ops.tensor_f32(right.0, right.1).unwrap();
    let (one, other) = (ops.watch(one).unwrap(), ops.watch(other).unwrap());
    let product = ops.matmul(one, other).unwrap();
    let weights = ops.tensor_f32(weights.0, weights.1).unwrap();
    let weighted = ops.mul(product, weights).unwrap();
    let total = ops.sum(weighted).unwrap();
    let gradients = ops.gradients(total, &[one, other]).unwrap();
    (
        ops.read(gradients[0]).unwrap(),
        ops.read(gradients[1]).unwrap(),
    )
}

/// Requires `found` to be the sum of the terms `factor * gradient`, where a term whose
/// gradient is zero counts as zero, whatever the factor holds: within rounding where the
/// sum is finite, the same infinity where it is infinite, NaN where it is NaN.
fn assert_rule_sum(found: f32, terms: [(f32, f32); 2], label: &str) {
    let counted: Vec<f64> = terms
        .iter()
        .filter(|(_, gradient)| *gradient != 0.0)
        .map(|(factor, gradient)| f64::from(*factor) * f64::from(*gradient))
        .collect();
    let exact: f64 = counted.iter().sum();
    if exact.is_nan() {
        assert!(found.is_nan(), "{label}: {found}, exactly NaN");
    } else if exact.is_infinite() {
        assert_eq!(f64::from(found), exact, "{label}");
    } else {
        let size: f64 = counted.iter().map(|term| term.abs()).sum();
        let allowed = 1e-6 * size + 2e-45;
        assert!(
            (f64::from(found) - exact).abs() <= allowed,
            "{label}: {found}, exactly {exact}"
        );
    }
}

#[test]
fn a_gradient_of_zero_stays_zero_through_a_matrix_product() {
    // Every pair of terms, for the gradient of either side: [a, b] times [1] gives a column
    // whose gradient [g, h] sends a g + b h to the right side; [1] times [a, b] gives a row
    // whose gradient [g, h] sends g a + h b to the left side.
    let mut cases = Vec::new();
    for a in FACTORS {
        for b in FACTORS {
            for g in GRADIENTS {
                for h in GRADIENTS {
                    cases.push((a, b, g, h));
                }
            }
        }
    }
    let count = cases.len();
    let factors: Vec<f32> = cases.iter().flat_map(|c| [c.0, c.1]).collect();
    let gradients: Vec<f32> = cases.iter().flat_map(|c| [c.2, c.3]).collect();
    let ones = vec![1.0; count];
    let mut ops = engine_ops(0);
    let ops = ops.as_mut();
    let (_, for_right) = product_gradients(
        ops,
        (&[count, 2, 1], &factors),
        (&[count, 1, 1], &ones),
        (&[count, 2, 1], &gradients),
    );
    let (for_left, _) = product_gradients(
        ops,
        (&[count, 1, 1], &ones),
        (&[count, 1, 2], &factors),
        (&[count, 1, 2], &gradients),
    );
    for (place, &(a, b, g, h)) in cases.iter().enumerate() {
        let terms = [(a, g), (b, h)];
        let label = format!("factors {a} and {b}, gradients {g} and {h}");
        assert_rule_sum(for_right[place], terms, &format!("{label}, right side"));
        assert_rule_sum(for_left[place], terms, &format!("{label}, left side"));
    }
}

#[test]
fn a_position_whose_gradient_is_zero_adds_nothing_to_a_shared_matrix() {
    // 700 positions, more than one part of a long sum; the last 100 get a gradient of zero.
    const POSITIONS: usize = 700;
    const LATER: usize = 600;
    let (features, outputs) = (3, 4);
    let ramp = |count: usize, step: f32| -> Vec<f32> {
        (0..count)
            .map(|place| ((place * 7 % 23) as f32 - 11.0) * step)
            .collect()
    };
    let inputs = ramp(POSITIONS * features, 0.37);
    let matrix = ramp(features * outputs, 0.11);
    let mut weights = ramp(POSITIONS * outputs, 0.05);
    weights[LATER * outputs..].fill(0.0);
    let gradient_of = |ops: &mut dyn Ops, inputs: &[f32]| {
        product_gradients(
            ops,
            (&[POSITIONS, features], inputs),
            (&[features, outputs], &matrix),
            (&[POSITIONS, outputs], &weights),
        )
    };
    let mut ops = engine_ops(0);
    let ops = ops.as_mut();
    let (base_input, base_matrix) = gradient_of(ops, &inputs);

    // With finite factors the gradient of the matrix is the plain product, bit for bit.
    let turned = ops.tensor_f32(&[POSITIONS, features], &inputs).unwrap();
    let turned = ops.transpose(turned, 0, 1).unwrap();
    let reached = ops.tensor_f32(&[POSITIONS, outputs], &weights).unwrap();
    let plain = ops.matmul(turned, reached).unwrap();
    let plain = ops.read(plain).unwrap();
    assert_eq!(
        common::bits(&base_matrix),
        common::bits(&plain),
        "the gradient of the matrix is not the plain product"
    );

    for later in [3e38, f32::MAX, f32::INFINITY, f32::NEG_INFINITY, f32::NAN] {
        let mut filled = inputs.clone();
        filled[LATER * features..].fill(later);
        let (for_input, for_matrix) = gradient_of(ops, &filled);
        let same = |one: &[f32], other: &[f32]| {
            one.iter()
                .zip(other)
                .all(|(x, y)| x.to_bits() == y.to_bits() || (*x == 0.0 && *y == 0.0))
        };
        assert!(
            same(&for_matrix, &base_matrix),
            "later {later}: {for_matrix:?} instead of {base_matrix:?}"
        );
        assert!(
            same(&for_input, &base_input),
            "later {later}: the gradient of the input changed"
        );
    }

    // The same for the left side: a column of the right side whose gradient is zero.
    let shared = ramp(features * POSITIONS, 0.29);
    let rows = 5;
    let left = ramp(rows * features, 0.13);
    let mut reaching = ramp(rows * POSITIONS, 0.07);
    for row in 0..rows {
        reaching[row * POSITIONS + LATER..(row + 1) * POSITIONS].fill(0.0);
    }
    let gradient_of = |ops: &mut dyn Ops, shared: &[f32]| {
        product_gradients(
            ops,
            (&[rows, features], &left),
            (&[features, POSITIONS], shared),
            (&[rows, POSITIONS], &reaching),
        )
        .0
    };
    let base = gradient_of(ops, &shared);
    for later in [3e38, f32::MAX, f32::INFINITY, f32::NEG_INFINITY, f32::NAN] {
        let mut filled = shared.clone();
        for feature in 0..features {
            filled[feature * POSITIONS + LATER..(feature + 1) * POSITIONS].fill(later);
        }
        let found = gradient_of(ops, &filled);
        assert!(
            found
                .iter()
                .zip(&base)
                .all(|(x, y)| x.to_bits() == y.to_bits() || (*x == 0.0 && *y == 0.0)),
            "later {later}: {found:?} instead of {base:?}"
        );
    }
}
