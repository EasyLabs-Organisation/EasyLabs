//! Helpers for the tests of training on preference pairs: pairs drawn at random, a small
//! language model whose every step a second computation in `f64` can follow, forward and
//! backward, and that second computation.

use super::lora::Tensors;
use easylabs_api::{EngineError, Generator, PreferencePair};
use easylabs_ir::Graph;
use std::collections::BTreeMap;

/// A pair of these token ids.
pub fn pair(prompt: &[i64], chosen: &[i64], rejected: &[i64]) -> PreferencePair {
    PreferencePair {
        prompt: prompt.to_vec(),
        chosen: chosen.to_vec(),
        rejected: rejected.to_vec(),
    }
}

/// `count` pairs over `vocabulary` tokens: prompts of 1 to `prompt` tokens, answers of 1
/// to `answer` tokens, the two answers of a pair different.
pub fn random_pairs(
    seed: u64,
    count: usize,
    vocabulary: usize,
    prompt: usize,
    answer: usize,
) -> Vec<PreferencePair> {
    let mut generator = Generator::for_name(seed, "pairs");
    let mut draw = |most: usize| 1 + (generator.next_u64() % most as u64) as usize;
    let mut tokens = Generator::for_name(seed, "tokens");
    let mut sequence = |length: usize| -> Vec<i64> {
        (0..length)
            .map(|_| (tokens.next_u64() % vocabulary as u64) as i64)
            .collect()
    };
    (0..count)
        .map(|_| {
            let (p, c, r) = (draw(prompt), draw(answer), draw(answer));
            let prompt = sequence(p);
            let chosen = sequence(c);
            let mut rejected = sequence(r);
            if rejected == chosen {
                rejected[0] = (rejected[0] + 1) % vocabulary as i64;
            }
            PreferencePair {
                prompt,
                chosen,
                rejected,
            }
        })
        .collect()
}

/// A language model in which every position computes on its own: token table, a gated
/// feed-forward layer and an output head with bias. The second computation below follows
/// it exactly.
pub fn gated_model(vocabulary: usize, width: usize, hidden: usize, context: usize) -> Graph {
    let text = format!(
        r#"{{
  "schema_version": 1,
  "name": "gated-language-model",
  "nodes": [
    {{ "id": "ids", "block": "std.input_ids", "params": {{ "vocab": {vocabulary}, "context": {context} }} }},
    {{ "id": "emb", "block": "std.embedding", "inputs": {{ "x": {{ "node": "ids", "port": "out" }} }},
      "params": {{ "vocab": {vocabulary}, "width": {width} }} }},
    {{ "id": "ff", "block": "std.swiglu", "inputs": {{ "x": {{ "node": "emb", "port": "out" }} }},
      "params": {{ "hidden": {hidden} }} }},
    {{ "id": "out", "block": "std.head", "inputs": {{ "x": {{ "node": "ff", "port": "out" }} }},
      "params": {{ "vocab": {vocabulary} }} }}
  ],
  "outputs": [ {{ "node": "out", "port": "out" }} ]
}}"#
    );
    Graph::from_json(text.as_bytes()).unwrap()
}

/// The tensors of [`gated_model`] in `f64`, by name.
pub type Weights = BTreeMap<String, Vec<f64>>;

/// The tensors as numbers of `f64`.
pub fn widened(tensors: &Tensors) -> Weights {
    tensors
        .iter()
        .map(|(name, (_, values))| {
            (
                name.clone(),
                values.iter().copied().map(f64::from).collect(),
            )
        })
        .collect()
}

/// The sizes of [`gated_model`].
#[derive(Debug, Clone, Copy)]
pub struct Sizes {
    pub vocabulary: usize,
    pub width: usize,
    pub hidden: usize,
}

fn sigmoid(x: f64) -> f64 {
    if x >= 0.0 {
        1.0 / (1.0 + (-x).exp())
    } else {
        let e = x.exp();
        e / (1.0 + e)
    }
}

/// `ln(1 + e^x)` without overflow.
fn softplus(x: f64) -> f64 {
    if x > 0.0 {
        x + (-x).exp().ln_1p()
    } else {
        x.exp().ln_1p()
    }
}

/// What one position of the model computed, kept for the way back.
struct Position {
    token: usize,
    gate: Vec<f64>,
    up: Vec<f64>,
    mixed: Vec<f64>,
    features: Vec<f64>,
    shares: Vec<f64>,
}

/// The second computation of [`gated_model`] in `f64`.
pub struct Second<'a> {
    pub sizes: Sizes,
    pub weights: &'a Weights,
}

impl Second<'_> {
    fn w(&self, name: &str) -> &[f64] {
        &self.weights[name]
    }

    /// The forward pass of one position whose token is `token`.
    fn position(&self, token: usize) -> Position {
        let Sizes {
            vocabulary,
            width,
            hidden,
        } = self.sizes;
        let embedding = &self.w("emb/weight")[token * width..(token + 1) * width];
        let (gate_w, up_w, down_w) = (self.w("ff/gate"), self.w("ff/up"), self.w("ff/down"));
        let mut gate = vec![0.0; hidden];
        let mut up = vec![0.0; hidden];
        for (h, (gate_h, up_h)) in gate.iter_mut().zip(up.iter_mut()).enumerate() {
            for (w, value) in embedding.iter().enumerate() {
                *gate_h += value * gate_w[w * hidden + h];
                *up_h += value * up_w[w * hidden + h];
            }
        }
        let mixed: Vec<f64> = gate
            .iter()
            .zip(&up)
            .map(|(g, u)| g * sigmoid(*g) * u)
            .collect();
        let mut features = vec![0.0; width];
        for (w, feature) in features.iter_mut().enumerate() {
            for (h, m) in mixed.iter().enumerate() {
                *feature += m * down_w[h * width + w];
            }
        }
        let (head, bias) = (self.w("out/weight"), self.w("out/bias"));
        let scores: Vec<f64> = bias
            .iter()
            .enumerate()
            .map(|(v, b)| {
                b + features
                    .iter()
                    .enumerate()
                    .map(|(w, f)| f * head[w * vocabulary + v])
                    .sum::<f64>()
            })
            .collect();
        let largest = scores.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        let total: f64 = scores.iter().map(|s| (s - largest).exp()).sum();
        let shares = scores.iter().map(|s| (s - largest).exp() / total).collect();
        Position {
            token,
            gate,
            up,
            mixed,
            features,
            shares,
        }
    }

    /// Adds to `gradient` the derivative of a loss that has `scores_gradient` as its
    /// derivative with respect to the scores of `position`.
    fn back(&self, position: &Position, scores_gradient: &[f64], gradient: &mut Weights) {
        let Sizes {
            vocabulary,
            width,
            hidden,
        } = self.sizes;
        let head = self.w("out/weight");
        let mut features = vec![0.0; width];
        let head_gradient = gradient.get_mut("out/weight").unwrap();
        for (w, feature) in features.iter_mut().enumerate() {
            for (v, slope) in scores_gradient.iter().enumerate() {
                head_gradient[w * vocabulary + v] += position.features[w] * slope;
                *feature += head[w * vocabulary + v] * slope;
            }
        }
        let bias_gradient = gradient.get_mut("out/bias").unwrap();
        for (bias, slope) in bias_gradient.iter_mut().zip(scores_gradient) {
            *bias += slope;
        }
        let down = self.w("ff/down");
        let mut mixed = vec![0.0; hidden];
        let down_gradient = gradient.get_mut("ff/down").unwrap();
        for (h, m) in mixed.iter_mut().enumerate() {
            for (w, feature) in features.iter().enumerate() {
                down_gradient[h * width + w] += position.mixed[h] * feature;
                *m += down[h * width + w] * feature;
            }
        }
        let (gate_w, up_w) = (self.w("ff/gate"), self.w("ff/up"));
        let token = position.token;
        let embedding = &self.w("emb/weight")[token * width..(token + 1) * width];
        let mut table = vec![0.0; width];
        let steps = position.gate.iter().zip(&position.up).zip(&mixed);
        for (h, ((g, u), m)) in steps.enumerate() {
            let s = sigmoid(*g);
            let silu = g * s;
            let gate = m * u * s * (1.0 + g * (1.0 - s));
            let up = m * silu;
            for (w, (e, t)) in embedding.iter().zip(table.iter_mut()).enumerate() {
                gradient.get_mut("ff/gate").unwrap()[w * hidden + h] += e * gate;
                gradient.get_mut("ff/up").unwrap()[w * hidden + h] += e * up;
                *t += gate_w[w * hidden + h] * gate + up_w[w * hidden + h] * up;
            }
        }
        let rows = gradient.get_mut("emb/weight").unwrap();
        for (row, t) in rows[token * width..(token + 1) * width]
            .iter_mut()
            .zip(&table)
        {
            *row += t;
        }
    }

    /// The positions of `prompt` followed by `answer` that count: every position whose next
    /// token belongs to the answer, with that token.
    fn counted(prompt: &[i64], answer: &[i64]) -> Vec<(usize, usize)> {
        let sequence: Vec<usize> = prompt.iter().chain(answer).map(|t| *t as usize).collect();
        (prompt.len() - 1..sequence.len() - 1)
            .map(|j| (sequence[j], sequence[j + 1]))
            .collect()
    }

    /// `log p(answer | prompt)`.
    pub fn log_prob(&self, prompt: &[i64], answer: &[i64]) -> f64 {
        Self::counted(prompt, answer)
            .into_iter()
            .map(|(token, next)| self.position(token).shares[next].ln())
            .sum()
    }

    /// `log p(chosen | prompt)` and `log p(rejected | prompt)` of every pair.
    pub fn log_probs(&self, pairs: &[PreferencePair]) -> Vec<(f64, f64)> {
        pairs
            .iter()
            .map(|pair| {
                (
                    self.log_prob(&pair.prompt, &pair.chosen),
                    self.log_prob(&pair.prompt, &pair.rejected),
                )
            })
            .collect()
    }

    /// The loss of Direct Preference Optimization over `pairs` with the reference
    /// log-probabilities `reference`, and its gradient with respect to every tensor.
    pub fn loss(
        &self,
        pairs: &[PreferencePair],
        reference: &[(f64, f64)],
        beta: f64,
    ) -> (f64, Weights) {
        let mut gradient: Weights = self
            .weights
            .iter()
            .map(|(name, values)| (name.clone(), vec![0.0; values.len()]))
            .collect();
        let count = pairs.len() as f64;
        let mut loss = 0.0;
        for (pair, (chosen_reference, rejected_reference)) in pairs.iter().zip(reference) {
            let chosen = self.log_prob(&pair.prompt, &pair.chosen);
            let rejected = self.log_prob(&pair.prompt, &pair.rejected);
            let z = beta * ((chosen - chosen_reference) - (rejected - rejected_reference));
            loss += softplus(-z) / count;
            let slope = -sigmoid(-z) * beta / count;
            for (answer, sign) in [(&pair.chosen, 1.0), (&pair.rejected, -1.0)] {
                for (token, next) in Self::counted(&pair.prompt, answer) {
                    let position = self.position(token);
                    let scores: Vec<f64> = (0..self.sizes.vocabulary)
                        .map(|v| {
                            let picked = if v == next { 1.0 } else { 0.0 };
                            sign * slope * (picked - position.shares[v])
                        })
                        .collect();
                    self.back(&position, &scores, &mut gradient);
                }
            }
        }
        (loss, gradient)
    }
}

/// Requires `error` to be of the kind `api` of the interface, with the code `engine` of the
/// engine at the end of its message.
pub fn refused_with(error: &EngineError, api: &str, engine: &str) {
    super::lora::refused_with(error, api, engine);
}
