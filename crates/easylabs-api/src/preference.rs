//! Preference pairs as token ids, the reference a run on them is measured against, and what
//! a step or an evaluation on them reports.
//!
//! A pair holds the three texts of a line of a preference dataset (`prompt`, `chosen`,
//! `rejected`), each turned into token ids by the tokenizer of the model.

use easylabs_ir::fingerprint;

/// One preference pair as token ids: a prompt, the answer that is preferred and the one
/// that is not. Both answers continue the same prompt.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct PreferencePair {
    /// The prompt. At least one token: the first token of an answer is scored given the
    /// prompt, so a prompt without tokens leaves nothing to score it from. A start token
    /// counts.
    pub prompt: Vec<i64>,
    /// The answer that is preferred, at least one token.
    pub chosen: Vec<i64>,
    /// The answer that is not preferred, at least one token and not the same as `chosen`.
    pub rejected: Vec<i64>,
}

impl PreferencePair {
    /// The identity of the pair: a checksum of its three parts, each with its length, so
    /// that no token can move from one part to another unseen.
    pub fn identity(&self) -> String {
        let mut bytes = Vec::with_capacity(
            8 * (3 + self.prompt.len() + self.chosen.len() + self.rejected.len()),
        );
        for part in [&self.prompt, &self.chosen, &self.rejected] {
            bytes.extend_from_slice(&(part.len() as u64).to_le_bytes());
            for token in part {
                bytes.extend_from_slice(&token.to_le_bytes());
            }
        }
        fingerprint(&bytes)
    }
}

/// What the reference model gives one pair: the log-probability of each answer, the sum
/// over its tokens of the logarithm of the share the model gives the token, given the
/// prompt and the tokens of the answer before it.
#[derive(Debug, Clone, PartialEq)]
pub struct PairReference {
    /// The identity of the pair, [`PreferencePair::identity`].
    pub pair: String,
    /// `log p_ref(chosen | prompt)`.
    pub chosen: f32,
    /// `log p_ref(rejected | prompt)`.
    pub rejected: f32,
}

/// What the reference model, the model as it was when the run on preference pairs started,
/// gives a list of pairs.
///
/// It depends on the pairs and that model only, so it is computed once, before the first
/// step, and handed to every step with the pairs it belongs to: no second copy of the model
/// is needed. A step refuses a reference of another model or of other pairs.
#[derive(Debug, Clone, PartialEq)]
pub struct PreferenceReference {
    /// The identity of the model it was computed with: a checksum of the numbers of every
    /// trainable tensor when the run started.
    pub model: String,
    /// One entry per pair, in the order of the pairs.
    pub pairs: Vec<PairReference>,
}

impl PreferenceReference {
    /// The reference of the pairs at `positions`, in that order, for a step on a part of
    /// the pairs; `None` if a position is past the end.
    pub fn select(&self, positions: &[usize]) -> Option<Self> {
        let pairs = positions
            .iter()
            .map(|position| self.pairs.get(*position).cloned())
            .collect::<Option<Vec<_>>>()?;
        Some(Self {
            model: self.model.clone(),
            pairs,
        })
    }
}

/// How a model judges a list of pairs.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PreferenceMeasures {
    /// The number of pairs.
    pub pairs: usize,
    /// The share of pairs, from 0 to 1, whose chosen answer the model gives a higher
    /// log-probability than the rejected one.
    pub preferred: f64,
    /// The mean of `log p(chosen | prompt) - log p(rejected | prompt)`.
    pub mean_margin: f64,
}

/// How far a model has moved, pair by pair, towards the preferences, as seen from the
/// reference.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RewardMeasures {
    /// The loss of the pairs: the mean of `-log sigmoid(beta * margin)`.
    pub loss: f32,
    /// The share of pairs, from 0 to 1, whose margin is above 0. At the start every margin
    /// is 0, so the share is 0.
    pub accuracy: f64,
    /// The mean margin, `beta * ((log p(chosen) - log p_ref(chosen)) - (log p(rejected) -
    /// log p_ref(rejected)))`.
    pub mean_margin: f64,
}

/// What one training step on preference pairs did.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PreferenceStepReport {
    /// The number of the step, counted from 0.
    pub step: u64,
    /// The loss of the pairs before the step changed the model. Always finite.
    pub loss: f32,
    /// The learning rate the step used.
    pub learning_rate: f32,
    /// How the model judged the pairs before the step.
    pub measures: PreferenceMeasures,
    /// How far it had moved from the reference before the step; `loss` is its loss.
    pub reward: RewardMeasures,
}

/// What a model gives a list of pairs, without changing the model.
#[derive(Debug, Clone, PartialEq)]
pub struct PreferenceEvaluation {
    /// `log p(chosen | prompt)` per pair.
    pub chosen: Vec<f32>,
    /// `log p(rejected | prompt)` per pair.
    pub rejected: Vec<f32>,
    /// How the model judges the pairs.
    pub measures: PreferenceMeasures,
    /// How far it has moved from the reference, if one was given.
    pub reward: Option<RewardMeasures>,
}
