//! Training on preference pairs with Direct Preference Optimization (DPO).
//!
//! A pair is a prompt `x` with a chosen answer `y+` and a rejected answer `y-`. With
//! `log p(y|x)` the sum of the log-probabilities of the tokens of `y`, each given `x` and
//! the tokens of `y` before it, the loss of a pair is
//!
//! `-log sigmoid(z)`, `z = beta * ((log p(y+|x) - log p_ref(y+|x)) - (log p(y-|x) - log p_ref(y-|x)))`
//!
//! and the loss of a step the mean over its pairs. The reference `p_ref` is the model as it
//! was when the run started. Its log-probabilities depend on the pairs and that model only,
//! so they are computed once before the first step ([`BurnSession::reference_of`]) and
//! handed to every step: the run keeps no second copy of the model.
//!
//! The two sequences of a pair, prompt and answer, are rows of one batch: the chosen
//! answers first, then the rejected ones. Row `s` of length `n` is fed as `s[0..n-1]`, and
//! the scores at position `j` are compared with `s[j+1]`. Only the positions whose next
//! token belongs to the answer count; the prompt and the filling after a shorter row do
//! not. The rows are filled at their end with the token 0, which the model only sees after
//! every position that counts, so it changes nothing in a model whose scores at a position
//! depend on that position and those before it.
//!
//! The loss is computed without leaving the range of `f32`: `-log sigmoid(z)` is the
//! negative logarithm of the first of the two shares `softmax([z, 0])`, taken from a
//! logarithm of a softmax, which subtracts the larger score first. `z` is held to
//! `[-LIMIT, LIMIT]`, so that a very large `beta` or margin gives a large, finite loss
//! instead of an infinite one; a value that is not a number stays one. The mean over the
//! pairs is taken as `s + mean(loss - s)` with `s` the smallest loss of the step, held
//! out of the derivatives: the same number and the same derivative in exact arithmetic,
//! as exact as the losses are large, and exactly `ln 2` where every `z` is 0 and every
//! loss is `ln 2`.
//!
//! The reference and an evaluation run the model as outside training, a step runs it in
//! training. For a model whose blocks compute the same in and outside training, the two
//! are the same function: at the start every `z` of a step is 0 and its loss exactly
//! `ln 2`. A block that draws random numbers in training (dropout) makes a step see
//! `log p_drop`, a random number, against the reference `log p_ref` of the whole model. At
//! the start, `z` of a pair is
//!
//! `beta * ((log p_drop(y+) - log p_ref(y+)) - (log p_drop(y-) - log p_ref(y-)))`,
//!
//! not 0, and the loss of the first step is not `ln 2`. That is the
//! usual choice of DPO with dropout: the reference is the model as it judges, without
//! randomness, so it is one number per answer, the same for every grouping of the pairs
//! and every seed, and it draws none of the random numbers of the run. An evaluation at
//! the start still gives exactly `ln 2`. A block that drew random numbers outside training
//! too would make the reference depend on the grouping, which the engine cannot see. The
//! standard blocks draw no random numbers in a forward pass at all; blocks of their own
//! may.

use super::{BurnSession, Parameter, engine_failed, publish};
use crate::{
    checkpoint::reference as reference_file,
    error::{CheckpointError, ParameterError, PreferenceError},
    fingerprint::STANDARD_BLOCKS_REVISION,
    ops::{guarded, transfer},
    tensor::Budget,
};
use easylabs_api::{
    Batch, BlockError, EngineError, GraphPlan, HostTensor, Ops, OpsError, PairReference, PortTypes,
    PreferenceEvaluation, PreferenceMeasures, PreferencePair, PreferenceReference,
    PreferenceStepReport, RewardMeasures, TensorHandle,
};
use easylabs_ir::{
    DType, Dim, Graph, ParamValue, PreferenceSpec, VerifiedFile, Written, fingerprint,
    fingerprint_json,
};
use serde_json::{Value, json};
use std::path::Path;

/// The largest size `z` takes in the loss. A larger `z` changes the loss by less than `f32`
/// can tell (above) or makes it larger than any sensible loss (below), and the sum over
/// the pairs of a step stays finite for up to 3 * 10^8 pairs.
pub(super) const LIMIT: f32 = 1e30;

/// The block whose token input reads token ids in the standard blocks.
const INPUT_IDS: &str = "std.input_ids";

/// What makes a graph a language model that pairs can be scored with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct LanguageModel {
    /// The batch field of the token ids.
    pub field: String,
    /// The number of tokens the model knows: the length of the last axis of its scores, and
    /// the vocabulary of a token input if that is smaller.
    pub vocabulary: usize,
    /// The longest sequence the model reads, if the graph says.
    pub context: Option<usize>,
    /// The number of sequences the graph reads at once, if it is fixed.
    pub rows: Option<usize>,
    /// The length of every sequence, if it is fixed.
    pub length: Option<usize>,
}

/// Whether the graph of `plan` is a language model, and what pairs have to fit, or why it
/// is none, as the rest of a sentence.
///
/// It reads exactly one batch field, token ids of shape `[rows, length]`, and its first
/// output has the shape `[rows, length, vocabulary]` with a fixed vocabulary. A token input
/// of the standard blocks on that field adds its vocabulary and context.
pub(crate) fn language_model(
    plan: &GraphPlan,
    graph: &Graph,
    batch: &PortTypes,
) -> Result<LanguageModel, String> {
    let mut fields = plan.batch_fields.iter();
    let (Some(field), None) = (fields.next(), fields.next()) else {
        return Err(format!(
            "the graph reads {} batch fields, a language model reads one: the token ids",
            plan.batch_fields.len()
        ));
    };
    let tokens = batch
        .get(field)
        .ok_or_else(|| format!("the batch field \"{field}\" has no type"))?;
    let [rows, length] = tokens.shape.as_slice() else {
        return Err(format!(
            "the batch field \"{field}\" has the type {tokens}; token ids of two axes, \
             sequences and positions, are needed"
        ));
    };
    if tokens.dtype != DType::I64 {
        return Err(format!(
            "the batch field \"{field}\" holds {} values; token ids are {}",
            tokens.dtype,
            DType::I64
        ));
    }
    let scores = plan
        .output_types
        .first()
        .ok_or_else(|| "the graph has no output".to_owned())?;
    let vocabulary = match scores.shape.as_slice() {
        [first, second, Dim::Fixed(vocabulary)]
            if scores.dtype == DType::F32
                && first == rows
                && second == length
                && *vocabulary > 0 =>
        {
            *vocabulary
        }
        _ => {
            return Err(format!(
                "its first output has the type {scores}; scores of {} over a fixed vocabulary \
                 at every position of the token ids {tokens} are needed",
                DType::F32
            ));
        }
    };
    let fixed = |dim: &Dim| match dim {
        Dim::Fixed(length) => Some(*length),
        Dim::Symbol(_) => None,
    };
    let mut model = LanguageModel {
        field: field.clone(),
        vocabulary,
        context: fixed(length),
        rows: fixed(rows),
        length: fixed(length),
    };
    let size = |node: &easylabs_ir::Node, name: &str| match node.params.get(name) {
        Some(ParamValue::Int(value)) => usize::try_from(*value).ok(),
        _ => None,
    };
    for node in &graph.nodes {
        let reads_field = plan.nodes.iter().any(|planned| {
            planned.id == node.id
                && planned
                    .feeds
                    .values()
                    .any(|feed| matches!(feed, easylabs_api::Feed::Batch(read) if read == field))
        });
        if node.block.as_str() == INPUT_IDS && reads_field {
            if let Some(vocabulary) = size(node, "vocab") {
                model.vocabulary = model.vocabulary.min(vocabulary);
            }
            if let Some(context) = size(node, "context") {
                model.context = Some(model.context.map_or(context, |known| known.min(context)));
            }
        }
    }
    Ok(model)
}

/// The run on preference pairs of a session.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Preference {
    /// The run as it was asked for.
    pub spec: PreferenceSpec,
    /// `beta` as the loss computes with it.
    pub beta: f32,
    /// What the pairs have to fit.
    pub language: LanguageModel,
    /// The identity of the model the run started with, the reference.
    pub start: String,
    /// The identity of the numbers the run started with, which with the identity of the
    /// graph gives [`Self::start`] ([`start_of`]).
    pub numbers: String,
}

impl Preference {
    /// What a checkpoint of this run is held to where the graph has the identity `model`:
    /// `beta` and the model the run started with. An earlier revision of the standard blocks
    /// gives a graph another identity.
    pub fn identity_with(&self, model: &str) -> Value {
        stated(self.beta, &start_of(model, &self.numbers))
    }
}

/// What a checkpoint of a run with this `beta` that started with the model of the identity
/// `start` is held to.
fn stated(beta: f32, start: &str) -> Value {
    json!({
        "beta": beta.to_bits(),
        "start": start,
    })
}

/// What a run on preference pairs adds to the identity of a request, told without a session:
/// `start` is the identity of the model the run started with.
pub(crate) fn preference_identity(
    spec: &PreferenceSpec,
    start: &str,
) -> Result<Value, EngineError> {
    let beta = beta(spec).map_err(|error| error.refused())?;
    Ok(stated(beta, start))
}

/// The identity of a model whose graph has the identity `model` and whose numbers have the
/// identity `numbers`: what a run on preference pairs starts with and binds its reference to.
fn start_of(model: &str, numbers: &str) -> String {
    fingerprint_json(&json!({
        "graph": model,
        "numbers": numbers,
    }))
}

/// `beta` as the loss computes with it, or its refusal.
fn beta(spec: &PreferenceSpec) -> Result<f32, PreferenceError> {
    let refused = PreferenceError::Beta { beta: spec.beta };
    if !(spec.beta.is_finite() && spec.beta > 0.0) {
        return Err(refused);
    }
    let beta = spec.beta as f32;
    if beta.is_finite() && beta > 0.0 {
        Ok(beta)
    } else {
        Err(refused)
    }
}

/// The identity of the numbers of `parameters`: the name, shape and checksum of the values
/// of each, read from the device.
pub(super) fn identity_of(parameters: &[Parameter], budget: Budget) -> Result<String, OpsError> {
    let mut tensors = Vec::with_capacity(parameters.len());
    for parameter in parameters {
        let values = guarded("identity", || {
            transfer::read_f32("identity", &parameter.value, budget)
        })?;
        let bytes: Vec<u8> = values
            .iter()
            .flat_map(|value| value.to_le_bytes())
            .collect();
        tensors.push(json!({
            "name": parameter.name,
            "shape": parameter.value.shape,
            "sha256": fingerprint(&bytes),
        }));
    }
    Ok(fingerprint_json(&Value::Array(tensors)))
}

/// Refuses more pairs than the safety profile allows rows at once: every pair is two rows
/// of token ids, its chosen and its rejected answer. So `recipe.batch`, which counts pairs
/// in a run on preference pairs, is held to half the largest batch.
fn within_batch(pairs: &[PreferencePair], max_batch: u32) -> Result<(), PreferenceError> {
    let rows = u64::try_from(pairs.len())
        .unwrap_or(u64::MAX)
        .saturating_mul(2);
    if rows > u64::from(max_batch) {
        return Err(PreferenceError::TooManyPairs {
            pairs: pairs.len(),
            limit: max_batch,
        });
    }
    Ok(())
}

/// The names of the parts of a pair, for messages.
const PROMPT: &str = "prompt";
const CHOSEN: &str = "chosen answer";
const REJECTED: &str = "rejected answer";

/// Pairs turned into a batch, in main memory.
pub(super) struct Prepared {
    /// The token ids the model reads, under the field of the token ids: the chosen rows,
    /// then the rejected ones, each without its last token and filled with 0.
    pub batch: Batch,
    /// The token each position is compared with, `[rows, length]`; 0 where nothing counts.
    targets: Vec<i64>,
    /// 1 where the position counts, 0 elsewhere, `[rows, length]`.
    mask: Vec<f32>,
    /// The number of pairs.
    pub pairs: usize,
    /// The length of every row.
    length: usize,
    /// What the reference gives the chosen and the rejected answers, if known.
    reference: Option<(Vec<f32>, Vec<f32>)>,
    /// `beta`.
    beta: f32,
}

/// Checks `pairs` against what the model reads and turns them into a batch.
pub(super) fn prepare(
    language: &LanguageModel,
    beta: f32,
    pairs: &[PreferencePair],
) -> Result<Prepared, PreferenceError> {
    if pairs.is_empty() {
        return Err(PreferenceError::NoPairs);
    }
    let rows = pairs.len().saturating_mul(2);
    if let Some(fixed) = language.rows
        && fixed != rows
    {
        return Err(PreferenceError::PairCount {
            pairs: pairs.len(),
            rows: fixed,
        });
    }
    let vocabulary = i64::try_from(language.vocabulary).unwrap_or(i64::MAX);
    let mut longest = 0;
    for (index, pair) in pairs.iter().enumerate() {
        for (part, tokens) in [
            (PROMPT, &pair.prompt),
            (CHOSEN, &pair.chosen),
            (REJECTED, &pair.rejected),
        ] {
            if tokens.is_empty() {
                return Err(PreferenceError::EmptyPart { pair: index, part });
            }
            if let Some(token) = tokens
                .iter()
                .find(|token| !(0..vocabulary).contains(*token))
            {
                return Err(PreferenceError::TokenOutside {
                    pair: index,
                    part,
                    token: *token,
                    vocabulary: language.vocabulary,
                });
            }
        }
        if pair.chosen == pair.rejected {
            return Err(PreferenceError::SameAnswers { pair: index });
        }
        for (answer, tokens) in [(CHOSEN, &pair.chosen), (REJECTED, &pair.rejected)] {
            let total = pair.prompt.len().saturating_add(tokens.len());
            // The last token is only compared with, never read.
            let read = total - 1;
            if let Some(context) = language.context
                && read > context
            {
                return Err(PreferenceError::TooLong {
                    pair: index,
                    answer,
                    tokens: total,
                    context,
                });
            }
            longest = longest.max(read);
        }
    }
    let length = language.length.unwrap_or(longest);
    let cells = rows.saturating_mul(length);
    let (mut ids, mut targets, mut mask) =
        (vec![0_i64; cells], vec![0_i64; cells], vec![0.0_f32; cells]);
    let answers = pairs
        .iter()
        .map(|pair| &pair.chosen)
        .chain(pairs.iter().map(|pair| &pair.rejected));
    let prompts = pairs.iter().chain(pairs.iter()).map(|pair| &pair.prompt);
    for (row, (prompt, answer)) in prompts.zip(answers).enumerate() {
        let start = row * length;
        let sequence: Vec<i64> = prompt.iter().chain(answer.iter()).copied().collect();
        for position in 0..sequence.len() - 1 {
            ids[start + position] = sequence[position];
            targets[start + position] = sequence[position + 1];
            if position + 1 >= prompt.len() {
                mask[start + position] = 1.0;
            }
        }
    }
    let tokens = HostTensor::i64(vec![rows, length], ids).map_err(|error| {
        PreferenceError::NotALanguageModel {
            reason: error.to_string(),
        }
    })?;
    Ok(Prepared {
        batch: Batch::from([(language.field.clone(), tokens)]),
        targets,
        mask,
        pairs: pairs.len(),
        length,
        reference: None,
        beta,
    })
}

impl Prepared {
    /// The same pairs with what the reference gives them.
    fn with_reference(mut self, chosen: Vec<f32>, rejected: Vec<f32>) -> Self {
        self.reference = Some((chosen, rejected));
        self
    }

    /// The tensors the loss needs besides the scores, on the device of `ops`.
    pub fn inputs(&self, ops: &mut dyn Ops) -> Result<Inputs, OpsError> {
        let rows = self.pairs * 2;
        let targets = ops.tensor_i64(&[rows, self.length, 1], &self.targets)?;
        let mask = ops.tensor_f32(&[rows, self.length], &self.mask)?;
        let mask = ops.cast(mask, DType::Bool)?;
        let reference = match &self.reference {
            Some((chosen, rejected)) => Some((
                ops.tensor_f32(&[self.pairs], chosen)?,
                ops.tensor_f32(&[self.pairs], rejected)?,
            )),
            None => None,
        };
        Ok(Inputs {
            targets,
            mask,
            reference,
            pairs: self.pairs,
            length: self.length,
            beta: self.beta,
        })
    }
}

/// The tensors the loss of preference pairs needs besides the scores of the model.
#[derive(Debug, Clone, Copy)]
pub(super) struct Inputs {
    targets: TensorHandle,
    mask: TensorHandle,
    reference: Option<(TensorHandle, TensorHandle)>,
    pairs: usize,
    length: usize,
    beta: f32,
}

/// What the scores of the model give the pairs.
pub(super) struct Scored {
    /// `log p(y|x)` of every row: the chosen answers, then the rejected ones.
    pub log_probs: TensorHandle,
    /// The loss, if the reference is known.
    pub loss: Option<TensorHandle>,
}

/// The log-probability of every answer and, with the reference, the loss, from the scores
/// `prediction` of shape `[rows, length, vocabulary]`.
pub(super) fn score(
    ops: &mut dyn Ops,
    prediction: TensorHandle,
    inputs: &Inputs,
) -> Result<Scored, BlockError> {
    let rows = inputs.pairs * 2;
    let shape = ops.shape(prediction)?;
    if !matches!(shape.as_slice(), [found, length, _] if *found == rows && *length == inputs.length)
    {
        return Err(BlockError::Invalid {
            reason: format!(
                "the scores have the shape {shape:?}, [{rows}, {}, vocabulary] is needed",
                inputs.length
            ),
        });
    }
    let shares = ops.log_softmax(prediction, 2)?;
    let picked = ops.gather(shares, 2, inputs.targets)?;
    let picked = ops.reshape(picked, &[rows, inputs.length])?;
    let zero = ops.scalar(0.0)?;
    // Taken, not multiplied: a score that is not finite where nothing counts stays out.
    let counted = ops.where_(inputs.mask, picked, zero)?;
    let sums = ops.sum_axis(counted, 1)?;
    let log_probs = ops.reshape(sums, &[rows])?;
    let loss = match inputs.reference {
        None => None,
        Some((chosen_reference, rejected_reference)) => {
            let chosen = ops.slice(log_probs, 0, 0, inputs.pairs)?;
            let rejected = ops.slice(log_probs, 0, inputs.pairs, inputs.pairs)?;
            let chosen = ops.sub(chosen, chosen_reference)?;
            let rejected = ops.sub(rejected, rejected_reference)?;
            let margin = ops.sub(chosen, rejected)?;
            let z = ops.mul_scalar(margin, inputs.beta)?;
            let z = within_limit(ops, z)?;
            let z = ops.reshape(z, &[inputs.pairs, 1])?;
            // [z, 0] per pair: log softmax([z, 0])[0] = log sigmoid(z).
            let first = ops.tensor_f32(&[2], &[1.0, 0.0])?;
            let first = ops.cast(first, DType::Bool)?;
            let both = ops.where_(first, z, zero)?;
            let logarithms = ops.log_softmax(both, 1)?;
            let log_sigmoid = ops.slice(logarithms, 1, 0, 1)?;
            // With the losses l = -log sigmoid(z) and s = min l = -max log sigmoid(z):
            // s + mean(l - s) = mean(max - log sigmoid(z)) - max.
            let largest = ops.reduce(easylabs_api::Reduction::Max, log_sigmoid, None)?;
            let largest = ops.detach(largest)?;
            let above_smallest = ops.sub(largest, log_sigmoid)?;
            let mean = ops.mean(above_smallest)?;
            Some(ops.sub(mean, largest)?)
        }
    };
    Ok(Scored { log_probs, loss })
}

/// `z` held to `[-LIMIT, LIMIT]`, with the derivative of `z` inside and 0 outside. A value
/// that is not a number stays one: no comparison holds for it.
fn within_limit(ops: &mut dyn Ops, z: TensorHandle) -> Result<TensorHandle, OpsError> {
    let upper = ops.scalar(LIMIT)?;
    let lower = ops.scalar(-LIMIT)?;
    let above = ops.compare(easylabs_api::Comparison::Greater, z, upper)?;
    let z = ops.where_(above, upper, z)?;
    let below = ops.compare(easylabs_api::Comparison::Greater, lower, z)?;
    ops.where_(below, lower, z)
}

/// The chosen and the rejected log-probabilities of `log_probs` (the chosen rows first),
/// refused if one is not finite.
fn split(log_probs: &[f32], pairs: usize) -> Result<(Vec<f32>, Vec<f32>), PreferenceError> {
    for (row, value) in log_probs.iter().enumerate() {
        if !value.is_finite() {
            let (pair, answer) = match row < pairs {
                true => (row, CHOSEN),
                false => (row - pairs, REJECTED),
            };
            return Err(PreferenceError::NotFinite {
                pair,
                answer,
                value: *value,
            });
        }
    }
    let (chosen, rejected) = log_probs.split_at(pairs.min(log_probs.len()));
    Ok((chosen.to_vec(), rejected.to_vec()))
}

/// Refuses log-probabilities of which one is not finite.
pub(super) fn finite(log_probs: &[f32], pairs: usize) -> Result<(), EngineError> {
    split(log_probs, pairs)
        .map(|_| ())
        .map_err(|error| error.refused())
}

/// How a model with these log-probabilities judges the pairs.
fn measures(chosen: &[f32], rejected: &[f32]) -> PreferenceMeasures {
    let pairs = chosen.len();
    let count = pairs.max(1) as f64;
    let preferred = chosen.iter().zip(rejected).filter(|(c, r)| c > r).count();
    let margin: f64 = chosen
        .iter()
        .zip(rejected)
        .map(|(c, r)| f64::from(*c) - f64::from(*r))
        .sum();
    PreferenceMeasures {
        pairs,
        preferred: preferred as f64 / count,
        mean_margin: margin / count,
    }
}

/// How far a model with these log-probabilities has moved from the reference.
fn rewards(
    chosen: &[f32],
    rejected: &[f32],
    reference: &(Vec<f32>, Vec<f32>),
    beta: f32,
    loss: f32,
) -> RewardMeasures {
    let (chosen_reference, rejected_reference) = reference;
    let margins: Vec<f64> = (0..chosen.len())
        .map(|pair| {
            let moved = |value: f32, from: f32| f64::from(value) - f64::from(from);
            f64::from(beta)
                * (moved(chosen[pair], chosen_reference[pair])
                    - moved(rejected[pair], rejected_reference[pair]))
        })
        .collect();
    let count = margins.len().max(1) as f64;
    RewardMeasures {
        loss,
        accuracy: margins.iter().filter(|margin| **margin > 0.0).count() as f64 / count,
        mean_margin: margins.iter().sum::<f64>() / count,
    }
}

impl BurnSession {
    /// The run on preference pairs, or the refusal of `action` in a session without one.
    fn preference(&self, action: &'static str) -> Result<&Preference, EngineError> {
        self.preference
            .as_ref()
            .ok_or_else(|| PreferenceError::NotPreferring { action }.refused())
    }

    /// Refuses a change of the model once a run on preference pairs has started.
    pub(super) fn model_may_change(&self, action: &'static str) -> Result<(), EngineError> {
        match self.preference {
            Some(_) => Err(PreferenceError::ModelFixed { action }.refused()),
            None => Ok(()),
        }
    }

    /// The identity of the model as it is now, as a run on preference pairs starts from it
    /// and its reference is bound to: the identity of its graph and of the blocks it uses,
    /// and the numbers of every trainable tensor, an adapter included. The same numbers in
    /// another graph are another model.
    pub(super) fn start_identity(&self) -> Result<String, OpsError> {
        Ok(start_of(&self.model_identity, &self.start_numbers()?))
    }

    /// The identity of the numbers of the model as it is now; see [`Self::start_identity`].
    fn start_numbers(&self) -> Result<String, OpsError> {
        identity_of(&self.parameters, self.ops.budget())
    }

    /// Why a reference computed with the model of the identity `model` does not belong to
    /// the run `preference`: an earlier revision of the standard blocks gives the start of
    /// the run that identity, or it is another model.
    fn other_start(&self, preference: &Preference, model: &str) -> String {
        let earlier = self
            .earlier_model_identities
            .iter()
            .find(|(_, graph)| start_of(graph, &preference.numbers) == model);
        match earlier {
            Some((found, _)) => format!(
                "it was computed for this model by an earlier version of the built-in blocks \
                 (revision {found}; this version computes revision {STANDARD_BLOCKS_REVISION}), \
                 which computed differently"
            ),
            None => {
                "it was computed with another model than the one this run started with".to_owned()
            }
        }
    }

    /// Refuses a reference that does not belong to the start of this run or holds a value
    /// that is not finite: such a reference is not saved.
    fn check_saved_reference(&self, reference: &PreferenceReference) -> Result<(), EngineError> {
        let preference = self.preference("saving a reference")?;
        let other = |reason: String| PreferenceError::OtherReference { reason }.refused();
        if reference.model != preference.start {
            return Err(other(self.other_start(preference, &reference.model)));
        }
        if reference.pairs.is_empty() {
            return Err(PreferenceError::NoPairs.refused());
        }
        let broken = reference
            .pairs
            .iter()
            .position(|entry| !(entry.chosen.is_finite() && entry.rejected.is_finite()));
        if let Some(index) = broken {
            return Err(other(format!(
                "its entry {index} holds a log-probability that is not finite"
            )));
        }
        Ok(())
    }

    /// Writes `reference`, a reference of this run, to `path`, bit for bit.
    pub(super) fn save_reference(
        &self,
        reference: &PreferenceReference,
        path: &Path,
    ) -> Result<Written, EngineError> {
        self.check_saved_reference(reference)?;
        let at = |error: CheckpointError| error.at(path);
        let bytes = reference_file::encode(reference).map_err(at)?;
        let size = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
        if size > self.max_checkpoint_bytes {
            return Err(at(CheckpointError::TooLarge {
                bytes: size,
                limit: self.max_checkpoint_bytes,
            }));
        }
        publish::publish(path, &bytes).map_err(at)
    }

    /// Reads a reference of this run from a checked reference file, bit for bit. It is
    /// read like a checkpoint: at most as large as a session reads checkpoints, its bytes
    /// checked against the checksum of the file.
    pub(super) fn load_reference(
        &self,
        file: VerifiedFile,
    ) -> Result<PreferenceReference, EngineError> {
        let preference = self.preference("reading a reference")?;
        let start = preference.start.clone();
        let path = file.path().to_owned();
        let at = |error: CheckpointError| error.at(&path);
        let bytes = self.read_checkpoint(file).map_err(at)?;
        let reference = reference_file::decode(&bytes, &self.header_limits()).map_err(at)?;
        if reference.model != start {
            let reason = self.other_start(preference, &reference.model);
            return Err(PreferenceError::OtherReference { reason }.refused());
        }
        Ok(reference)
    }

    /// Starts a run on preference pairs with the model as it is now as its reference.
    pub(super) fn prefer_pairs(&mut self, spec: &PreferenceSpec) -> Result<(), EngineError> {
        if self.steps_done > 0 {
            let started = ParameterError::Started {
                action: "starting a run on preference pairs",
                steps_done: self.steps_done,
            };
            return Err(started.refused());
        }
        if self.preference.is_some() {
            return Err(PreferenceError::AlreadyPreferring.refused());
        }
        let beta = beta(spec).map_err(|error| error.refused())?;
        let language = self
            .language
            .clone()
            .map_err(|reason| PreferenceError::NotALanguageModel { reason }.refused())?;
        let numbers = self.start_numbers().map_err(engine_failed)?;
        self.preference = Some(Preference {
            spec: *spec,
            beta,
            language,
            start: start_of(&self.model_identity, &numbers),
            numbers,
        });
        self.renew_fingerprint();
        Ok(())
    }

    /// What the reference gives `pairs`: the model before its first step.
    pub(super) fn reference_of(
        &mut self,
        pairs: &[PreferencePair],
    ) -> Result<PreferenceReference, EngineError> {
        let preference = self.preference("computing the reference")?;
        if self.steps_done > 0 {
            let refused = PreferenceError::ReferenceAfterStart {
                steps_done: self.steps_done,
            };
            return Err(refused.refused());
        }
        let model = preference.start.clone();
        within_batch(pairs, self.max_batch).map_err(|error| error.refused())?;
        let prepared = prepare(&preference.language, preference.beta, pairs)
            .map_err(|error| error.refused())?;
        // No step was taken, but a checkpoint may have brought other numbers: the reference
        // is computed from the model the run started with, and from no other.
        if self.start_identity().map_err(engine_failed)? != model {
            return Err(PreferenceError::ChangedModel.refused());
        }
        let (log_probs, _) = self.evaluate_prepared(&prepared)?;
        let (chosen, rejected) = split(&log_probs, prepared.pairs).map_err(|e| e.refused())?;
        let pairs = pairs
            .iter()
            .zip(chosen.into_iter().zip(rejected))
            .map(|(pair, (chosen, rejected))| PairReference {
                pair: pair.identity(),
                chosen,
                rejected,
            })
            .collect();
        Ok(PreferenceReference { model, pairs })
    }

    /// Checks `pairs` and their `reference` and turns them into a batch.
    fn prepare_with(
        &self,
        action: &'static str,
        pairs: &[PreferencePair],
        reference: Option<&PreferenceReference>,
    ) -> Result<Prepared, EngineError> {
        let preference = self.preference(action)?;
        within_batch(pairs, self.max_batch).map_err(|error| error.refused())?;
        let prepared = prepare(&preference.language, preference.beta, pairs)
            .map_err(|error| error.refused())?;
        let Some(reference) = reference else {
            return Ok(prepared);
        };
        let other = |reason: String| PreferenceError::OtherReference { reason }.refused();
        if reference.model != preference.start {
            return Err(other(self.other_start(preference, &reference.model)));
        }
        if reference.pairs.len() != pairs.len() {
            return Err(other(format!(
                "it holds {} entries for {} pairs",
                reference.pairs.len(),
                pairs.len()
            )));
        }
        let mut chosen = Vec::with_capacity(pairs.len());
        let mut rejected = Vec::with_capacity(pairs.len());
        for (index, (pair, entry)) in pairs.iter().zip(&reference.pairs).enumerate() {
            if entry.pair != pair.identity() {
                return Err(other(format!("its entry {index} belongs to another pair")));
            }
            if !(entry.chosen.is_finite() && entry.rejected.is_finite()) {
                return Err(other(format!(
                    "its entry {index} holds a log-probability that is not finite"
                )));
            }
            chosen.push(entry.chosen);
            rejected.push(entry.rejected);
        }
        Ok(prepared.with_reference(chosen, rejected))
    }

    /// One step on `pairs`, measured against their `reference`.
    pub(super) fn train_on_pairs(
        &mut self,
        pairs: &[PreferencePair],
        reference: &PreferenceReference,
    ) -> Result<PreferenceStepReport, EngineError> {
        let prepared = self.prepare_with("a step on preference pairs", pairs, Some(reference))?;
        let outcome = self.take_step(&prepared.batch, Some(&prepared))?;
        let log_probs = outcome.log_probs.unwrap_or_default();
        let (chosen, rejected) = log_probs.split_at(prepared.pairs.min(log_probs.len()));
        let report = outcome.report;
        let reward = match &prepared.reference {
            Some(known) => rewards(chosen, rejected, known, prepared.beta, report.loss),
            None => RewardMeasures {
                loss: report.loss,
                accuracy: 0.0,
                mean_margin: 0.0,
            },
        };
        Ok(PreferenceStepReport {
            step: report.step,
            loss: report.loss,
            learning_rate: report.learning_rate,
            measures: measures(chosen, rejected),
            reward,
        })
    }

    /// How the model judges `pairs` now and, with their `reference`, how far it has moved.
    pub(super) fn evaluate_pairs(
        &mut self,
        pairs: &[PreferencePair],
        reference: Option<&PreferenceReference>,
    ) -> Result<PreferenceEvaluation, EngineError> {
        let prepared = self.prepare_with("evaluating preference pairs", pairs, reference)?;
        let (log_probs, loss) = self.evaluate_prepared(&prepared)?;
        let (chosen, rejected) = split(&log_probs, prepared.pairs).map_err(|e| e.refused())?;
        let reward = match (&prepared.reference, loss) {
            (Some(known), Some(loss)) => {
                if !loss.is_finite() {
                    return Err(EngineError::NonFiniteLoss {
                        step: self.steps_done,
                        loss,
                    });
                }
                Some(rewards(&chosen, &rejected, known, prepared.beta, loss))
            }
            _ => None,
        };
        Ok(PreferenceEvaluation {
            measures: measures(&chosen, &rejected),
            chosen,
            rejected,
            reward,
        })
    }

    /// The log-probability of every row of `prepared` and, with a reference, the loss,
    /// without changing the session.
    ///
    /// They are computed the way a step computes them, with the recording of derivatives
    /// switched on, though no derivative is asked for: the library computes some operations
    /// with the recording in other roundings than without it. So the reference, an
    /// evaluation and a step give the same numbers for the same model, bit for bit, and the
    /// first step of a model without blocks that draw random numbers in training starts at
    /// exactly `ln 2`. The model is run as outside training (see the top of this file). The
    /// random generators are as before afterwards, so the run draws the same numbers with
    /// and without it. It costs the memory of the forward pass of a
    /// step.
    fn evaluate_prepared(
        &mut self,
        prepared: &Prepared,
    ) -> Result<(Vec<f32>, Option<f32>), EngineError> {
        let before = self.ops.kept().clone();
        let result = self.compute_prepared(prepared);
        self.ops.end_step();
        self.ops.set_kept(before);
        result
    }

    fn compute_prepared(
        &mut self,
        prepared: &Prepared,
    ) -> Result<(Vec<f32>, Option<f32>), EngineError> {
        self.control.set_recording(true);
        let result = self.compute_recorded(prepared);
        self.control.set_recording(false);
        result
    }

    fn compute_recorded(
        &mut self,
        prepared: &Prepared,
    ) -> Result<(Vec<f32>, Option<f32>), EngineError> {
        let mut sizes = crate::model::Sizes::new();
        let fields = self.upload(&prepared.batch, false, &mut sizes)?;
        let plain = self.parameter_handles();
        let Self {
            ops,
            control,
            model,
            adapter,
            ..
        } = self;
        let used = super::adapter::effective(ops, adapter.as_ref(), &plain, model.slots().len())
            .map_err(engine_failed)?;
        let outputs = model.forward(ops, control, &fields, &used, false, &mut sizes)?;
        let prediction = super::step::first_output(&outputs)?;
        let inputs = prepared.inputs(ops).map_err(engine_failed)?;
        control.enter(super::LOSS);
        let scored = score(ops, prediction, &inputs).map_err(in_pairs)?;
        let log_probs = ops.read(scored.log_probs).map_err(engine_failed)?;
        let loss = match scored.loss {
            Some(loss) => Some(ops.item(loss).map_err(engine_failed)?),
            None => None,
        };
        Ok((log_probs, loss))
    }
}

/// The error of the loss of preference pairs that failed while it computed.
pub(super) fn in_pairs(source: BlockError) -> EngineError {
    EngineError::Block {
        place: "the loss of the preference pairs".to_owned(),
        source,
    }
}

#[cfg(test)]
mod tests;
