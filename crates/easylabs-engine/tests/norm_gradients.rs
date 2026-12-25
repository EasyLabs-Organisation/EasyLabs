//! The derivatives of the layer norm and the root mean square norm are right in every
//! component, not only as a whole.
//!
//! For a line `x` with the weights `u` of its outputs, `c` the line minus its mean (the line
//! itself for the root mean square norm), `u'` the weights minus their mean (the weights
//! themselves) and `s` the root of the mean of `c^2` plus epsilon, component `i` of the
//! gradient is
//!
//! ```text
//! (epsilon u'_i + mean over j of c_j (u'_i c_j - u'_j c_i)) / s^3.
//! ```
//!
//! Where `u'` is parallel to `c` the bracket holds only `epsilon u'_i`: a small part that a
//! difference of two large sums loses. So each component is compared with this formula in
//! `f64`, within a bound relative to the component plus one relative to the sizes of the
//! terms of its own bracket, never to the size of the derivative as a whole.

mod common;

use common::tensor_ops::engine_ops;

/// The bound relative to the component: two units in the last place of an `f32`.
const CLOSE: f64 = 2.5e-7;

/// The bound relative to the sizes of the terms of the bracket of a component: what the
/// rounding of the terms in `f64` may leave there, a few hundred units in the last place.
const TERMS: f64 = 1e-13;

/// The smallest positive `f32`.
const SMALLEST: f64 = 1.401_298_464_324_817e-45;

/// The widths of the lines.
const WIDTHS: [usize; 7] = [1, 2, 3, 4, 5, 8, 17];

/// The values of epsilon.
const EPSILONS: [f32; 6] = [1e-45, 1e-30, 1e-12, 1e-5, 1.0, 1e20];

/// The weight of output `i` of a line.
fn weight(i: usize) -> f32 {
    ((37 * i + 13) % 17) as f32 / 8.0 - 1.0
}

/// The lines of `width` numbers of size `size`: constant; a unit or two in the last place
/// apart; both signs, growing; one number and zeros; from `-size` to `size` evenly.
fn lines(size: f32, width: usize) -> [Vec<f32>; 5] {
    let near = |steps: usize| (0..steps).fold(size, |value, _| value.next_up());
    [
        vec![size; width],
        (0..width).map(|j| near(j % 3)).collect(),
        (0..width)
            .map(|j| {
                let value = size * (1.0 + j as f32 / width as f32);
                if j % 2 == 0 { value } else { -value }
            })
            .collect(),
        (0..width)
            .map(|j| if j == 0 { size } else { 0.0 })
            .collect(),
        (0..width)
            .map(|j| match width {
                1 => size,
                _ => size * (2.0 * j as f32 / (width - 1) as f32 - 1.0),
            })
            .collect(),
    ]
}

/// The sizes of the lines: every power of ten from 1e-40 to 1e37.
fn sizes() -> Vec<f32> {
    (-40..=37)
        .map(|exponent| format!("1e{exponent}").parse::<f32>().unwrap())
        .collect()
}

/// A line as the reference computes with it.
struct Exact {
    /// The values, `x / s` per component.
    values: Vec<f64>,
    /// The gradient per component.
    gradient: Vec<f64>,
    /// The sizes of the terms of the bracket of each component, divided by `s^3`.
    terms: Vec<f64>,
    /// The size of the line divided by `s`: what the rounding of its mean may move a value.
    reach: f64,
}

/// The mean of `values`, shifted by the smallest of them first, so that numbers close
/// together lose no digit.
fn centred(values: &[f64]) -> Vec<f64> {
    let low = values.iter().copied().fold(f64::INFINITY, f64::min);
    let shifted: Vec<f64> = values.iter().map(|value| value - low).collect();
    let mean = shifted.iter().sum::<f64>() / values.len() as f64;
    shifted.iter().map(|value| value - mean).collect()
}

/// The norm of `line` with the output weights `weights`, in `f64`.
fn exact(line: &[f32], weights: &[f32], epsilon: f32, layer: bool) -> Exact {
    let n = line.len() as f64;
    let x: Vec<f64> = line.iter().map(|value| f64::from(*value)).collect();
    let u: Vec<f64> = weights.iter().map(|value| f64::from(*value)).collect();
    let (c, u) = match layer {
        true => (centred(&x), centred(&u)),
        false => (x.clone(), u),
    };
    let epsilon = f64::from(epsilon);
    let s = (c.iter().map(|value| value * value).sum::<f64>() / n + epsilon).sqrt();
    let cube = s * s * s;
    let mut gradient = Vec::new();
    let mut terms = Vec::new();
    for i in 0..c.len() {
        let (mut bracket, mut size) = (epsilon * u[i], (epsilon * u[i]).abs());
        for j in 0..c.len() {
            bracket += c[j] * (u[i] * c[j] - u[j] * c[i]) / n;
            size += c[j].abs() * ((u[i] * c[j]).abs() + (u[j] * c[i]).abs()) / n;
        }
        gradient.push(bracket / cube);
        terms.push(size / cube);
    }
    let largest = x.iter().fold(0.0f64, |most, value| most.max(value.abs()));
    Exact {
        values: c.iter().map(|value| value / s).collect(),
        gradient,
        terms,
        reach: largest / s,
    }
}

/// The values and the gradient of the sum of the outputs times their weights, for every
/// line of `lines` (each `width` long) at once, with gain 1 and bias 0. The weights are
/// those of [`weight`], or, if `parallel`, the line itself.
fn engine(
    lines: &[Vec<f32>],
    width: usize,
    epsilon: f32,
    layer: bool,
    parallel: bool,
) -> (Vec<f32>, Vec<f32>) {
    let mut ops = engine_ops(0);
    let ops = ops.as_mut();
    let flat: Vec<f32> = lines.iter().flatten().copied().collect();
    let start = ops.tensor_f32(&[lines.len(), width], &flat).unwrap();
    let input = ops.watch(start).unwrap();
    let gain = ops.full(&[width], 1.0).unwrap();
    let normalized = match layer {
        true => {
            let bias = ops.full(&[width], 0.0).unwrap();
            ops.layer_norm(input, gain, bias, epsilon).unwrap()
        }
        false => ops.rms_norm(input, gain, epsilon).unwrap(),
    };
    let weights = match parallel {
        true => ops.tensor_f32(&[lines.len(), width], &flat).unwrap(),
        false => {
            let weights: Vec<f32> = (0..width).map(weight).collect();
            ops.tensor_f32(&[width], &weights).unwrap()
        }
    };
    let weighted = ops.mul(normalized, weights).unwrap();
    let total = ops.sum(weighted).unwrap();
    let gradient = ops.gradients(total, &[input]).unwrap()[0];
    (ops.read(normalized).unwrap(), ops.read(gradient).unwrap())
}

/// Requires `found` to be `exact` within `CLOSE` of itself plus `slack`; infinite with its
/// sign beyond the largest `f32`.
fn assert_component(found: f32, exact: f64, slack: f64, label: &str) -> f64 {
    let largest = f64::from(f32::MAX);
    if exact.abs() > largest * (1.0 + CLOSE) {
        let infinity = if exact > 0.0 {
            f32::INFINITY
        } else {
            f32::NEG_INFINITY
        };
        assert_eq!(found, infinity, "{label}: {found}, exactly {exact}");
        return 0.0;
    }
    assert!(found.is_finite(), "{label}: {found}, exactly {exact}");
    let error = (f64::from(found) - exact).abs();
    let allowed = CLOSE * exact.abs() + slack + SMALLEST;
    assert!(
        error <= allowed,
        "{label}: {found}, exactly {exact}, allowed {allowed}"
    );
    error / allowed
}

#[test]
fn every_component_of_the_derivative_of_a_norm_is_right() {
    // Each line under fixed weights, and under weights parallel to it: then only the part
    // `epsilon u'_i / s^3` is left of every component.
    let mut compared = 0usize;
    let mut worst: f64 = 0.0;
    for (layer, parallel) in [(true, false), (false, false), (true, true), (false, true)] {
        for width in WIDTHS {
            let all: Vec<Vec<f32>> = sizes()
                .into_iter()
                .flat_map(|size| lines(size, width))
                .collect();
            let fixed: Vec<f32> = (0..width).map(weight).collect();
            for epsilon in EPSILONS {
                let (values, gradient) = engine(&all, width, epsilon, layer, parallel);
                for (index, line) in all.iter().enumerate() {
                    let weights = if parallel { line } else { &fixed };
                    let wanted = exact(line, weights, epsilon, layer);
                    let label =
                        format!("layer {layer}, parallel {parallel}, epsilon {epsilon}, {line:?}");
                    for i in 0..width {
                        let place = index * width + i;
                        let slack = 4.0 * f64::EPSILON * wanted.reach;
                        assert_component(
                            values[place],
                            wanted.values[i],
                            slack,
                            &format!("{label}, value {i}"),
                        );
                        let slack = TERMS * wanted.terms[i];
                        let share = assert_component(
                            gradient[place],
                            wanted.gradient[i],
                            slack,
                            &format!("{label}, gradient {i}"),
                        );
                        worst = worst.max(share);
                        compared += 1;
                    }
                }
            }
        }
    }
    println!("largest error as a share of the allowed one: {worst}");
    // 2 norms, 2 kinds of weights, 6 values of epsilon, 78 sizes, 5 patterns, 40
    // components over the widths.
    assert_eq!(compared, 2 * 2 * 6 * 78 * 5 * 40);
}

/// The gradient of the sum of the outputs of one line times `weights`.
fn line_gradient(line: &[f32], weights: &[f32], epsilon: f32, layer: bool) -> Vec<f32> {
    let mut ops = engine_ops(0);
    let ops = ops.as_mut();
    let width = line.len();
    let start = ops.tensor_f32(&[1, width], line).unwrap();
    let input = ops.watch(start).unwrap();
    let gain = ops.full(&[width], 1.0).unwrap();
    let normalized = match layer {
        true => {
            let bias = ops.full(&[width], 0.0).unwrap();
            ops.layer_norm(input, gain, bias, epsilon).unwrap()
        }
        false => ops.rms_norm(input, gain, epsilon).unwrap(),
    };
    let weights = ops.tensor_f32(&[width], weights).unwrap();
    let weighted = ops.mul(normalized, weights).unwrap();
    let total = ops.sum(weighted).unwrap();
    let gradient = ops.gradients(total, &[input]).unwrap()[0];
    ops.read(gradient).unwrap()
}

/// Requires every component of `found` to be `wanted` within `CLOSE` of itself.
fn assert_line(found: &[f32], wanted: &[f64], label: &str) {
    for (one, other) in found.iter().zip(wanted) {
        assert_component(*one, *other, 0.0, label);
    }
}

#[test]
fn the_small_part_along_the_line_is_kept() {
    let a = 1e-10f32;
    let (wide, epsilon) = (f64::from(a), 1e-30f64);
    // The root mean square norm of [a, a, a] with epsilon 1e-30, the sum of its outputs:
    // only the part along the line is left, epsilon / (a^2 + epsilon)^(3/2), about 1.
    let found = line_gradient(&[a; 3], &[1.0; 3], 1e-30, false);
    let along = epsilon / (wide * wide + epsilon).powf(1.5);
    assert_line(&found, &[along; 3], "root mean square norm of [a, a, a]");
    // The root mean square norm of a line under weights that are a multiple of it other
    // than 1: the two sums of the plain bracket round differently and leave some 2^-52 of
    // their size, which drowns the part along the line, epsilon u / s^3, as long as the
    // line is far above epsilon. Five bits fewer make every weight exact in f32.
    for size in [1e-10f32, 3e-9, 7e-12, 1e-14] {
        let a = f32::from_bits(size.to_bits() & !0b1_1111);
        let line = [a, -2.0 * a, 3.0 * a];
        for factor in [3.0f32, -5.0] {
            let weights = line.map(|x| factor * x);
            let found = line_gradient(&line, &weights, 1e-30, false);
            let wanted = exact(&line, &weights, 1e-30, false).gradient;
            let label = format!("root mean square norm of {line:?} under {factor} times it");
            assert_line(&found, &wanted, &label);
        }
    }
    // The layer norm of [-a, 0, a], the last output minus the first: the weights are
    // parallel to the centred line, and the gradient is epsilon u / s^3, about
    // [-1.8371, 0, 1.8371].
    let found = line_gradient(&[-a, 0.0, a], &[-1.0, 0.0, 1.0], 1e-30, true);
    let s: f64 = (2.0 * wide * wide / 3.0 + epsilon).sqrt();
    let end = epsilon / (s * s * s);
    assert!((end - 1.837_117).abs() < 1e-5, "{end}");
    assert_line(&found, &[-end, 0.0, end], "layer norm of [-a, 0, a]");
    // The layer norm of [a, 0, 0], its first output: about [6.3640, -3.1820, -3.1820] for
    // a = 1e-10. The same for lines whose variance exceeds epsilon up to 1e60 times: the
    // part along the line is all there is, `epsilon u' / s^3` with u' = [2, -1, -1] / 3.
    for size in [1e-10f32, 1e-6, 1e-3, 1.0, 1e3, 1e15] {
        let found = line_gradient(&[size, 0.0, 0.0], &[1.0, 0.0, 0.0], 1e-30, true);
        let wide = f64::from(size);
        let s: f64 = (2.0 * wide * wide / 9.0 + f64::from(1e-30f32)).sqrt();
        let unit = f64::from(1e-30f32) / (s * s * s) / 3.0;
        if size == a {
            assert!((2.0 * unit - 6.364_0).abs() < 1e-3, "{unit}");
        }
        let label = format!("layer norm of [{size}, 0, 0]");
        assert_line(&found, &[2.0 * unit, -unit, -unit], &label);
    }
    // Four equal numbers, or [0, 1, 0, 1], under weights of 1e38 each: the weights minus
    // their mean are 0, and so is the gradient, exactly; no sum of the weights is formed.
    for line in [[1.0f32; 4], [0.0, 1.0, 0.0, 1.0]] {
        let found = line_gradient(&line, &[1e38; 4], 1e-5, true);
        assert_eq!(found, [0.0; 4], "layer norm of {line:?} under 1e38");
    }
}

#[test]
fn a_line_that_is_not_finite_has_no_derivative() {
    // A line holding infinity or NaN has the value NaN everywhere; with a gradient that
    // reaches it its gradient is NaN, with a gradient of zero it is zero.
    for layer in [true, false] {
        for broken in [f32::INFINITY, f32::NEG_INFINITY, f32::NAN] {
            let line = [0.5, broken, -1.0];
            let found = line_gradient(&line, &[1.0, 0.0, 0.0], 1e-5, layer);
            assert!(
                found.iter().all(|value| value.is_nan()),
                "{layer} {line:?}: {found:?}"
            );
            let found = line_gradient(&line, &[0.0; 3], 1e-5, layer);
            assert_eq!(found, [0.0; 3], "{layer} {line:?}");
        }
    }
}
