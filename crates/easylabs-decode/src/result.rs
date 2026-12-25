//! What a generation run gives back, as data.

use crate::GenerateSettings;
use std::time::Duration;

/// Why a generation run ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FinishReason {
    /// The sampler chose one of the end tokens of the settings.
    EndToken,
    /// The run added the highest number of new tokens the limits allow.
    MaxNewTokens,
    /// The time limit had passed before the next token was started.
    TimeLimit,
    /// The run was cancelled between two tokens.
    Cancelled,
}

impl FinishReason {
    /// The reason in a few words, for reports.
    pub fn describe(self) -> &'static str {
        match self {
            Self::EndToken => "end token",
            Self::MaxNewTokens => "highest number of new tokens",
            Self::TimeLimit => "time limit",
            Self::Cancelled => "cancelled",
        }
    }
}

/// How a prompt longer than the context of the model was cut.
///
/// The rule: the end of the prompt is kept, because the next token depends most on what
/// came last; the beginning is dropped. As the run goes on, the window the model reads
/// slides further, so the model always sees the last `context_length` tokens.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Truncation {
    /// The number of tokens of the prompt, with the start token.
    pub prompt_tokens: usize,
    /// The number of tokens kept: the context length of the model.
    pub kept_tokens: usize,
    /// The number of tokens dropped from the beginning.
    pub dropped_tokens: usize,
}

/// One of the most likely tokens of a position.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Alternative {
    /// The token id.
    pub id: u32,
    /// The natural logarithm of its probability under the model.
    pub log_probability: f64,
}

impl Alternative {
    /// The probability of the token under the model.
    pub fn probability(&self) -> f64 {
        self.log_probability.exp()
    }
}

/// One token of a generation run, as it is handed to the caller the moment it is chosen.
///
/// Probabilities are those of the model itself: the softmax of its logits, before the
/// sampler filtered them. They say how likely the model found a token, not how the
/// sampler weighed it.
#[derive(Debug, Clone, PartialEq)]
pub struct GeneratedToken {
    /// The position among the new tokens, counted from 0.
    pub index: usize,
    /// The token id.
    pub id: u32,
    /// The text that became complete with this token. Empty while a character spread
    /// over several tokens is not complete, and for special tokens.
    pub text: String,
    /// The natural logarithm of the probability of the token under the model.
    pub log_probability: f64,
    /// The place of the token among all tokens, counted from 1, in the order of the logits:
    /// higher first, of equal ones the lower id. This is the order greedy decoding follows when no
    /// penalty is set; it is decided on the logits, since two logits can differ although their
    /// log-probabilities round to the same number.
    pub rank: usize,
    /// The most likely tokens of the position, in the order of `rank`, as many as the
    /// settings ask for.
    pub alternatives: Vec<Alternative>,
}

/// The outcome of a generation run, with everything needed to repeat it.
#[derive(Debug, Clone, PartialEq)]
pub struct Generated {
    /// The settings the run was made with, with its seed.
    pub settings: GenerateSettings,
    /// The tokens of the prompt, with the start token, before any cut.
    pub prompt_tokens: Vec<u32>,
    /// How the prompt was cut, if it was longer than the context of the model.
    pub truncation: Option<Truncation>,
    /// The new tokens, in order, with the end token if one ended the run.
    pub tokens: Vec<GeneratedToken>,
    /// The new text: the pieces of all tokens put together.
    pub text: String,
    /// Why the run ended.
    pub finish: FinishReason,
    /// The time from the start of the run to its end.
    pub elapsed: Duration,
    /// The new tokens per second of `elapsed`; `None` if no time passed.
    pub tokens_per_second: Option<f64>,
    /// The bytes at the end that did not complete a character and are not in `text`.
    pub held_back_bytes: usize,
    /// The bytes left out of `text` because they can never become a character.
    pub dropped_invalid_bytes: usize,
}

/// The outcome of a run on token ids alone, see [`generate_ids`](crate::generate_ids).
#[derive(Debug, Clone, PartialEq)]
pub struct GeneratedIds {
    /// The new tokens, in order; their texts are empty.
    pub tokens: Vec<GeneratedToken>,
    /// Why the run ended.
    pub finish: FinishReason,
    /// How the prompt was cut, if it was longer than the context of the model.
    pub truncation: Option<Truncation>,
}

impl Generated {
    /// The ids of the new tokens.
    pub fn ids(&self) -> Vec<u32> {
        self.tokens.iter().map(|token| token.id).collect()
    }

    /// The mean log-probability of the new tokens under the model; `None` without tokens.
    pub fn mean_log_probability(&self) -> Option<f64> {
        if self.tokens.is_empty() {
            return None;
        }
        let total: f64 = self.tokens.iter().map(|token| token.log_probability).sum();
        Some(total / self.tokens.len() as f64)
    }
}
