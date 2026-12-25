//! For every finite input the norms are finite and right: the layer norm, the root mean
//! square norm and the Euclidean norm of rows of every size from the smallest subnormal
//! number to the largest `f32`, constant, nearly constant and of mixed sizes, for several
//! values of epsilon, agree with a second computation in `f64` here. Both implementations
//! of the tensor operations are checked, since both compose the norms the same way.

mod common;

use common::tensor_ops::engine_ops;
use easylabs_api::{Generator, Ops, RefOps};

/// Both implementations of the tensor operations: the engine and the reference.
fn implementations() -> Vec<(&'static str, Box<dyn Ops>)> {
    vec![
        ("engine", engine_ops(0)),
        ("reference", Box::new(RefOps::new(0))),
    ]
}

/// The values of epsilon the rows are normalized with; 0 included.
const EPSILONS: [f32; 6] = [1e-5, 1e-6, 1e-12, 0.0, 1.0, 1e10];

/// A number of random size: sign, exponent from the smallest subnormal to the largest
/// `f32`, and mantissa all drawn.
fn any_size(generator: &mut Generator) -> f32 {
    let exponent = generator.uniform(-149.0, 128.0).floor();
    let mantissa = generator.uniform(1.0, 2.0);
    let size = (f64::from(mantissa) * 2f64.powf(f64::from(exponent))).min(f64::from(f32::MAX));
    let size = size as f32;
    if generator.uniform(0.0, 1.0) < 0.5 {
        -size
    } else {
        size
    }
}

/// The rows: constant ones of many sizes, nearly constant ones (a few units in the last
/// place apart), patterns scaled over the whole range, and rows of mixed sizes.
fn rows() -> Vec<Vec<f32>> {
    let mut rows = Vec::new();
    let sizes = [
        f32::from_bits(1),
        1e-40,
        f32::MIN_POSITIVE,
        1e-30,
        1e-12,
        1e-3,
        0.1,
        1.0,
        3.0,
        1e5,
        1e12,
        1e17,
        2e20,
        1e21,
        1e30,
        1e38,
        3e38,
        f32::MAX,
    ];
    for &size in &sizes {
        for value in [size, -size] {
            for width in [1, 2, 3, 7, 64] {
                rows.push(vec![value; width]);
                if width > 1 {
                    // Nearly constant: neighbours of the value.
                    let mut near = vec![value; width];
                    near[width - 1] = if value > 0.0 {
                        value.next_down()
                    } else {
                        value.next_up()
                    };
                    rows.push(near);
                    let mut spread = vec![value; width];
                    for (place, element) in spread.iter_mut().enumerate() {
                        for _ in 0..place % 3 {
                            *element = element.next_down();
                        }
                    }
                    rows.push(spread);
                }
            }
        }
    }
    rows.push(vec![0.0; 4]);
    rows.push(vec![-0.0, 0.0, -0.0]);
    let pattern = [1.0f32, -3.0, 0.5, 2.0, 0.0, -0.25];
    for exponent in (-140..=127).step_by(7) {
        let scale = 2f32.powi(exponent);
        rows.push(pattern.iter().map(|value| value * scale).collect());
    }
    rows.push(vec![f32::MAX, -f32::MAX]);
    rows.push(vec![f32::MAX, f32::MAX, -f32::MAX]);
    rows.push(vec![f32::MAX, 1.0, f32::from_bits(1)]);
    rows.push(vec![1e20, 1e20, 1e20 + 8.796_093e12]);
    let mut generator = Generator::for_name(5, "rows of mixed sizes");
    for row in 0..300 {
        let width = 1 + row % 9;
        rows.push((0..width).map(|_| any_size(&mut generator)).collect());
    }
    // Rows of one size with random digits: sizes near each other, all over the range.
    for row in 0..200 {
        let width = 2 + row % 6;
        let base = any_size(&mut generator);
        rows.push(
            (0..width)
                .map(|_| base * generator.uniform(0.5, 1.5))
                .filter(|value| value.is_finite())
                .collect(),
        );
    }
    rows.retain(|row| !row.is_empty() && row.iter().all(|value| value.is_finite()));
    rows
}

/// The layer norm, root mean square norm and Euclidean norm of `row` in `f64`. A line
/// with no spread normalized with epsilon 0 has no quotient; its limit as epsilon goes to
/// 0 is 0, and that is what is expected.
fn expected(row: &[f32], epsilon: f32) -> (Vec<f64>, Vec<f64>, f64) {
    let row: Vec<f64> = row.iter().map(|value| f64::from(*value)).collect();
    let epsilon = f64::from(epsilon);
    let count = row.len() as f64;
    let mean = row.iter().sum::<f64>() / count;
    let variance = row.iter().map(|value| (value - mean).powi(2)).sum::<f64>() / count;
    let deviation = (variance + epsilon).sqrt();
    let layer = row
        .iter()
        .map(|value| match deviation > 0.0 {
            true => (value - mean) / deviation,
            false => 0.0,
        })
        .collect();
    let squares = row.iter().map(|value| value * value).sum::<f64>();
    let root = (squares / count + epsilon).sqrt();
    let rms = row
        .iter()
        .map(|value| match root > 0.0 {
            true => value / root,
            false => 0.0,
        })
        .collect();
    (layer, rms, squares.sqrt())
}

/// Requires every value to be finite and within `relative` of the largest expected one
/// of its line; values below the normal range of `f32` cannot hold more than that much
/// and are compared absolutely.
fn assert_line(label: &str, found: &[f32], expected: &[f64], relative: f64) {
    assert_eq!(found.len(), expected.len(), "{label}");
    let largest = expected
        .iter()
        .fold(0.0f64, |most, value| most.max(value.abs()));
    let allowed = relative * largest + 1e-36;
    for (place, (found, wanted)) in found.iter().zip(expected).enumerate() {
        assert!(found.is_finite(), "{label}: element {place} is {found}");
        let error = (f64::from(*found) - wanted).abs();
        assert!(
            error <= allowed,
            "{label}: element {place} is {found}, it should be {wanted}"
        );
    }
}

#[test]
fn the_norms_of_every_finite_row_are_finite_and_right() {
    let rows = rows();
    assert!(rows.len() > 1_000, "{}", rows.len());
    for (name, mut ops) in implementations() {
        let ops = ops.as_mut();
        for row in &rows {
            let width = row.len();
            let input = ops.tensor_f32(&[1, width], row).unwrap();
            let gain = ops.full(&[width], 1.0).unwrap();
            let bias = ops.full(&[width], 0.0).unwrap();
            for epsilon in EPSILONS {
                let label = format!("{name}, {row:?}, epsilon {epsilon}");
                let (layer, rms, _) = expected(row, epsilon);
                let found = ops.layer_norm(input, gain, bias, epsilon).unwrap();
                let found = ops.read(found).unwrap();
                assert_line(&format!("layer norm, {label}"), &found, &layer, 1e-5);
                let found = ops.rms_norm(input, gain, epsilon).unwrap();
                let found = ops.read(found).unwrap();
                assert_line(&format!("rms norm, {label}"), &found, &rms, 1e-5);
            }
            let (_, _, length) = expected(row, 0.0);
            let found = ops.norm(input).unwrap();
            let found = f64::from(ops.read(found).unwrap()[0]);
            let label = format!("{name}, norm of {row:?}");
            if length <= f64::from(f32::MAX) {
                assert!(
                    (found - length).abs() <= 1e-5 * length + 1e-44,
                    "{label}: {found}, it should be {length}"
                );
            } else {
                // The norm itself lies beyond the largest f32.
                assert_eq!(found, f64::INFINITY, "{label}");
            }
        }
    }
}

#[test]
fn gain_and_bias_apply_to_a_constant_row_of_any_size() {
    // A constant row has no spread: every feature becomes its bias.
    for (name, mut ops) in implementations() {
        let ops = ops.as_mut();
        for value in [2e20f32, 1e21, -1e38, f32::MAX, 1e-40, 0.0] {
            let input = ops.tensor_f32(&[2, 3], &[value; 6]).unwrap();
            let gain = ops.tensor_f32(&[3], &[2.0, -1.0, 5.0]).unwrap();
            let bias = ops.tensor_f32(&[3], &[0.5, 0.25, -4.0]).unwrap();
            let found = ops.layer_norm(input, gain, bias, 1e-5).unwrap();
            assert_eq!(
                ops.read(found).unwrap(),
                [0.5, 0.25, -4.0, 0.5, 0.25, -4.0],
                "{name}, {value}"
            );
        }
    }
}

/// The derivative of the sum of `weights` times the layer norm (or the root mean square
/// norm) of `row` with respect to each element, in `f64` from the formula:
/// for the layer norm `(w_j - mean(w)) / s - c_j * sum(w * c) / (n * s^3)` with `c` the
/// centered row and `s` its deviation; for the other `w_j / r - x_j * sum(w * x) / (n * r^3)`
/// with `r` the root of the mean square.
fn derivative(row: &[f32], weights: &[f32], epsilon: f32, layer: bool) -> Vec<f64> {
    let row: Vec<f64> = row.iter().map(|value| f64::from(*value)).collect();
    let weights: Vec<f64> = weights.iter().map(|value| f64::from(*value)).collect();
    let epsilon = f64::from(epsilon);
    let count = row.len() as f64;
    let centered: Vec<f64> = match layer {
        true => {
            let mean = row.iter().sum::<f64>() / count;
            row.iter().map(|value| value - mean).collect()
        }
        false => row.clone(),
    };
    let size = (centered.iter().map(|value| value * value).sum::<f64>() / count + epsilon).sqrt();
    let mean_weight = match layer {
        true => weights.iter().sum::<f64>() / count,
        false => 0.0,
    };
    let along: f64 = weights.iter().zip(&centered).map(|(w, c)| w * c).sum();
    weights
        .iter()
        .zip(&centered)
        .map(|(weight, value)| {
            (weight - mean_weight) / size - value * along / (count * size.powi(3))
        })
        .collect()
}

#[test]
fn the_derivatives_of_the_norms_are_finite_and_right_over_the_whole_range() {
    let weights = [1.0f32, 2.0, -1.5, 0.5];
    let mut ops = engine_ops(0);
    let ops = ops.as_mut();
    let mut rows: Vec<[f32; 4]> = Vec::new();
    for scale in [1e-30f32, 1e-3, 1.0, 1e12, 2e20, 1e30, 1e37, 3e38] {
        rows.push([1.0, -0.75, 0.5, 1.0].map(|value| value * scale));
        rows.push([scale; 4]);
        rows.push([scale, scale, scale, scale.next_down()]);
    }
    for epsilon in [1e-5f32, 1e-12] {
        for row in &rows {
            for layer in [true, false] {
                let input = ops.tensor_f32(&[1, 4], row).unwrap();
                let input = ops.watch(input).unwrap();
                let gain = ops.full(&[4], 1.0).unwrap();
                let bias = ops.full(&[4], 0.0).unwrap();
                let normalized = match layer {
                    true => ops.layer_norm(input, gain, bias, epsilon).unwrap(),
                    false => ops.rms_norm(input, gain, epsilon).unwrap(),
                };
                let weighted = ops.tensor_f32(&[4], &weights).unwrap();
                let product = ops.mul(normalized, weighted).unwrap();
                let total = ops.sum(product).unwrap();
                let gradient = ops.gradients(total, &[input]).unwrap()[0];
                let found = ops.read(gradient).unwrap();
                let expected = derivative(row, &weights, epsilon, layer);
                let label = format!("layer {layer}, epsilon {epsilon}, {row:?}");
                let largest = expected
                    .iter()
                    .fold(0.0f64, |most, value| most.max(value.abs()));
                for (place, (found, wanted)) in found.iter().zip(&expected).enumerate() {
                    assert!(found.is_finite(), "{label}: derivative {place} is {found}");
                    let error = (f64::from(*found) - wanted).abs();
                    assert!(
                        error <= 1e-4 * largest + 1e-36,
                        "{label}: derivative {place} is {found}, it should be {wanted}"
                    );
                }
            }
        }
    }
}

#[test]
fn the_means_of_every_finite_row_are_finite_and_right() {
    // Only the engine is asked here, not the reference operations.
    let mut ops = engine_ops(0);
    let ops = ops.as_mut();
    for row in rows() {
        let width = row.len();
        let input = ops.tensor_f32(&[1, width], &row).unwrap();
        let wide: Vec<f64> = row.iter().map(|value| f64::from(*value)).collect();
        let expected = wide.iter().sum::<f64>() / width as f64;
        let largest = wide
            .iter()
            .fold(0.0f64, |most, value| most.max(value.abs()));
        for (label, found) in [
            ("mean", ops.mean(input).unwrap()),
            ("mean along the line", ops.mean_axis(input, 1).unwrap()),
        ] {
            let found = ops.read(found).unwrap()[0];
            assert!(found.is_finite(), "{label} of {row:?}: {found}");
            let error = (f64::from(found) - expected).abs();
            assert!(
                error <= 1e-6 * largest + 1e-44,
                "{label} of {row:?}: {found}, it should be {expected}"
            );
        }
    }
}

#[test]
fn adamw_takes_a_right_step_or_keeps_a_square_that_the_session_refuses() {
    // AdamW averages squared gradients. Up to the gradient whose square is the largest
    // f32 its first step is the learning rate against the sign of the gradient; beyond,
    // the square it keeps is not finite, and a session refuses a step that leaves a state
    // that is not finite (tests/finite_step.rs).
    let registry = easylabs_engine::standard_registry().unwrap();
    let use_ = common::block_use("std.adamw", &[]);
    for gradient in [
        1e-30f32,
        1.0,
        1e10,
        1e18,
        1.8e19,
        -1.8e19,
        2e19,
        1e30,
        f32::MAX,
    ] {
        // Fresh operations for every case: they keep the state of the optimizer.
        let mut ops = engine_ops(0);
        let ops = ops.as_mut();
        let mut adamw = registry.optimizer(&use_).unwrap();
        let value = ops.tensor_f32(&[1], &[0.0]).unwrap();
        let slope = ops.tensor_f32(&[1], &[gradient]).unwrap();
        let param = easylabs_api::ParamStep {
            name: "w",
            group: easylabs_api::ParamGroup::Gain,
            value,
            gradient: slope,
        };
        let info = easylabs_api::StepInfo {
            step: 0,
            learning_rate: 0.5,
        };
        let renewed = adamw.step(ops, &param, &info).unwrap();
        let renewed = ops.read(renewed).unwrap()[0];
        let square = ops.state("square/w").unwrap().unwrap();
        let square = ops.read(square).unwrap()[0];
        if (f64::from(gradient)).powi(2) <= f64::from(f32::MAX) {
            assert!(square.is_finite(), "{gradient}: square {square}");
            if gradient.abs() >= 1.0 {
                assert!(
                    (renewed + 0.5 * gradient.signum()).abs() < 1e-6,
                    "{gradient}: {renewed}"
                );
            }
        } else {
            assert!(!square.is_finite(), "{gradient}: square {square}");
        }
    }
}

// ---------------------------------------------------------------------------------------
// The derivatives over the whole range of f32
// ---------------------------------------------------------------------------------------

/// The unit roundoff of `f32`: 2^-24.
const UNIT: f64 = 5.960_464_477_539_063e-8;

/// The derivative of the sum of `weights` times the layer norm (or the root mean square
/// norm) of `row`, in `f64`, from the two parts of the derivative: with `c` the row minus
/// its mean (the row itself for the root mean square norm), `s` the root of the mean of
/// `c^2` plus epsilon and `u = c / |c|`, it is `(1/s) Q w + (epsilon / s^3) u (u . w)`,
/// where `Q` takes away from `w` its mean (for the layer norm) and its part along `u`.
/// Unlike the formula of [`derivative`], neither part is a difference of two large ones.
///
/// Also returns the size of the derivative as a matrix, its largest singular value: `1/s`
/// where `Q` is not zero, `epsilon / s^3` where it is (a layer norm of two different
/// numbers, a root mean square norm of one number that is not 0), 0 for a layer norm of
/// one number.
fn parts(row: &[f32], weights: &[f64], epsilon: f32, layer: bool) -> (Vec<f64>, f64) {
    let count = row.len();
    let wide: Vec<f64> = row.iter().map(|value| f64::from(*value)).collect();
    let epsilon = f64::from(epsilon);
    let centred: Vec<f64> = match layer {
        true => {
            // Shifted by the smallest number first: exact for numbers close together.
            let low = wide.iter().copied().fold(f64::INFINITY, f64::min);
            let shifted: Vec<f64> = wide.iter().map(|value| value - low).collect();
            let mean = shifted.iter().sum::<f64>() / count as f64;
            shifted.iter().map(|value| value - mean).collect()
        }
        false => wide,
    };
    let squares: f64 = centred.iter().map(|value| value * value).sum();
    let s = (squares / count as f64 + epsilon).sqrt();
    let length = squares.sqrt();
    let unit: Vec<f64> = centred
        .iter()
        .map(|value| if length > 0.0 { value / length } else { 0.0 })
        .collect();
    let mean_weight = match layer {
        true => weights.iter().sum::<f64>() / count as f64,
        false => 0.0,
    };
    let lifted: Vec<f64> = weights.iter().map(|weight| weight - mean_weight).collect();
    let along: f64 = unit.iter().zip(&lifted).map(|(u, w)| u * w).sum();
    let projection_is_zero = match layer {
        true => count == 1 || (count == 2 && length > 0.0),
        false => count == 1 && length > 0.0,
    };
    // Where `s` is 0 the line has no spread and epsilon is 0: there is no second part.
    let second = if s > 0.0 { epsilon / (s * s * s) } else { 0.0 };
    let gradient = (0..count)
        .map(|j| {
            let first = match projection_is_zero {
                true => 0.0,
                false => (lifted[j] - unit[j] * along) / s,
            };
            first + second * unit[j] * along
        })
        .collect();
    let size = match (projection_is_zero, layer && count == 1) {
        (_, true) => 0.0,
        (true, false) => second,
        (false, false) => 1.0 / s,
    };
    (gradient, size)
}

/// The layer norm (or the root mean square norm) of `row` in `f64`.
fn wide_norm(row: &[f64], epsilon: f64, layer: bool) -> Vec<f64> {
    let count = row.len() as f64;
    let mean = match layer {
        true => row.iter().sum::<f64>() / count,
        false => 0.0,
    };
    let centred: Vec<f64> = row.iter().map(|value| value - mean).collect();
    let s = (centred.iter().map(|value| value * value).sum::<f64>() / count + epsilon).sqrt();
    centred.iter().map(|value| value / s).collect()
}

/// The weights of the outputs whose weighted sum is derived.
fn weights_of(count: usize) -> Vec<f32> {
    let pattern = [1.0f32, 2.0, -1.5, 0.5, -0.25, 3.0, -2.0];
    (0..count)
        .map(|place| pattern[place % pattern.len()])
        .collect()
}

#[test]
fn the_derivative_of_the_second_computation_is_the_one_its_differences_show() {
    // Before the engine is compared with it, the derivative in parts is compared with
    // central differences of the norm in f64, on rows of every pattern of the grid at the
    // size 1 and with epsilon from far below to above their variance.
    let mut compared = 0;
    for count in [1usize, 2, 3, 7, 64] {
        for row in grid_rows(1.0, count) {
            for epsilon in [1e-5f32, 0.25, 1.0, 100.0] {
                for layer in [true, false] {
                    let weights: Vec<f64> =
                        weights_of(count).iter().map(|w| f64::from(*w)).collect();
                    let (worked, size) = parts(&row, &weights, epsilon, layer);
                    let wide: Vec<f64> = row.iter().map(|value| f64::from(*value)).collect();
                    let step = 1e-6;
                    let objective = |values: &[f64]| -> f64 {
                        wide_norm(values, f64::from(epsilon), layer)
                            .iter()
                            .zip(&weights)
                            .map(|(y, w)| y * w)
                            .sum()
                    };
                    let norm_of_weights = weights.iter().map(|w| w * w).sum::<f64>().sqrt();
                    for place in 0..count {
                        let (mut up, mut down) = (wide.clone(), wide.clone());
                        up[place] += step;
                        down[place] -= step;
                        let numeric = (objective(&up) - objective(&down)) / (2.0 * step);
                        assert!(
                            (worked[place] - numeric).abs()
                                <= 1e-6 * (size + 1.0) * norm_of_weights,
                            "layer {layer}, epsilon {epsilon}, {row:?}, place {place}: by \
                             parts {}, by differences {numeric}",
                            worked[place]
                        );
                        compared += 1;
                    }
                }
            }
        }
    }
    // 30 rows of 1 to 64 numbers, 4 values of epsilon, 2 norms, every number of a row.
    assert_eq!(compared, 4_272);
}

/// The rows of the grid for numbers of size `size` and `count` numbers: constant; nearly
/// constant (the last a unit in the last place away); one outlier among small ones; both
/// signs, which cancel in the mean; a ramp. For one number only the constant one.
fn grid_rows(size: f32, count: usize) -> Vec<Vec<f32>> {
    let mut rows = vec![vec![size; count], vec![-size; count]];
    if count == 1 {
        return rows;
    }
    let mut near = vec![size; count];
    near[count - 1] = if size.next_up().is_finite() {
        size.next_up()
    } else {
        size.next_down()
    };
    rows.push(near);
    let mut outlier: Vec<f32> = (0..count)
        .map(|place| match place % 2 {
            0 => size * 1e-3,
            _ => -size * 1e-3,
        })
        .collect();
    outlier[count / 2] = size;
    rows.push(outlier);
    rows.push(
        (0..count)
            .map(|place| match place % 4 {
                0 => size,
                1 => -size,
                2 => size * 0.5,
                _ => (-size * 0.5).next_up(),
            })
            .collect(),
    );
    rows.push(
        (0..count)
            .map(|place| size / count as f32 * (place + 1) as f32)
            .collect(),
    );
    let mut negative_near = vec![-size; count];
    negative_near[0] = (-size).next_up();
    rows.push(negative_near);
    rows
}

/// The sizes of the grid: every power of ten from the smallest subnormal number up, and
/// the largest `f32`.
fn grid_sizes() -> Vec<f32> {
    let mut sizes: Vec<f32> = (-45..=38)
        .map(|exponent| format!("1e{exponent}").parse::<f32>().unwrap())
        .collect();
    sizes.push(f32::MAX);
    sizes
}

/// Requires `found` to be the derivative `expected` of size `size` for the weights of
/// length `norm_of_weights`, within the rounding of `count` numbers.
///
/// The derivative is a matrix times the weights. Rounding the row, the weights or a step
/// of the computation by one unit changes such a product by up to the size of the matrix
/// times the length of the weights times that unit, in every element: an element much
/// smaller than that cannot be promised to more digits than that. So the error is bounded
/// by `16 (count + 8)` units times the size of the matrix times the length of the weights,
/// and by 1e-43 below the normal range of `f32`. Where the exact derivative passes the
/// largest `f32` the element is infinite with its sign.
fn assert_derivative(
    found: &[f32],
    expected: &[f64],
    size: f64,
    norm_of_weights: f64,
    label: &str,
) {
    let count = expected.len();
    let allowed = 16.0 * (count as f64 + 8.0) * UNIT * size * norm_of_weights + 1e-43;
    for (place, (found, wanted)) in found.iter().zip(expected).enumerate() {
        if wanted.abs() > f64::from(f32::MAX) * (1.0 + 1e-5) {
            assert!(
                found.is_infinite() && f64::from(*found).signum() == wanted.signum(),
                "{label}: element {place} is {found}, exactly {wanted}"
            );
            continue;
        }
        assert!(
            found.is_finite(),
            "{label}: element {place} is {found}, exactly {wanted}"
        );
        assert!(
            (f64::from(*found) - wanted).abs() <= allowed,
            "{label}: element {place} is {found}, exactly {wanted}, allowed {allowed}"
        );
    }
}

/// The norm of `rows` of `count` numbers with `epsilon` in the engine, and the gradient
/// of the sum of the outputs times [`weights_of`] with respect to the rows.
fn engine_norm(
    rows: &[Vec<f32>],
    count: usize,
    epsilon: f32,
    layer: bool,
) -> Result<(Vec<f32>, Vec<f32>), easylabs_api::OpsError> {
    let mut ops = engine_ops(0);
    let ops = ops.as_mut();
    let flat: Vec<f32> = rows.iter().flatten().copied().collect();
    let start = ops.tensor_f32(&[rows.len(), count], &flat)?;
    let input = ops.watch(start)?;
    let gain = ops.full(&[count], 1.0)?;
    let bias = ops.full(&[count], 0.0)?;
    let normalized = match layer {
        true => ops.layer_norm(input, gain, bias, epsilon)?,
        false => ops.rms_norm(input, gain, epsilon)?,
    };
    let weights = ops.tensor_f32(&[count], &weights_of(count))?;
    let weighted = ops.mul(normalized, weights)?;
    let total = ops.sum(weighted)?;
    let gradient = ops.gradients(total, &[input])?[0];
    Ok((ops.read(normalized)?, ops.read(gradient)?))
}

#[test]
fn the_derivatives_of_the_norms_are_right_over_the_whole_range_of_f32() {
    // Rows of every size from the smallest subnormal number to the largest f32, per power
    // of ten, of 1 to 64 numbers in five patterns and both signs, with epsilon 0, the
    // smallest positive f32, a usual one and a large one. With epsilon 0 a line without
    // spread has no derivative, and one with a spread below about 2^-127 has one beyond
    // f32: the engine refuses those and only those.
    let mut compared = 0usize;
    let mut refused = 0usize;
    for count in [1usize, 2, 3, 7, 64] {
        let rows: Vec<Vec<f32>> = grid_sizes()
            .into_iter()
            .flat_map(|size| grid_rows(size, count))
            .collect();
        let weights: Vec<f64> = weights_of(count).iter().map(|w| f64::from(*w)).collect();
        let norm_of_weights = weights.iter().map(|w| w * w).sum::<f64>().sqrt();
        for epsilon in [0.0f32, 1e-45, 1e-5, 1e10] {
            for layer in [true, false] {
                // With epsilon above 0 nothing is refused: all rows at once. With epsilon
                // 0 a refusal is about one row: each row alone.
                let batches: Vec<Vec<Vec<f32>>> = match epsilon > 0.0 {
                    true => vec![rows.clone()],
                    false => rows.iter().map(|row| vec![row.clone()]).collect(),
                };
                for batch in batches {
                    let result = engine_norm(&batch, count, epsilon, layer);
                    for (index, row) in batch.iter().enumerate() {
                        let label = format!("layer {layer}, epsilon {epsilon}, {row:?}");
                        let (gradient, size) = parts(row, &weights, epsilon, layer);
                        let low = row.iter().copied().fold(f32::INFINITY, f32::min);
                        let high = row.iter().copied().fold(f32::NEG_INFINITY, f32::max);
                        let largest = row.iter().fold(0.0f32, |most, v| most.max(v.abs()));
                        let flat = match layer {
                            true => count > 1 && low == high,
                            false => largest == 0.0,
                        };
                        match &result {
                            Err(error) => {
                                assert_eq!(epsilon, 0.0, "{label}: {error}");
                                assert_eq!(error.code(), "EL-API-006", "{label}: {error}");
                                assert!(
                                    error.to_string().contains("no derivative"),
                                    "{label}: {error}"
                                );
                                assert!(
                                    flat || size >= 0.5 * f64::from(f32::MAX),
                                    "{label}: refused, but the derivative has size {size}"
                                );
                                refused += 1;
                            }
                            Ok((values, found)) => {
                                assert!(
                                    !flat || (layer && count == 1) || epsilon > 0.0,
                                    "{label}: no derivative, but not refused"
                                );
                                let (layer_values, rms_values, _) = expected(row, epsilon);
                                let wanted = match layer {
                                    true => layer_values,
                                    false => rms_values,
                                };
                                let values = &values[index * count..(index + 1) * count];
                                assert_line(&format!("value, {label}"), values, &wanted, 1e-5);
                                let found = &found[index * count..(index + 1) * count];
                                assert_derivative(found, &gradient, size, norm_of_weights, &label);
                                compared += 1;
                            }
                        }
                    }
                }
            }
        }
    }
    assert!(compared > 15_000, "{compared}");
    assert!(refused > 100, "{refused}");
}

#[test]
fn the_smallest_inputs_have_the_derivative_of_the_formula() {
    let smallest = f32::from_bits(1);
    // A layer norm of one number is 0 for every number: so is its derivative, also with
    // epsilon 0.
    let (values, gradient) = engine_norm(&[vec![0.0]], 1, 0.0, true).unwrap();
    assert_eq!((values, gradient), (vec![0.0], vec![0.0]));
    // [t, 2t] with t the smallest subnormal number: [-1, 1], constant wherever the first is
    // below the second, so its derivative is 0.
    let mut ops = engine_ops(0);
    let ops = ops.as_mut();
    let start = ops
        .tensor_f32(&[1, 2], &[smallest, 2.0 * smallest])
        .unwrap();
    let input = ops.watch(start).unwrap();
    let gain = ops.full(&[2], 1.0).unwrap();
    let bias = ops.full(&[2], 0.0).unwrap();
    let normalized = ops.layer_norm(input, gain, bias, 0.0).unwrap();
    assert_eq!(ops.read(normalized).unwrap(), [-1.0, 1.0]);
    let first = ops.slice(normalized, 1, 0, 1).unwrap();
    let total = ops.sum(first).unwrap();
    let gradient = ops.gradients(total, &[input]).unwrap()[0];
    assert_eq!(ops.read(gradient).unwrap(), [0.0, 0.0]);

    // epsilon 1e-30 and a = 1e-10: the layer norm of [0, a] is [-1, 1] with the
    // derivative [d, -d] of its first output, d = epsilon / (2 (a^2/4 + epsilon)^(3/2)),
    // and the root mean square norm of [a] is 1 with the derivative
    // epsilon / (a^2 + epsilon)^(3/2).
    let (epsilon, a) = (1e-30f32, 1e-10f32);
    let (wide_epsilon, wide_a) = (f64::from(epsilon), f64::from(a));
    let d = wide_epsilon / (2.0 * (wide_a * wide_a / 4.0 + wide_epsilon).powf(1.5));
    let mut ops = engine_ops(0);
    let ops = ops.as_mut();
    let start = ops.tensor_f32(&[1, 2], &[0.0, a]).unwrap();
    let input = ops.watch(start).unwrap();
    let gain = ops.full(&[2], 1.0).unwrap();
    let bias = ops.full(&[2], 0.0).unwrap();
    let normalized = ops.layer_norm(input, gain, bias, epsilon).unwrap();
    assert_eq!(ops.read(normalized).unwrap(), [-1.0, 1.0]);
    let first = ops.slice(normalized, 1, 0, 1).unwrap();
    let total = ops.sum(first).unwrap();
    let gradient = ops.gradients(total, &[input]).unwrap()[0];
    let gradient = ops.read(gradient).unwrap();
    assert!((d - 3.999_999_85).abs() < 1e-7, "{d}");
    for (found, wanted) in gradient.iter().zip([d, -d]) {
        assert!(
            (f64::from(*found) - wanted).abs() <= 1e-6 * d,
            "{gradient:?}, {d}"
        );
    }
    let wanted = wide_epsilon / (wide_a * wide_a + wide_epsilon).powf(1.5);
    let (values, gradient) = engine_norm(&[vec![a]], 1, epsilon, false).unwrap();
    assert_eq!(values, [1.0]);
    assert!(
        (f64::from(gradient[0]) - wanted).abs() <= 1e-6,
        "{gradient:?}, {wanted}"
    );

    // With epsilon 0, lines without spread have no derivative, and [t, 2t] has one of
    // about 3.6e44 under the root mean square norm: refused, each with a message.
    for (row, layer) in [
        (vec![2e20f32; 3], true),
        (vec![f32::MAX; 3], true),
        (vec![0.0; 3], false),
        (vec![smallest, 2.0 * smallest], false),
    ] {
        let error = engine_norm(std::slice::from_ref(&row), row.len(), 0.0, layer).unwrap_err();
        assert_eq!(error.code(), "EL-API-006", "{row:?}: {error}");
        assert!(error.to_string().contains("no derivative"), "{error}");
    }
    // Without derivatives recorded the same lines have their value: 0.
    let mut ops = engine_ops(0);
    let ops = ops.as_mut();
    let input = ops.tensor_f32(&[1, 3], &[2e20; 3]).unwrap();
    let gain = ops.full(&[3], 1.0).unwrap();
    let bias = ops.full(&[3], 0.0).unwrap();
    let normalized = ops.layer_norm(input, gain, bias, 0.0).unwrap();
    assert_eq!(ops.read(normalized).unwrap(), [0.0; 3]);
}

#[test]
fn a_line_that_is_not_finite_gives_nan_and_no_gradient_to_any_other_line() {
    // A line with infinity or NaN becomes NaN; the other lines, and the gradients of gain
    // and bias, are those without it, in every bit.
    let run = |later: f32, layer: bool| -> (Vec<f32>, Vec<f32>, Vec<f32>) {
        let mut ops = engine_ops(0);
        let ops = ops.as_mut();
        let start = ops
            .tensor_f32(&[2, 3], &[0.5, -1.0, 2.0, later, 1.0, 1.0])
            .unwrap();
        let input = ops.watch(start).unwrap();
        let start = ops.tensor_f32(&[3], &[1.5, -0.5, 2.0]).unwrap();
        let gain = ops.watch(start).unwrap();
        let bias = ops.full(&[3], 0.25).unwrap();
        let normalized = match layer {
            true => ops.layer_norm(input, gain, bias, 1e-5).unwrap(),
            false => ops.rms_norm(input, gain, 1e-5).unwrap(),
        };
        let first = ops.slice(normalized, 0, 0, 1).unwrap();
        let total = ops.sum(first).unwrap();
        let gradients = ops.gradients(total, &[input, gain]).unwrap();
        (
            ops.read(normalized).unwrap(),
            ops.read(gradients[0]).unwrap(),
            ops.read(gradients[1]).unwrap(),
        )
    };
    for layer in [true, false] {
        let (values, input_gradient, gain_gradient) = run(1.0, layer);
        for later in [f32::INFINITY, f32::NEG_INFINITY, f32::NAN, f32::MAX] {
            let (found, found_input, found_gain) = run(later, layer);
            let label = format!("layer {layer}, later {later}");
            assert_eq!(
                common::bits(&found[..3]),
                common::bits(&values[..3]),
                "{label}"
            );
            if !later.is_finite() {
                assert!(
                    found[3..].iter().all(|value| value.is_nan()),
                    "{label}: {found:?}"
                );
            }
            assert_eq!(
                common::bits(&found_input[..3]),
                common::bits(&input_gradient[..3]),
                "{label}"
            );
            assert!(
                found_input[3..].iter().all(|value| *value == 0.0),
                "{label}"
            );
            assert_eq!(
                common::bits(&found_gain),
                common::bits(&gain_gradient),
                "{label}"
            );
        }
    }
}
