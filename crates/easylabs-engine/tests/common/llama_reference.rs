//! A second computation of a model built like Llama, written down from its published
//! definition with plain loops in `f64`: the weights under the names of the transformers
//! library and in its layout, every linear matrix `[outputs, inputs]`, the rotation of the
//! two halves of a head, query head `h` reading key and value head `h / (heads / kv_heads)`.
//! It shares no code with the engine.

use easylabs_engine::LlamaShape;
use std::collections::BTreeMap;

/// Weights by their published names, decoded to `f32`.
pub type Published = BTreeMap<String, Vec<f32>>;

/// `matrix · x` for a matrix stored as `[outputs, inputs]`.
fn linear(x: &[f64], matrix: &[f32], outputs: usize) -> Vec<f64> {
    let inputs = x.len();
    assert_eq!(matrix.len(), outputs * inputs);
    (0..outputs)
        .map(|output| {
            let row = &matrix[output * inputs..(output + 1) * inputs];
            row.iter()
                .zip(x)
                .map(|(weight, value)| f64::from(*weight) * value)
                .sum()
        })
        .collect()
}

/// RMSNorm of one position.
fn rms_norm(x: &[f64], gain: &[f32], epsilon: f64) -> Vec<f64> {
    let mean_square = x.iter().map(|value| value * value).sum::<f64>() / x.len() as f64;
    let scale = 1.0 / (mean_square + epsilon).sqrt();
    x.iter()
        .zip(gain)
        .map(|(value, gain)| value * scale * f64::from(*gain))
        .collect()
}

/// Rotates every head of width `head` in `x` for `position`: feature `i` of the first half
/// is paired with feature `i` of the second half.
fn rotate(x: &mut [f64], head: usize, position: usize, theta: f64) {
    let half = head / 2;
    for start in (0..x.len()).step_by(head) {
        for i in 0..half {
            let frequency = theta.powf(-((2 * i) as f64) / head as f64);
            let (sin, cos) = (position as f64 * frequency).sin_cos();
            let (first, second) = (x[start + i], x[start + i + half]);
            x[start + i] = first * cos - second * sin;
            x[start + i + half] = second * cos + first * sin;
        }
    }
}

/// The scores of the model for every token of the vocabulary after every position of
/// `ids`: one row of `shape.vocab` numbers per position.
pub fn logits(weights: &Published, shape: &LlamaShape, ids: &[usize]) -> Vec<Vec<f64>> {
    let get = |name: &str| -> &[f32] {
        weights
            .get(name)
            .unwrap_or_else(|| panic!("the weights hold no \"{name}\""))
    };
    let (width, heads, kv_heads) = (shape.width, shape.heads, shape.kv_heads);
    let head = width / heads;
    let shared = head * kv_heads;
    let per_group = heads / kv_heads;
    let table = get("model.embed_tokens.weight");
    let mut stream: Vec<Vec<f64>> = ids
        .iter()
        .map(|id| {
            table[id * width..(id + 1) * width]
                .iter()
                .map(|value| f64::from(*value))
                .collect()
        })
        .collect();
    let with_bias = |mut values: Vec<f64>, name: &str| {
        if shape.attention_bias {
            for (value, bias) in values.iter_mut().zip(get(name)) {
                *value += f64::from(*bias);
            }
        }
        values
    };
    for layer in 0..shape.layers {
        let name = |part: &str| format!("model.layers.{layer}.{part}");
        let normed: Vec<Vec<f64>> = stream
            .iter()
            .map(|x| rms_norm(x, get(&name("input_layernorm.weight")), shape.epsilon))
            .collect();
        let project = |matrix: &str, bias: &str, outputs: usize, rotated: bool| {
            normed
                .iter()
                .enumerate()
                .map(|(position, x)| {
                    let projected = linear(x, get(&name(matrix)), outputs);
                    let mut projected = with_bias(projected, &name(bias));
                    if rotated {
                        rotate(&mut projected, head, position, shape.theta);
                    }
                    projected
                })
                .collect::<Vec<_>>()
        };
        let queries = project(
            "self_attn.q_proj.weight",
            "self_attn.q_proj.bias",
            width,
            true,
        );
        let keys = project(
            "self_attn.k_proj.weight",
            "self_attn.k_proj.bias",
            shared,
            true,
        );
        let values = project(
            "self_attn.v_proj.weight",
            "self_attn.v_proj.bias",
            shared,
            false,
        );
        for position in 0..ids.len() {
            let mut joined = vec![0.0; width];
            for query_head in 0..heads {
                let group = query_head / per_group;
                let query = &queries[position][query_head * head..(query_head + 1) * head];
                let scores: Vec<f64> = (0..=position)
                    .map(|earlier| {
                        let key = &keys[earlier][group * head..(group + 1) * head];
                        query.iter().zip(key).map(|(q, k)| q * k).sum::<f64>()
                            / (head as f64).sqrt()
                    })
                    .collect();
                let largest = scores.iter().copied().fold(f64::NEG_INFINITY, f64::max);
                let powers: Vec<f64> = scores.iter().map(|score| (score - largest).exp()).collect();
                let total: f64 = powers.iter().sum();
                for (earlier, power) in powers.iter().enumerate() {
                    let value = &values[earlier][group * head..(group + 1) * head];
                    for (feature, number) in value.iter().enumerate() {
                        joined[query_head * head + feature] += power / total * number;
                    }
                }
            }
            let out = linear(&joined, get(&name("self_attn.o_proj.weight")), width);
            for (value, added) in stream[position].iter_mut().zip(out) {
                *value += added;
            }
        }
        for x in &mut stream {
            let normed = rms_norm(
                x,
                get(&name("post_attention_layernorm.weight")),
                shape.epsilon,
            );
            let gate = linear(&normed, get(&name("mlp.gate_proj.weight")), shape.hidden);
            let up = linear(&normed, get(&name("mlp.up_proj.weight")), shape.hidden);
            let gated: Vec<f64> = gate
                .iter()
                .zip(&up)
                .map(|(gate, up)| gate / (1.0 + (-gate).exp()) * up)
                .collect();
            let down = linear(&gated, get(&name("mlp.down_proj.weight")), width);
            for (value, added) in x.iter_mut().zip(down) {
                *value += added;
            }
        }
    }
    let head_matrix = if shape.tied {
        table
    } else {
        get("lm_head.weight")
    };
    stream
        .iter()
        .map(|x| {
            let normed = rms_norm(x, get("model.norm.weight"), shape.epsilon);
            linear(&normed, head_matrix, shape.vocab)
        })
        .collect()
}
