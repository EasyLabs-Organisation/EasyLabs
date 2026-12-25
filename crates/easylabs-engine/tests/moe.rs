//! The router and the expert weight of a mixture of experts compute what their formulas
//! say, and keep the rules a block of this engine keeps.
//!
//! Every expected value here is worked out by hand or by a plain second computation in
//! `f64` loops in this file, never by the engine. The derivatives of the second computation
//! are written out by hand and checked against finite differences of its values.

mod common;

use common::{
    Scratch, checked, loss_bits,
    moe_task::{self, Example},
    saved_bytes,
    tensor_ops::engine_ops,
    values,
};
use easylabs_api::{Forward, Generator, Layer, Ops, PortTypes, Session, Tensors};
use easylabs_engine::{BurnEngine, standard_registry};
use easylabs_ir::{DType, DeviceChoice, Dim, ParamValue, TensorType};

// ---------------------------------------------------------------------------------------
// Calling the blocks
// ---------------------------------------------------------------------------------------

/// The parameters of a router.
fn router_params(
    experts: usize,
    top_k: usize,
    renormalize: bool,
) -> Vec<(&'static str, ParamValue)> {
    vec![
        ("experts", ParamValue::Int(experts as i64)),
        ("top_k", ParamValue::Int(top_k as i64)),
        ("renormalize", ParamValue::Bool(renormalize)),
    ]
}

/// The layer `id` built with `params`.
fn layer(id: &str, params: &[(&str, ParamValue)]) -> Box<dyn Layer> {
    standard_registry()
        .unwrap()
        .get(&id.into())
        .unwrap()
        .build_layer(&values(params))
        .unwrap()
}

/// What a run of the router gives: the weights, and the gradients of the sum of the
/// weights times `factors` with respect to the input and the matrix.
#[derive(Debug)]
struct Routed {
    shape: Vec<usize>,
    weights: Vec<f32>,
    input_gradient: Vec<f32>,
    matrix_gradient: Vec<f32>,
}

/// Runs the router with `params` on the input `x` of `shape` and the matrix `matrix` of
/// `[width, experts]`.
fn route(
    ops: &mut dyn Ops,
    params: &[(&str, ParamValue)],
    shape: &[usize],
    x: &[f32],
    matrix: &[f32],
    factors: &[f32],
) -> Routed {
    let mut router = layer("std.moe_router", params);
    let width = *shape.last().unwrap();
    let experts = matrix.len() / width;
    let start = ops.tensor_f32(shape, x).unwrap();
    let input = ops.watch(start).unwrap();
    let start = ops.tensor_f32(&[width, experts], matrix).unwrap();
    let weight = ops.watch(start).unwrap();
    let call = Forward {
        inputs: &Tensors::one("x", input),
        params: &Tensors::one("weight", weight),
        training: true,
    };
    let output = router.forward(ops, &call).unwrap().get("out").unwrap();
    let out_shape = ops.shape(output).unwrap();
    let weights = ops.read(output).unwrap();
    let factors = ops.tensor_f32(&out_shape, factors).unwrap();
    let weighted = ops.mul(output, factors).unwrap();
    let total = ops.sum(weighted).unwrap();
    let gradients = ops.gradients(total, &[input, weight]).unwrap();
    Routed {
        shape: out_shape,
        weights,
        input_gradient: ops.read(gradients[0]).unwrap(),
        matrix_gradient: ops.read(gradients[1]).unwrap(),
    }
}

/// Numbers from -`size` to `size` from the generator `name` of `seed`.
fn draw(seed: u64, name: &str, count: usize, size: f32) -> Vec<f32> {
    let mut generator = Generator::for_name(seed, name);
    (0..count).map(|_| generator.uniform(-size, size)).collect()
}

// ---------------------------------------------------------------------------------------
// The second computation, in f64
// ---------------------------------------------------------------------------------------

/// The scores `x W` of every row, `[rows, experts]`.
fn scores(x: &[f64], matrix: &[f64], rows: usize, width: usize, experts: usize) -> Vec<f64> {
    let mut result = vec![0.0; rows * experts];
    for row in 0..rows {
        for expert in 0..experts {
            result[row * experts + expert] = (0..width)
                .map(|place| x[row * width + place] * matrix[place * experts + expert])
                .sum();
        }
    }
    result
}

/// Which experts a line of scores keeps: those before which fewer than `top_k` experts
/// come, by a larger score or by the same score and a lower number.
fn kept(line: &[f64], top_k: usize) -> Vec<bool> {
    (0..line.len())
        .map(|own| {
            let before = (0..line.len())
                .filter(|&other| {
                    line[other] > line[own] || (line[other] == line[own] && other < own)
                })
                .count();
            before < top_k
        })
        .collect()
}

/// The gap between the score of the last kept expert and the best one that is not kept:
/// infinity when every expert is kept.
fn gap(line: &[f64], top_k: usize) -> f64 {
    let mut sorted = line.to_vec();
    sorted.sort_by(|one, other| other.total_cmp(one));
    match sorted.get(top_k) {
        Some(next) => sorted[top_k - 1] - next,
        None => f64::INFINITY,
    }
}

/// The weights of one line of scores.
fn line_weights(line: &[f64], keep: &[bool], renormalize: bool) -> Vec<f64> {
    let top = line.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let raised: Vec<f64> = line.iter().map(|score| (score - top).exp()).collect();
    let total: f64 = raised
        .iter()
        .zip(keep)
        .filter(|(_, kept)| **kept || !renormalize)
        .map(|(value, _)| value)
        .sum();
    raised
        .iter()
        .zip(keep)
        .map(|(value, kept)| if *kept { value / total } else { 0.0 })
        .collect()
}

/// The router as a second computation.
struct Reference {
    rows: usize,
    width: usize,
    experts: usize,
    top_k: usize,
    renormalize: bool,
}

impl Reference {
    fn weights(&self, x: &[f64], matrix: &[f64]) -> Vec<f64> {
        let all = scores(x, matrix, self.rows, self.width, self.experts);
        all.chunks(self.experts)
            .flat_map(|line| line_weights(line, &kept(line, self.top_k), self.renormalize))
            .collect()
    }

    /// The sum of the weights times `factors`.
    fn objective(&self, x: &[f64], matrix: &[f64], factors: &[f64]) -> f64 {
        self.weights(x, matrix)
            .iter()
            .zip(factors)
            .map(|(weight, factor)| weight * factor)
            .sum()
    }

    /// The gradients of [`Reference::objective`] with respect to `x` and `matrix`,
    /// worked out by hand: with `s = sum over kept i of c_i w_i` the score `m` gets
    /// `w_m (c_m - s)` if it is kept and 0 otherwise when the kept experts share 1, and
    /// `[m kept] c_m p_m - p_m s` with the shares `p` of all experts otherwise.
    fn gradients(&self, x: &[f64], matrix: &[f64], factors: &[f64]) -> (Vec<f64>, Vec<f64>) {
        let experts = self.experts;
        let score_gradient = self.score_gradients(x, matrix, factors);
        // With renormalize off, `shares` of the kept experts are their shares of all.
        let mut input_gradient = vec![0.0; self.rows * self.width];
        let mut matrix_gradient = vec![0.0; self.width * experts];
        for row in 0..self.rows {
            for place in 0..self.width {
                for m in 0..experts {
                    let g = score_gradient[row * experts + m];
                    input_gradient[row * self.width + place] += matrix[place * experts + m] * g;
                    matrix_gradient[place * experts + m] += x[row * self.width + place] * g;
                }
            }
        }
        (input_gradient, matrix_gradient)
    }

    /// The gradients of [`Reference::objective`] with respect to the scores, `[rows,
    /// experts]`.
    fn score_gradients(&self, x: &[f64], matrix: &[f64], factors: &[f64]) -> Vec<f64> {
        let experts = self.experts;
        let all = scores(x, matrix, self.rows, self.width, experts);
        let mut score_gradient = vec![0.0; self.rows * experts];
        for row in 0..self.rows {
            let line = &all[row * experts..(row + 1) * experts];
            let factors = &factors[row * experts..(row + 1) * experts];
            let keep = kept(line, self.top_k);
            let shared = self.renormalize || self.top_k == experts;
            let shares = line_weights(line, &keep, shared);
            let sum: f64 = (0..experts)
                .filter(|&i| keep[i])
                .map(|i| factors[i] * shares[i])
                .sum();
            for m in 0..experts {
                score_gradient[row * experts + m] = match (shared, keep[m]) {
                    (true, true) => shares[m] * (factors[m] - sum),
                    (true, false) => 0.0,
                    (false, true) => factors[m] * shares[m] - shares[m] * sum,
                    (false, false) => {
                        // Not kept: its share of all experts only lowers the others.
                        let everyone = line_weights(line, &vec![true; experts], true);
                        -everyone[m] * sum
                    }
                };
            }
        }
        score_gradient
    }
}

fn wide(values: &[f32]) -> Vec<f64> {
    values.iter().map(|value| f64::from(*value)).collect()
}

/// Requires `found` to match `expected` within `tolerance` per value, as a share of the
/// value where it is larger than 1.
fn assert_close(found: &[f32], expected: &[f64], tolerance: f64, label: &str) {
    assert_eq!(found.len(), expected.len(), "{label}");
    for (place, (one, other)) in found.iter().zip(expected).enumerate() {
        assert!(
            (f64::from(*one) - other).abs() <= tolerance * other.abs().max(1.0),
            "{label}: value {place} is {one}, expected {other}\n{found:?}\n{expected:?}"
        );
    }
}

/// The uses of the router the comparisons run: leading axes, width, experts, top_k and
/// renormalize.
fn uses() -> Vec<(Vec<usize>, usize, usize, usize, bool)> {
    vec![
        (vec![1], 1, 1, 1, true),
        (vec![6], 3, 2, 1, false),
        (vec![6], 3, 2, 1, true),
        (vec![2, 3], 5, 4, 2, true),
        (vec![2, 3], 5, 4, 2, false),
        (vec![], 4, 3, 3, true),
        (vec![7], 8, 8, 3, true),
        (vec![2, 2, 2], 6, 5, 4, false),
        (vec![3, 1], 2, 6, 6, false),
    ]
}

// ---------------------------------------------------------------------------------------
// The router against the second computation
// ---------------------------------------------------------------------------------------

#[test]
fn the_second_computation_has_the_derivatives_its_finite_differences_show() {
    // Before the engine is compared with it, the hand-written derivatives of the second
    // computation are compared with central differences of its own values.
    for seed in 0..3 {
        for (leading, width, experts, top_k, renormalize) in uses() {
            let rows: usize = leading.iter().product();
            let reference = Reference {
                rows,
                width,
                experts,
                top_k,
                renormalize,
            };
            let x = wide(&draw(seed, "x", rows * width, 1.0));
            let matrix = wide(&draw(seed, "matrix", width * experts, 1.0));
            let factors = wide(&draw(seed, "factors", rows * experts, 1.0));
            let label = format!("seed {seed} {leading:?} {width} {experts} {top_k} {renormalize}");
            let (input_gradient, matrix_gradient) = reference.gradients(&x, &matrix, &factors);
            let step = 1e-6;
            let differences = |values: &[f64], which: bool| -> Vec<f64> {
                (0..values.len())
                    .map(|place| {
                        let mut up = values.to_vec();
                        let mut down = values.to_vec();
                        up[place] += step;
                        down[place] -= step;
                        let (high, low) = if which {
                            (
                                reference.objective(&up, &matrix, &factors),
                                reference.objective(&down, &matrix, &factors),
                            )
                        } else {
                            (
                                reference.objective(&x, &up, &factors),
                                reference.objective(&x, &down, &factors),
                            )
                        };
                        (high - low) / (2.0 * step)
                    })
                    .collect()
            };
            for (name, worked, numeric) in [
                ("x", &input_gradient, differences(&x, true)),
                ("matrix", &matrix_gradient, differences(&matrix, false)),
            ] {
                for (place, (one, other)) in worked.iter().zip(&numeric).enumerate() {
                    assert!(
                        (one - other).abs() <= 1e-6,
                        "{label} {name} {place}: by hand {one}, by differences {other}"
                    );
                }
            }
        }
    }
}

#[test]
fn the_router_agrees_with_a_plain_second_computation_in_value_and_gradient() {
    let mut ops = engine_ops(0);
    let mut compared = 0;
    for seed in 0..5 {
        for (leading, width, experts, top_k, renormalize) in uses() {
            let rows: usize = leading.iter().product::<usize>().max(1);
            let mut shape = leading.clone();
            shape.push(width);
            let x = draw(seed, "x", rows * width, 1.0);
            let matrix = draw(seed, "matrix", width * experts, 1.0);
            let factors = draw(seed, "factors", rows * experts, 1.0);
            let label = format!("seed {seed} {shape:?} {experts} {top_k} {renormalize}");
            let reference = Reference {
                rows,
                width,
                experts,
                top_k,
                renormalize,
            };
            let (wide_x, wide_matrix) = (wide(&x), wide(&matrix));
            // A choice within rounding of a tie would compare two different choices.
            let all = scores(&wide_x, &wide_matrix, rows, width, experts);
            for line in all.chunks(experts) {
                assert!(
                    gap(line, top_k) > 1e-3,
                    "{label}: the drawn scores nearly tie: {line:?}"
                );
            }
            let routed = route(
                ops.as_mut(),
                &router_params(experts, top_k, renormalize),
                &shape,
                &x,
                &matrix,
                &factors,
            );
            let mut out_shape = leading.clone();
            out_shape.push(experts);
            assert_eq!(routed.shape, out_shape, "{label}");
            assert_close(
                &routed.weights,
                &reference.weights(&wide_x, &wide_matrix),
                1e-6,
                &label,
            );
            let (input_gradient, matrix_gradient) =
                reference.gradients(&wide_x, &wide_matrix, &wide(&factors));
            assert_close(
                &routed.input_gradient,
                &input_gradient,
                1e-5,
                &format!("{label} x"),
            );
            assert_close(
                &routed.matrix_gradient,
                &matrix_gradient,
                1e-5,
                &format!("{label} W"),
            );
            compared += 1;
        }
    }
    assert_eq!(compared, 5 * uses().len());
}

// ---------------------------------------------------------------------------------------
// The rules of the router
// ---------------------------------------------------------------------------------------

#[test]
fn every_position_gets_weights_that_are_shares_of_exactly_top_k_experts() {
    let mut ops = engine_ops(0);
    let mut lines = 0;
    for seed in 0..8 {
        for experts in [1, 2, 3, 5, 8] {
            for top_k in 1..=experts {
                for renormalize in [true, false] {
                    let (rows, width) = (9, 4);
                    // Scores up to about 40 in size: sharp shares, none below the smallest
                    // f32 number (that needs a distance of about 104 to the best score).
                    let x = draw(seed, "x", rows * width, 10.0);
                    let matrix = draw(seed, "matrix", width * experts, 1.0);
                    let factors = vec![1.0; rows * experts];
                    let routed = route(
                        ops.as_mut(),
                        &router_params(experts, top_k, renormalize),
                        &[rows, width],
                        &x,
                        &matrix,
                        &factors,
                    );
                    for (row, line) in routed.weights.chunks(experts).enumerate() {
                        let label = format!(
                            "seed {seed} experts {experts} top_k {top_k} renormalize \
                             {renormalize} row {row}: {line:?}"
                        );
                        assert!(line.iter().all(|weight| *weight >= 0.0), "{label}");
                        assert_eq!(
                            line.iter().filter(|weight| **weight > 0.0).count(),
                            top_k,
                            "{label}"
                        );
                        let total: f32 = line.iter().sum();
                        let rounding = (experts + 2) as f32 * f32::EPSILON;
                        if renormalize || top_k == experts {
                            assert!((total - 1.0).abs() <= rounding, "{label}: sum {total}");
                        } else {
                            // The top_k largest shares of all experts: at least top_k / experts.
                            let least = top_k as f32 / experts as f32;
                            assert!(total <= 1.0 + rounding, "{label}: sum {total}");
                            assert!(total >= least - rounding, "{label}: sum {total}");
                        }
                        lines += 1;
                    }
                }
            }
        }
    }
    assert!(lines > 2_500, "{lines}");
}

#[test]
fn of_equal_scores_the_expert_with_the_lower_number_is_kept() {
    let mut ops = engine_ops(0);
    // One feature of 1: the scores are the row of the matrix itself, exactly.
    let third = 1.0_f32 / 3.0;
    let cases: [(&[f32], usize, &[f32]); 7] = [
        (&[0.5, 0.5, 0.5, 0.5], 2, &[0.5, 0.5, 0.0, 0.0]),
        (&[0.5, 0.5, 0.5, 0.5], 3, &[third, third, third, 0.0]),
        (&[0.1, 0.7, 0.7, 0.7], 2, &[0.0, 0.5, 0.5, 0.0]),
        (&[0.7, 0.1, 0.7, 0.7], 1, &[1.0, 0.0, 0.0, 0.0]),
        (&[0.7, 0.1, 0.7, 0.7], 2, &[0.5, 0.0, 0.5, 0.0]),
        (&[1.0, 2.0, 2.0, 2.0], 3, &[0.0, third, third, third]),
        // Zeros of both signs are equal scores.
        (&[-0.0, 0.0, -1.0, -0.0], 1, &[1.0, 0.0, 0.0, 0.0]),
    ];
    for (row, top_k, expected) in cases {
        for renormalize in [true, false] {
            let routed = route(
                ops.as_mut(),
                &router_params(4, top_k, renormalize),
                &[1, 1],
                &[1.0],
                row,
                &[1.0; 4],
            );
            let chosen: Vec<bool> = routed.weights.iter().map(|weight| *weight > 0.0).collect();
            let wanted: Vec<bool> = expected.iter().map(|weight| *weight > 0.0).collect();
            assert_eq!(chosen, wanted, "{row:?} top_k {top_k}");
            if renormalize {
                assert_eq!(routed.weights, expected, "{row:?} top_k {top_k}");
            }
        }
    }
    // An input of zeros scores every expert 0: the first top_k are kept.
    let routed = route(
        ops.as_mut(),
        &router_params(4, 2, true),
        &[2, 3],
        &[0.0; 6],
        &draw(1, "matrix", 12, 1.0),
        &[1.0; 8],
    );
    assert_eq!(routed.weights, [0.5, 0.5, 0.0, 0.0, 0.5, 0.5, 0.0, 0.0]);
}

#[test]
fn keeping_every_expert_is_the_soft_mixture() {
    let mut ops = engine_ops(0);
    for seed in 0..5 {
        for (rows, width, experts) in [(5, 3, 2), (4, 6, 4), (3, 2, 7)] {
            let x = draw(seed, "x", rows * width, 2.0);
            let matrix = draw(seed, "matrix", width * experts, 1.0);
            let factors = draw(seed, "factors", rows * experts, 1.0);
            let label = format!("seed {seed} rows {rows} width {width} experts {experts}");
            let with = route(
                ops.as_mut(),
                &router_params(experts, experts, true),
                &[rows, width],
                &x,
                &matrix,
                &factors,
            );
            let without = route(
                ops.as_mut(),
                &router_params(experts, experts, false),
                &[rows, width],
                &x,
                &matrix,
                &factors,
            );
            assert_eq!(
                common::bits(&with.weights),
                common::bits(&without.weights),
                "{label}"
            );
            assert_eq!(
                common::bits(&with.matrix_gradient),
                common::bits(&without.matrix_gradient),
                "{label}"
            );
            // The softmax of the scores, as the engine computes it on its own.
            let input = ops.tensor_f32(&[rows, width], &x).unwrap();
            let weight = ops.tensor_f32(&[width, experts], &matrix).unwrap();
            let product = ops.matmul(input, weight).unwrap();
            let soft = ops.softmax(product, 1).unwrap();
            let soft = ops.read(soft).unwrap();
            for (one, other) in with.weights.iter().zip(&soft) {
                assert!(
                    (one - other).abs() <= 2.0 * f32::EPSILON,
                    "{label}: {one} {other}"
                );
            }
            // And as a plain second computation.
            let all = scores(&wide(&x), &wide(&matrix), rows, width, experts);
            let expected: Vec<f64> = all
                .chunks(experts)
                .flat_map(|line| line_weights(line, &vec![true; experts], true))
                .collect();
            assert_close(&with.weights, &expected, 1e-6, &label);
        }
    }
}

/// Runs a router of one expert and the expert weight on `expert`: returns the output, the
/// gradient of the sum of the output times `factors` with respect to the expert's output,
/// and the gradient with respect to the router's matrix.
fn one_expert(ops: &mut dyn Ops, x: &[f32], expert: &[f32], factors: &[f32]) -> [Vec<f32>; 3] {
    let (rows, width) = (x.len() / 3, 3);
    let mut router = layer("std.moe_router", &router_params(1, 1, true));
    let mut scale = layer("std.moe_scale", &[("expert", ParamValue::Int(1))]);
    let input = ops.tensor_f32(&[rows, width], x).unwrap();
    let start = ops.tensor_f32(&[width, 1], &[0.3, -2.0, 7.0]).unwrap();
    let matrix = ops.watch(start).unwrap();
    let start = ops.tensor_f32(&[rows, 2], expert).unwrap();
    let output = ops.watch(start).unwrap();
    let call = Forward {
        inputs: &Tensors::one("x", input),
        params: &Tensors::one("weight", matrix),
        training: true,
    };
    let weights = router.forward(ops, &call).unwrap().get("out").unwrap();
    let mut inputs = Tensors::one("x", output);
    inputs.insert("weights", weights);
    let call = Forward {
        inputs: &inputs,
        params: &Tensors::new(),
        training: true,
    };
    let scaled = scale.forward(ops, &call).unwrap().get("out").unwrap();
    let factors = ops.tensor_f32(&[rows, 2], factors).unwrap();
    let weighted = ops.mul(scaled, factors).unwrap();
    let total = ops.sum(weighted).unwrap();
    let gradients = ops.gradients(total, &[output, matrix]).unwrap();
    [
        ops.read(scaled).unwrap(),
        ops.read(gradients[0]).unwrap(),
        ops.read(gradients[1]).unwrap(),
    ]
}

#[test]
fn one_expert_is_the_identity() {
    let mut ops = engine_ops(0);
    for seed in 0..5 {
        let x = draw(seed, "x", 12, 100.0);
        let expert = draw(seed, "expert", 8, 1000.0);
        let factors = draw(seed, "factors", 8, 1.0);
        let [output, expert_gradient, matrix_gradient] =
            one_expert(ops.as_mut(), &x, &expert, &factors);
        assert_eq!(common::bits(&output), common::bits(&expert), "seed {seed}");
        assert_eq!(
            common::bits(&expert_gradient),
            common::bits(&factors),
            "seed {seed}"
        );
        assert!(
            matrix_gradient.iter().all(|value| *value == 0.0),
            "{matrix_gradient:?}"
        );
    }
    let routed = route(
        ops.as_mut(),
        &router_params(1, 1, false),
        &[4, 2],
        &[
            f32::MAX,
            -f32::MAX,
            f32::MAX,
            f32::MAX,
            3e38,
            1e-45,
            -7.0,
            2.0,
        ],
        &[1.0, 1.0],
        &[1.0; 4],
    );
    // A score that overflows has no weight to give: the second position is marked.
    assert_eq!(routed.weights[0], 1.0);
    assert!(routed.weights[1].is_nan());
    assert_eq!(&routed.weights[2..], [1.0, 1.0]);
}

#[test]
fn gradients_reach_only_the_scores_of_the_kept_experts_when_they_share_one() {
    let mut ops = engine_ops(0);
    // The matrix is the identity: the scores are the input itself, and the gradient with
    // respect to the input is the gradient with respect to the scores.
    let identity = [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0];
    let x = [0.3, -1.2, 2.0, 1.5, 0.4, -0.7];
    let factors = [0.9, -0.4, 0.2, -0.6, 0.8, 0.5];
    // Kept: experts 1 and 3 in the first row, 1 and 2 in the second.
    let routed = route(
        ops.as_mut(),
        &router_params(3, 2, true),
        &[2, 3],
        &x,
        &identity,
        &factors,
    );
    let unkept = [1, 5];
    for place in unkept {
        assert_eq!(routed.weights[place], 0.0);
        assert_eq!(
            routed.input_gradient[place], 0.0,
            "{:?}",
            routed.input_gradient
        );
    }
    assert!(
        (0..6)
            .filter(|p| !unkept.contains(p))
            .all(|p| routed.input_gradient[p] != 0.0)
    );

    // Without renormalize a kept weight is a share of all experts: the unkept score lowers
    // it, so its gradient is not zero.
    let routed = route(
        ops.as_mut(),
        &router_params(3, 2, false),
        &[2, 3],
        &x,
        &identity,
        &factors,
    );
    assert!(
        routed.input_gradient.iter().all(|value| *value != 0.0),
        "{routed:?}"
    );

    // With one kept expert that takes all the weight, nothing reaches the router.
    let routed = route(
        ops.as_mut(),
        &router_params(3, 1, true),
        &[2, 3],
        &x,
        &identity,
        &factors,
    );
    assert_eq!(routed.weights, [0.0, 0.0, 1.0, 1.0, 0.0, 0.0]);
    assert!(routed.input_gradient.iter().all(|value| *value == 0.0));
    assert!(routed.matrix_gradient.iter().all(|value| *value == 0.0));
    let routed = route(
        ops.as_mut(),
        &router_params(3, 1, false),
        &[2, 3],
        &x,
        &identity,
        &factors,
    );
    assert!(
        routed.input_gradient.iter().all(|value| *value != 0.0),
        "{routed:?}"
    );
}

#[test]
fn every_finite_score_gives_finite_weights_and_gradients() {
    let mut ops = engine_ops(0);
    let max = f32::MAX;
    let lines: [[f32; 4]; 8] = [
        [max, -max, 0.0, 1.0],
        [3e38, 3e38, -3e38, 1e-45],
        [-max, -max, -max, -max],
        [max, max, max, max],
        [1e30, -1e30, 1e30, 0.0],
        [-1e38, -1e38 + 1e31, -2e38, -3e38],
        [1e-45, -1e-45, 0.0, -0.0],
        [88.0, -88.0, 104.0, -104.0],
    ];
    let mut identity = [0.0; 16];
    for place in 0..4 {
        identity[place * 5] = 1.0;
    }
    let x: Vec<f32> = lines.iter().flatten().copied().collect();
    let factors = draw(3, "factors", x.len(), 1.0);
    for top_k in 1..=4 {
        for renormalize in [true, false] {
            let label = format!("top_k {top_k} renormalize {renormalize}");
            let routed = route(
                ops.as_mut(),
                &router_params(4, top_k, renormalize),
                &[lines.len(), 4],
                &x,
                &identity,
                &factors,
            );
            assert!(
                routed.weights.iter().all(|value| value.is_finite()),
                "{label}: {routed:?}"
            );
            assert!(
                routed.input_gradient.iter().all(|v| v.is_finite()),
                "{label}: {routed:?}"
            );
            let reference = Reference {
                rows: lines.len(),
                width: 4,
                experts: 4,
                top_k,
                renormalize,
            };
            let (wide_x, wide_identity) = (wide(&x), wide(&identity));
            assert_close(
                &routed.weights,
                &reference.weights(&wide_x, &wide_identity),
                1e-6,
                &label,
            );
            let (expected, _) = reference.gradients(&wide_x, &wide_identity, &wide(&factors));
            assert_close(&routed.input_gradient, &expected, 1e-6, &label);
        }
    }
    // A kept expert whose share lies below the smallest f32 number gets the weight 0, as its
    // exact weight rounds to: e^-200 is about 1.4e-87.
    let routed = route(
        ops.as_mut(),
        &router_params(2, 2, true),
        &[1, 1],
        &[1.0],
        &[0.0, -200.0],
        &[1.0; 2],
    );
    assert_eq!(routed.weights, [1.0, 0.0]);
}

#[test]
fn a_position_with_a_number_out_of_range_gets_nan_and_no_other_position_notices() {
    let mut ops = engine_ops(0);
    let (rows, width, experts) = (4, 3, 4);
    let x = draw(5, "x", rows * width, 1.0);
    let matrix = draw(5, "matrix", width * experts, 1.0);
    let factors = draw(5, "factors", rows * experts, 1.0);
    for top_k in [1, 2, 4] {
        let params = router_params(experts, top_k, true);
        let base = route(ops.as_mut(), &params, &[rows, width], &x, &matrix, &factors);
        for bad in [f32::INFINITY, f32::NEG_INFINITY, f32::NAN, f32::MAX] {
            let mut changed = x.clone();
            // Row 2: one feature out of range, or so large that its scores overflow.
            changed[2 * width + 1] = bad;
            if bad == f32::MAX {
                changed[2 * width] = f32::MAX;
                changed[2 * width + 2] = f32::MAX;
            }
            let found = route(
                ops.as_mut(),
                &params,
                &[rows, width],
                &changed,
                &matrix,
                &factors,
            );
            let label = format!("top_k {top_k}, {bad} in row 2");
            for row in 0..rows {
                let line = &found.weights[row * experts..(row + 1) * experts];
                let wanted = &base.weights[row * experts..(row + 1) * experts];
                if row == 2 {
                    let overflowed = bad != f32::MAX
                        || scores(&wide(&changed), &wide(&matrix), rows, width, experts)
                            [row * experts..(row + 1) * experts]
                            .iter()
                            .any(|score| score.abs() > f64::from(f32::MAX));
                    if overflowed {
                        assert!(line.iter().all(|value| value.is_nan()), "{label}: {line:?}");
                    }
                } else {
                    assert_eq!(
                        common::bits(line),
                        common::bits(wanted),
                        "{label} row {row}"
                    );
                    let gradient = &found.input_gradient[row * width..(row + 1) * width];
                    let wanted = &base.input_gradient[row * width..(row + 1) * width];
                    assert_eq!(
                        common::bits(gradient),
                        common::bits(wanted),
                        "{label} row {row}"
                    );
                }
            }
            // The gradient of the matrix stays finite: the number out of range never
            // entered a product.
            assert!(
                found.matrix_gradient.iter().all(|v| v.is_finite()),
                "{label}: {found:?}"
            );
        }
    }
}

#[test]
fn a_later_position_changes_no_earlier_weight_or_gradient() {
    let mut ops = engine_ops(0);
    let (sequences, length, width, experts) = (2, 4, 3, 3);
    let shape = [sequences, length, width];
    let x = draw(9, "x", sequences * length * width, 1.0);
    let matrix = draw(9, "matrix", width * experts, 1.0);
    // Only the first two positions count.
    let factors: Vec<f32> = draw(9, "factors", sequences * length * experts, 1.0)
        .into_iter()
        .enumerate()
        .map(|(place, value)| {
            if (place / experts) % length < 2 {
                value
            } else {
                0.0
            }
        })
        .collect();
    let early = |values: &[f32], per: usize| -> Vec<u32> {
        values
            .iter()
            .enumerate()
            .filter(|(place, _)| (place / per) % length < 2)
            .map(|(_, value)| value.to_bits())
            .collect()
    };
    for top_k in 1..=experts {
        let params = router_params(experts, top_k, top_k > 1);
        let base = route(ops.as_mut(), &params, &shape, &x, &matrix, &factors);
        for later in [
            f32::INFINITY,
            f32::NEG_INFINITY,
            f32::NAN,
            f32::MAX,
            -3e38,
            1e20,
            0.0,
        ] {
            let changed: Vec<f32> = x
                .iter()
                .enumerate()
                .map(|(place, value)| {
                    if (place / width) % length >= 2 {
                        later
                    } else {
                        *value
                    }
                })
                .collect();
            let found = route(ops.as_mut(), &params, &shape, &changed, &matrix, &factors);
            let label = format!("top_k {top_k}, later {later}");
            assert_eq!(
                early(&found.weights, experts),
                early(&base.weights, experts),
                "{label}"
            );
            assert_eq!(
                early(&found.input_gradient, width),
                early(&base.input_gradient, width),
                "{label}"
            );
            assert_eq!(
                common::bits(&found.matrix_gradient),
                common::bits(&base.matrix_gradient),
                "{label}"
            );
        }
    }
}

#[test]
fn equal_columns_give_a_gradient_of_zero_however_large_they_are() {
    // The weights depend only on differences of scores. Where the columns of W of the
    // experts that count are equal, x changes no weight, and its gradient is zero: also
    // when the columns are so large that W times the gradient of the scores overflows.
    // A name, the input, the matrix W, the factors of the loss, how many experts are
    // kept, whether their weights are renormalized, and the gradient of W.
    type Case = (&'static str, f32, Vec<f32>, Vec<f32>, usize, bool, Vec<f32>);
    let max = f32::MAX;
    let cases: [Case; 4] = [
        // Both kept, both scores 0, the loss 4 w1 - 4 w2: the gradient of the scores is
        // [2, -2].
        (
            "two at MAX",
            0.0,
            vec![max, max],
            vec![4.0, -4.0],
            2,
            true,
            vec![0.0, 0.0],
        ),
        // Scores 1e20 and 1e20, factors 1e20 and -1e20: the gradient of the scores is
        // [5e19, -5e19], that of W is x times it.
        (
            "two at 1e20",
            1.0,
            vec![1e20, 1e20],
            vec![1e20, -1e20],
            2,
            true,
            vec![5e19, -5e19],
        ),
        // Three experts, all kept, the middle one at -MAX: the two equal columns carry
        // the gradient, which cancels.
        (
            "three of both signs",
            0.0,
            vec![max, -max, max],
            vec![4.0, 0.0, -4.0],
            3,
            true,
            vec![0.0, 0.0, 0.0],
        ),
        // Of three equal scores the first two are kept; their columns are equal.
        (
            "two kept of three",
            0.0,
            vec![max, max, -max],
            vec![4.0, 0.0, -4.0],
            2,
            true,
            vec![0.0, 0.0, 0.0],
        ),
    ];
    let mut ops = engine_ops(0);
    for (label, x, matrix, factors, top_k, renormalize, matrix_gradient) in cases {
        let experts = matrix.len();
        let routed = route(
            ops.as_mut(),
            &router_params(experts, top_k, renormalize),
            &[1, 1],
            &[x],
            &matrix,
            &factors,
        );
        assert!(
            routed.weights.iter().all(|weight| weight.is_finite()),
            "{label}: {routed:?}"
        );
        assert_eq!(routed.input_gradient, [0.0], "{label}: {routed:?}");
        assert_close(
            &routed.matrix_gradient,
            &wide(&matrix_gradient),
            1e-6,
            label,
        );
    }
}

/// The sizes the scores of the grid take, from the smallest subnormal number to the
/// largest `f32`.
const SIZES: [f32; 14] = [
    1e-45,
    1e-40,
    1e-38,
    1e-20,
    1e-5,
    0.5,
    1.0,
    88.0,
    1e5,
    1e20,
    1e30,
    1e38,
    3e38,
    f32::MAX,
];

/// The neighbour of `value` one unit in the last place further from zero, or nearer to
/// zero where further is not finite.
fn neighbour(value: f32) -> f32 {
    let further = if value > 0.0 {
        value.next_up()
    } else {
        value.next_down()
    };
    if further.is_finite() {
        further
    } else if value > 0.0 {
        value.next_down()
    } else {
        value.next_up()
    }
}

/// Lines of scores of `experts` experts around `size`: all equal, of both signs; a unit in
/// the last place apart; spread over both signs; one far above the others; and of mixed
/// sizes down to the smallest subnormal number.
fn score_lines(size: f32, experts: usize) -> Vec<Vec<f32>> {
    let near = neighbour(size);
    let mixed = [size, 1.0, -size, 1e-45, 0.0, size / 3.0, -1.0, near];
    let mut above = vec![-size; experts];
    above[experts / 2] = size;
    vec![
        vec![size; experts],
        vec![-size; experts],
        (0..experts)
            .map(|m| match m % 3 {
                0 => size,
                1 => near,
                _ => size.next_down(),
            })
            .collect(),
        (0..experts)
            .map(|m| {
                let part = size / (1 + m / 2) as f32;
                if m % 2 == 0 { part } else { -part }
            })
            .collect(),
        above,
        (0..experts).map(|m| mixed[m % mixed.len()]).collect(),
    ]
}

#[test]
fn the_router_is_right_over_the_whole_range_of_finite_scores() {
    // Every line of scores is a row of W, and the rows of x pick them out exactly: the
    // rows of plus the identity give the lines, those of minus the identity their
    // negatives, and rows of zeros give scores that all tie. The gradient of x at a row
    // then sums every row of W against the gradient of that row's scores: equal columns,
    // columns a unit in the last place apart and columns near f32::MAX all meet.
    let mut lines: Vec<Vec<f32>> = Vec::new();
    let mut ops = engine_ops(0);
    let mut compared = 0usize;
    let mut overflowed = 0usize;
    for experts in [1, 2, 3, 5, 8] {
        lines.clear();
        for size in SIZES {
            lines.extend(score_lines(size, experts));
        }
        let width = lines.len();
        let matrix: Vec<f32> = lines.iter().flatten().copied().collect();
        let rows = 3 * width;
        let mut x = vec![0.0f32; rows * width];
        for line in 0..width {
            x[line * width + line] = 1.0;
            x[(width + line) * width + line] = -1.0;
        }
        // Factors up to 4 make the gradient of x pass f32::MAX for some rows near it.
        let factors = draw(17, "factors of the grid", rows * experts, 4.0);
        let (wide_x, wide_matrix, wide_factors) = (wide(&x), wide(&matrix), wide(&factors));
        for top_k in 1..=experts {
            for renormalize in [true, false] {
                let label = format!("{experts} experts, top_k {top_k}, renormalize {renormalize}");
                let reference = Reference {
                    rows,
                    width,
                    experts,
                    top_k,
                    renormalize,
                };
                let routed = route(
                    ops.as_mut(),
                    &router_params(experts, top_k, renormalize),
                    &[rows, width],
                    &x,
                    &matrix,
                    &factors,
                );
                // The weights: finite, right, and zero for every expert the rule does not
                // keep. The scores are exact, so the rule sees the same ties as here.
                let weights = reference.weights(&wide_x, &wide_matrix);
                assert_close(&routed.weights, &weights, 1e-6, &label);
                let all = scores(&wide_x, &wide_matrix, rows, width, experts);
                for (row, line) in all.chunks(experts).enumerate() {
                    for (m, keep) in kept(line, top_k).into_iter().enumerate() {
                        let found = routed.weights[row * experts + m];
                        assert!(found.is_finite() && found >= 0.0, "{label}: {found}");
                        if !keep {
                            assert_eq!(found, 0.0, "{label} row {row} expert {m}");
                        }
                    }
                }
                // The gradient of x, `sum over m of W_im g_m` with `g` the gradient of the
                // scores of the row. Since `g` adds up to zero, that is also the sum of
                // `(W_im - W_io) g_m` for any column `o`: taken from the column of the
                // largest score of the row, which is always kept, it keeps its digits in
                // f64 also near 1e38. Only the columns whose score has a gradient enter it,
                // and only they enter the bound: each `g_m` is known to a few units in the
                // last place of its size, times its distance from the origin. A column the
                // router does not use moves neither the sum nor the bound.
                let gradient = reference.score_gradients(&wide_x, &wide_matrix, &wide_factors);
                let shared = renormalize || top_k == experts;
                let everyone = Reference {
                    top_k: experts,
                    renormalize: true,
                    ..reference
                };
                let shares = everyone.weights(&wide_x, &wide_matrix);
                for row in 0..rows {
                    let g = &gradient[row * experts..(row + 1) * experts];
                    let w = &weights[row * experts..(row + 1) * experts];
                    let p = &shares[row * experts..(row + 1) * experts];
                    let c = &wide_factors[row * experts..(row + 1) * experts];
                    // The share that makes a score count: its weight where the kept experts
                    // share 1, its share of all experts as well otherwise.
                    let counted: Vec<f64> = (0..experts)
                        .map(|m| if shared { w[m] } else { w[m] + p[m] })
                        .collect();
                    let spread: f64 = (0..experts).map(|j| counted[j] * c[j].abs()).sum();
                    let sizes: Vec<f64> = (0..experts)
                        .map(|m| counted[m] * (c[m].abs() + spread))
                        .collect();
                    let line_of_row = &all[row * experts..(row + 1) * experts];
                    let origin = (0..experts).fold(0, |best, m| {
                        if line_of_row[m] > line_of_row[best] {
                            m
                        } else {
                            best
                        }
                    });
                    for (place, line) in lines.iter().enumerate() {
                        let centred: Vec<f64> = line
                            .iter()
                            .map(|value| f64::from(*value) - f64::from(line[origin]))
                            .collect();
                        let expected: f64 = (0..experts).map(|m| centred[m] * g[m]).sum();
                        // Below the normal range a gradient of a score is known to a few
                        // subnormal units: that, too, only for the columns that count.
                        let floor: f64 = (0..experts)
                            .filter(|&m| counted[m] > 0.0)
                            .map(|m| centred[m].abs() * 4.0 * 1.401_298_5e-45)
                            .sum();
                        let scale: f64 = (0..experts).map(|m| centred[m].abs() * sizes[m]).sum();
                        let found = routed.input_gradient[row * width + place];
                        let what = format!("{label}: row {row}, feature {place}, line {line:?}");
                        if expected.abs() > f64::from(f32::MAX) * (1.0 + 1e-5) {
                            // Beyond f32: the gradient overflows, with its sign.
                            assert!(
                                found.is_infinite()
                                    && f64::from(found).signum() == expected.signum(),
                                "{what}: {found}, exactly {expected}"
                            );
                            overflowed += 1;
                        } else {
                            assert!(
                                found.is_finite()
                                    || expected.abs() > f64::from(f32::MAX) * (1.0 - 1e-5),
                                "{what}: {found}, exactly {expected}"
                            );
                            assert!(
                                !found.is_finite()
                                    || (f64::from(found) - expected).abs()
                                        <= 1e-6 * scale + floor + 1e-37,
                                "{what}: {found}, exactly {expected}, scale {scale}"
                            );
                        }
                        compared += 1;
                    }
                }
                // The gradient of W: x times the gradient of the scores, summed over rows.
                let (_, matrix_gradient) =
                    reference.gradients(&wide_x, &wide_matrix, &wide_factors);
                for (place, expected) in matrix_gradient.iter().enumerate() {
                    let found = routed.matrix_gradient[place];
                    assert!(found.is_finite(), "{label}: W {place}: {found}");
                    assert!(
                        (f64::from(found) - expected).abs() <= 1e-5 * 4.0 + 1e-37,
                        "{label}: W {place}: {found}, exactly {expected}"
                    );
                }
            }
        }
    }
    // 5 numbers of experts, 19 uses of them, 84 lines as rows of W and 252 rows of x.
    assert_eq!(compared, 2 * 19 * 252 * 84);
    assert!(overflowed > 0);
}

#[test]
fn a_column_the_router_does_not_use_changes_no_gradient() {
    // One feature, x = -1, W = [1, 2, far]: the scores are [-1, -2, -far], and for a far
    // column the third expert has no share, kept or not. The first weight is then
    // p = 1 / (1 + e^x), its derivative by x is -p (1 - p), about -0.19661193, and the
    // gradient of W is x times that of the scores: [-p (1 - p), p (1 - p), 0]. None of it
    // depends on how far the third column lies, with top_k 2 or 3, with or without
    // renormalizing; with top_k 2 and renormalizing, not even for a column just behind.
    let p = 1.0 / (1.0 + (-1.0f64).exp());
    let slope = p * (1.0 - p);
    let factors = [1.0f32, 0.0, 0.0];
    for top_k in [2, 3] {
        for renormalize in [true, false] {
            let mut first: Option<Routed> = None;
            let mut columns = vec![1e10f32, 1e20, 1e30, f32::MAX];
            if top_k == 2 && renormalize {
                columns.push(3.0);
            }
            for far in columns {
                let mut ops = engine_ops(0);
                let routed = route(
                    ops.as_mut(),
                    &router_params(3, top_k, renormalize),
                    &[1, 1],
                    &[-1.0],
                    &[1.0, 2.0, far],
                    &factors,
                );
                let label = format!("top_k {top_k}, renormalize {renormalize}, far {far}");
                let found = f64::from(routed.input_gradient[0]);
                assert!(
                    (found + slope).abs() <= 1e-6 * slope,
                    "{label}: {found}, exactly {}",
                    -slope
                );
                for (place, wanted) in [-slope, slope].into_iter().enumerate() {
                    let found = f64::from(routed.matrix_gradient[place]);
                    assert!(
                        (found - wanted).abs() <= 1e-6 * slope,
                        "{label}: W {place} {found}, exactly {wanted}"
                    );
                }
                assert_eq!(routed.matrix_gradient[2], 0.0, "{label}");
                match &first {
                    None => first = Some(routed),
                    Some(first) => {
                        assert_eq!(
                            common::bits(&routed.input_gradient),
                            common::bits(&first.input_gradient),
                            "{label}"
                        );
                        assert_eq!(
                            common::bits(&routed.matrix_gradient),
                            common::bits(&first.matrix_gradient),
                            "{label}"
                        );
                    }
                }
            }
        }
    }
}
// ---------------------------------------------------------------------------------------
// The expert weight
// ---------------------------------------------------------------------------------------

/// Runs the expert weight for `expert` on `x` `[rows, width]` and `weights` `[rows,
/// experts]`; returns the output and the gradients of the sum of the output times `factors`
/// with respect to `x` and `weights`.
fn scale(
    ops: &mut dyn Ops,
    expert: usize,
    x: (&[usize], &[f32]),
    weights: (&[usize], &[f32]),
    factors: &[f32],
) -> [Vec<f32>; 3] {
    let mut layer = layer(
        "std.moe_scale",
        &[("expert", ParamValue::Int(expert as i64))],
    );
    let start = ops.tensor_f32(x.0, x.1).unwrap();
    let input = ops.watch(start).unwrap();
    let start = ops.tensor_f32(weights.0, weights.1).unwrap();
    let weight = ops.watch(start).unwrap();
    let mut inputs = Tensors::one("x", input);
    inputs.insert("weights", weight);
    let call = Forward {
        inputs: &inputs,
        params: &Tensors::new(),
        training: true,
    };
    let output = layer.forward(ops, &call).unwrap().get("out").unwrap();
    let factors = ops.tensor_f32(x.0, factors).unwrap();
    let weighted = ops.mul(output, factors).unwrap();
    let total = ops.sum(weighted).unwrap();
    let gradients = ops.gradients(total, &[input, weight]).unwrap();
    [
        ops.read(output).unwrap(),
        ops.read(gradients[0]).unwrap(),
        ops.read(gradients[1]).unwrap(),
    ]
}

#[test]
fn the_expert_weight_multiplies_by_its_column_as_a_second_computation_does() {
    let mut ops = engine_ops(0);
    for seed in 0..5 {
        for (leading, width, experts) in [(vec![4], 3, 2), (vec![2, 3], 5, 4), (vec![1], 1, 1)] {
            let rows: usize = leading.iter().product();
            let mut x_shape = leading.clone();
            x_shape.push(width);
            let mut w_shape = leading.clone();
            w_shape.push(experts);
            let x = draw(seed, "x", rows * width, 3.0);
            let weights = draw(seed, "weights", rows * experts, 1.0);
            let factors = draw(seed, "factors", rows * width, 1.0);
            for expert in 1..=experts {
                let label = format!("seed {seed} {x_shape:?} {w_shape:?} expert {expert}");
                let [output, x_gradient, w_gradient] = scale(
                    ops.as_mut(),
                    expert,
                    (&x_shape, &x),
                    (&w_shape, &weights),
                    &factors,
                );
                let mut expected = vec![0.0; rows * width];
                let mut expected_x = vec![0.0; rows * width];
                let mut expected_w = vec![0.0; rows * experts];
                for row in 0..rows {
                    let weight = f64::from(weights[row * experts + expert - 1]);
                    for place in 0..width {
                        let at = row * width + place;
                        expected[at] = weight * f64::from(x[at]);
                        expected_x[at] = weight * f64::from(factors[at]);
                        expected_w[row * experts + expert - 1] +=
                            f64::from(x[at]) * f64::from(factors[at]);
                    }
                }
                assert_close(&output, &expected, 1e-7, &label);
                assert_close(&x_gradient, &expected_x, 1e-7, &label);
                assert_close(&w_gradient, &expected_w, 1e-6, &label);
            }
        }
    }
}

#[test]
fn an_expert_of_weight_zero_adds_nothing_whatever_it_gives() {
    let mut ops = engine_ops(0);
    let x = [f32::INFINITY, f32::NAN, 2.0, f32::NEG_INFINITY, 1.0, -3.0];
    let weights = [0.0, 0.25, -0.0, 0.75, 0.5, 0.5];
    let factors = [1.0, -1.0, 0.5, 2.0, 1.0, 1.0];
    let [output, x_gradient, w_gradient] = scale(
        ops.as_mut(),
        1,
        (&[3, 2], &x),
        (&[3, 2], &weights),
        &factors,
    );
    // Rows 0 and 1 have the weight 0 (of either sign): their output is 0.
    assert!(output[..4].iter().all(|value| *value == 0.0), "{output:?}");
    assert_eq!(&output[4..], [0.5, -1.5]);
    assert!(
        x_gradient[..4].iter().all(|value| *value == 0.0),
        "{x_gradient:?}"
    );
    assert_eq!(&x_gradient[4..], [0.5, 0.5]);
    // The derivative with respect to a weight of 0 is the expert's output where it is
    // finite: row 1 gives 2 * 0.5 + 0 (minus infinity counts as 0).
    assert_eq!(w_gradient, [0.0, 0.0, 1.0, 0.0, -2.0, 0.0]);
}

// ---------------------------------------------------------------------------------------
// Refusals
// ---------------------------------------------------------------------------------------

/// The message of the refusal to build `id` with `params`, which has the code EL-API-216.
fn refusal(id: &str, params: &[(&str, ParamValue)]) -> String {
    let registry = standard_registry().unwrap();
    let error = registry
        .get(&id.into())
        .unwrap()
        .build_layer(&values(params))
        .err()
        .unwrap_or_else(|| panic!("{id} {params:?} was built"));
    assert_eq!(error.code(), "EL-API-216", "{error}");
    error.to_string()
}

#[test]
fn senseless_parameters_are_refused_when_the_block_is_built() {
    let int = ParamValue::Int;
    let router = |experts: i64, top_k: i64| vec![("experts", int(experts)), ("top_k", int(top_k))];
    for (params, words) in [
        (router(0, 1), "\"experts\" is 0"),
        (router(-3, 1), "\"experts\" is -3"),
        (router(4, 0), "\"top_k\" is 0"),
        (router(4, -1), "\"top_k\" is -1"),
        (
            router(4, 5),
            "\"top_k\" is 5, but the number of experts is 4",
        ),
        (
            router(1, 2),
            "\"top_k\" is 2, but the number of experts is 1",
        ),
        (router(1 << 25, 1), "at most 16777216 experts"),
    ] {
        let message = refusal("std.moe_router", &params);
        assert!(message.contains(words), "{message}");
        assert!(
            !message.contains('\\') && !message.contains(":/"),
            "{message}"
        );
    }
    for expert in [0, -2] {
        let message = refusal("std.moe_scale", &[("expert", int(expert))]);
        assert!(message.contains("\"expert\" is"), "{message}");
    }
    // A missing parameter or one of the wrong kind is refused before the block is built.
    let registry = standard_registry().unwrap();
    let block = registry.get(&"std.moe_router".into()).unwrap();
    let missing = block
        .build_layer(&values(&[("experts", int(2))]))
        .err()
        .unwrap();
    assert_eq!(missing.code(), "EL-API-214");
    let wrong = block
        .build_layer(&values(&[
            ("experts", int(2)),
            ("top_k", ParamValue::Float(1.5)),
        ]))
        .err()
        .unwrap();
    assert_eq!(wrong.code(), "EL-API-215");
}

fn features(shape: Vec<Dim>, dtype: DType) -> TensorType {
    TensorType { dtype, shape }
}

#[test]
fn inputs_of_the_wrong_shape_are_refused_with_what_does_not_fit() {
    let batch = || Dim::Symbol("batch".to_owned());
    let seq = || Dim::Symbol("seq".to_owned());
    let router = layer("std.moe_router", &router_params(3, 2, true));
    let ports = |pairs: Vec<(&str, TensorType)>| -> PortTypes {
        pairs
            .into_iter()
            .map(|(name, found)| (name.to_owned(), found))
            .collect()
    };
    let refused = [
        features(vec![], DType::F32),
        features(vec![batch(), Dim::Fixed(0)], DType::F32),
        features(vec![batch(), seq()], DType::F32),
        features(vec![batch(), Dim::Fixed(4)], DType::I64),
    ];
    for found in refused {
        let error = router
            .infer(&ports(vec![("x", found.clone())]))
            .unwrap_err();
        assert!(error.to_string().contains("\"x\""), "{found}: {error}");
    }
    let output = router
        .infer(&ports(vec![(
            "x",
            features(vec![batch(), seq(), Dim::Fixed(5)], DType::F32),
        )]))
        .unwrap();
    assert_eq!(output["out"].shape, [batch(), seq(), Dim::Fixed(3)]);

    let scale = layer("std.moe_scale", &[("expert", ParamValue::Int(3))]);
    let x = features(vec![batch(), seq(), Dim::Fixed(5)], DType::F32);
    for (weights, words) in [
        (
            features(vec![batch(), Dim::Fixed(3)], DType::F32),
            "same axes before the last",
        ),
        (
            features(vec![seq(), batch(), Dim::Fixed(3)], DType::F32),
            "same axes before the last",
        ),
        (
            features(vec![batch(), seq(), Dim::Fixed(2)], DType::F32),
            "the weights hold 2 experts",
        ),
        (
            features(vec![batch(), seq(), seq()], DType::F32),
            "needs a fixed length",
        ),
        (
            features(vec![batch(), seq(), Dim::Fixed(3)], DType::I64),
            "holds i64 values",
        ),
    ] {
        let error = scale.infer(&ports(vec![("x", x.clone()), ("weights", weights.clone())]));
        let message = error.unwrap_err().to_string();
        assert!(message.contains(words), "{weights}: {message}");
    }
    let fits = features(vec![batch(), seq(), Dim::Fixed(3)], DType::F32);
    let output = scale
        .infer(&ports(vec![("x", x.clone()), ("weights", fits)]))
        .unwrap();
    assert_eq!(output["out"], x);

    // At run time a call whose tensors do not fit is refused as well, not broadcast.
    let mut ops = engine_ops(0);
    let mut scale = layer("std.moe_scale", &[("expert", ParamValue::Int(1))]);
    let x = ops.tensor_f32(&[4, 2], &[1.0; 8]).unwrap();
    let weights = ops.tensor_f32(&[1, 3], &[1.0; 3]).unwrap();
    let mut inputs = Tensors::one("x", x);
    inputs.insert("weights", weights);
    let call = Forward {
        inputs: &inputs,
        params: &Tensors::new(),
        training: false,
    };
    let error = scale.forward(ops.as_mut(), &call).err().unwrap();
    assert!(
        error.to_string().contains("same axes before the last"),
        "{error}"
    );
}

#[test]
fn a_graph_that_asks_for_an_expert_the_router_does_not_have_is_refused_when_compiled() {
    let mut graph = moe_task::mixture(3, 2, true);
    for node in &mut graph.nodes {
        if node.id.as_str() == "scale3" {
            node.params.insert("expert".to_owned(), ParamValue::Int(4));
        }
    }
    let setup = moe_task::setup(graph, 0, 10, 0.01);
    let error = setup.compile(DeviceChoice::Cpu).err().unwrap();
    let message = error.to_string();
    assert!(
        message.contains("scale3") && message.contains("\"expert\" is 4"),
        "{message}"
    );
}

// ---------------------------------------------------------------------------------------
// Sessions: save and load, limits
// ---------------------------------------------------------------------------------------

/// The batch of the step `step`: 30 examples of the training set, in turn.
fn step_batch(examples: &[Example], step: usize) -> easylabs_api::Batch {
    let size = 30;
    let start = (step * size) % examples.len();
    let chosen: Vec<Example> = (0..size)
        .map(|place| examples[(start + place) % examples.len()].clone())
        .collect();
    moe_task::batch(&chosen)
}

fn train_steps(
    session: &mut dyn Session,
    examples: &[Example],
    steps: std::ops::Range<usize>,
) -> Vec<u32> {
    let reports: Vec<_> = steps
        .map(|step| session.train_step(&step_batch(examples, step)).unwrap())
        .collect();
    loss_bits(&reports)
}

#[test]
fn a_saved_and_loaded_mixture_continues_bit_for_bit() {
    let scratch = Scratch::new("moe-continue");
    let examples = moe_task::examples(3, "train", 120);
    for (top_k, renormalize) in [(3, true), (2, true), (1, false)] {
        let make = || moe_task::setup(moe_task::mixture(3, top_k, renormalize), 11, 12, 0.05);
        let mut whole = make().cpu();
        let losses = train_steps(whole.as_mut(), &examples, 0..12);
        let expected = saved_bytes(whole.as_ref(), &scratch, &format!("whole-{top_k}"));

        let mut started = make().cpu();
        let before = train_steps(started.as_mut(), &examples, 0..5);
        let path = scratch.file(&format!("checkpoint-{top_k}"));
        started.save(&path).unwrap();
        drop(started);
        let mut continued = make().cpu();
        continued.load(checked(&path)).unwrap();
        let after = train_steps(continued.as_mut(), &examples, 5..12);
        assert_eq!(before, losses[..5], "top_k {top_k}");
        assert_eq!(after, losses[5..], "top_k {top_k}");
        assert!(
            expected == saved_bytes(continued.as_ref(), &scratch, &format!("continued-{top_k}")),
            "top_k {top_k}: the continued run ends with other weights or optimizer state"
        );
    }
}

#[test]
fn the_tensor_limit_holds_for_the_router_matrix_and_its_ranking() {
    // The router matrix [6, 3] takes 72 bytes, the largest trainable tensor of the model.
    let mut setup = moe_task::setup(moe_task::mixture(3, 2, true), 0, 10, 0.05);
    setup.engine = BurnEngine::new().with_tensor_limit(71);
    let error = setup.compile(DeviceChoice::Cpu).err().unwrap();
    assert!(
        error.to_string().contains("bytes a tensor may take"),
        "{error}"
    );

    // 1 000 bytes hold the matrices, a batch of 30 examples (720 bytes) and every result
    // of a step but the ranking of the router, [30, 3, 3] numbers of 4 bytes: 1 080 bytes
    // in the soft mixture, which ranks nothing, but refused with top_k 2.
    let examples = moe_task::examples(0, "train", 30);
    for (top_k, fits) in [(3, true), (2, false)] {
        let mut setup = moe_task::setup(moe_task::mixture(3, top_k, true), 0, 10, 0.05);
        setup.engine = BurnEngine::new().with_tensor_limit(1_000);
        let mut session = setup.compile(DeviceChoice::Cpu).unwrap();
        let step = session.train_step(&moe_task::batch(&examples));
        match fits {
            true => assert!(step.is_ok(), "top_k {top_k}: {step:?}"),
            false => {
                let message = step.err().unwrap().to_string();
                assert!(message.contains("bytes a tensor may take"), "{message}");
                assert_eq!(session.steps_done(), 0);
            }
        }
    }

    // The same holds for the operations a router calls on its own.
    let mut ops = BurnEngine::new()
        .with_tensor_limit(20_000)
        .ops(DeviceChoice::Cpu, 0)
        .unwrap();
    let mut router = layer("std.moe_router", &router_params(10, 3, true));
    let x = ops.tensor_f32(&[100, 2], &[0.5; 200]).unwrap();
    let weight = ops.tensor_f32(&[2, 10], &[0.1; 20]).unwrap();
    let call = Forward {
        inputs: &Tensors::one("x", x),
        params: &Tensors::one("weight", weight),
        training: false,
    };
    let error = router.forward(ops.as_mut(), &call).err().unwrap();
    assert!(
        error.to_string().contains("bytes a tensor may take"),
        "{error}"
    );
}
