//! The evaluation of a model and of generated text: how well the model predicts a given
//! text, and how runs with several settings or seeds differ.

use crate::{
    DecodeError, Decoder, GenerateSettings, Generated,
    distribution::{best_of, checked_scores},
    log_softmax,
    sum::CarefulSum,
};
use std::collections::HashSet;

/// How well the model predicts a given text, token by token.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TextScore {
    /// The number of tokens that were predicted: every token after the first, or every
    /// token if a start token came first.
    pub scored_tokens: usize,
    /// How often the token with the highest logit (of equal ones the lowest id), the one
    /// greedy decoding without a penalty takes, was the right one.
    pub hits: usize,
    /// The mean of `-ln p(right token)` in nats. Infinite if the model ruled out a token
    /// of the text.
    pub mean_nats: f64,
    /// `exp(mean_nats)`: the number of equally likely tokens that would leave the model as
    /// unsure as it is on average.
    pub perplexity: f64,
}

/// One setting of a comparison: a name for the report and the settings of the run.
#[derive(Debug, Clone, PartialEq)]
pub struct Variant {
    /// The name the report shows.
    pub label: String,
    /// The settings, with the seed.
    pub settings: GenerateSettings,
}

/// What a comparison measures besides the runs themselves.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompareOptions {
    /// The length of the n-grams the repetition rate counts, at least 1.
    pub ngram: usize,
    /// A text to compute the perplexity of the model on, if any.
    pub reference: Option<String>,
    /// The name of a special token put before the reference text.
    pub start_token: Option<String>,
    /// The longest reference text, in bytes.
    pub max_reference_bytes: usize,
}

/// One run of a comparison and its measures.
#[derive(Debug, Clone, PartialEq)]
pub struct RunSummary {
    /// The name of the variant.
    pub label: String,
    /// The run itself, with its settings.
    pub generated: Generated,
    /// The number of new tokens.
    pub length_tokens: usize,
    /// The number of characters of the new text.
    pub length_characters: usize,
    /// The share of repeated n-grams among the new tokens (see [`repetition_rate`]).
    pub repetition_rate: Option<f64>,
    /// The mean log-probability of the new tokens under the model.
    pub mean_log_probability: Option<f64>,
}

/// How two runs of a comparison differ.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PairComparison {
    /// The index of the first run.
    pub first: usize,
    /// The index of the second run.
    pub second: usize,
    /// Whether both runs chose the same tokens.
    pub same_tokens: bool,
    /// The first position at which the tokens differ, or at which one run ends before the
    /// other; `None` if they are the same.
    pub first_difference: Option<usize>,
    /// The number of tokens to insert, delete or replace to turn one run into the other.
    pub edit_distance: usize,
}

/// The same prompt run with several settings or seeds, with measures and differences.
#[derive(Debug, Clone, PartialEq)]
pub struct Comparison {
    /// The prompt.
    pub prompt: String,
    /// The n-gram length of the repetition rates.
    pub ngram: usize,
    /// One summary per variant, in the order given.
    pub runs: Vec<RunSummary>,
    /// One entry per pair of runs, `(0, 1)`, `(0, 2)`, ..., `(1, 2)`, ...
    pub pairs: Vec<PairComparison>,
    /// The score of the model on the reference text, if one was given.
    pub reference: Option<TextScore>,
}

/// The share of n-grams of `ids` that repeat an earlier one: `1 - distinct / all`. `None`
/// if `n` is 0 or `ids` holds no n-gram.
pub fn repetition_rate(ids: &[u32], n: usize) -> Option<f64> {
    if n == 0 || ids.len() < n {
        return None;
    }
    let grams: Vec<&[u32]> = ids.windows(n).collect();
    let distinct: HashSet<&[u32]> = grams.iter().copied().collect();
    Some(1.0 - distinct.len() as f64 / grams.len() as f64)
}

/// The number of tokens to insert, delete or replace to turn `first` into `second`
/// (Levenshtein distance), computed in memory proportional to the shorter one.
pub fn edit_distance(first: &[u32], second: &[u32]) -> usize {
    let (long, short) = if first.len() >= second.len() {
        (first, second)
    } else {
        (second, first)
    };
    // `previous` holds the distances of the rows of `long` so far to every prefix of
    // `short`; each pass adds one row.
    let mut previous: Vec<usize> = (0..=short.len()).collect();
    for (row, left) in long.iter().enumerate() {
        let mut current = Vec::with_capacity(previous.len());
        current.push(row + 1);
        for (pair, right) in previous.windows(2).zip(short) {
            if let ([diagonal, above], Some(before)) = (pair, current.last()) {
                let replace = diagonal + usize::from(left != right);
                current.push(replace.min(above + 1).min(before + 1));
            }
        }
        previous = current;
    }
    previous.last().copied().unwrap_or_default()
}

/// The first position at which `first` and `second` differ.
fn first_difference(first: &[u32], second: &[u32]) -> Option<usize> {
    let shared = first.iter().zip(second).take_while(|(a, b)| a == b).count();
    (shared < first.len().max(second.len())).then_some(shared)
}

impl Decoder<'_> {
    /// How well the model predicts `text`: every token is predicted from those before it
    /// (at most the context length of the model), and `-ln p` of the right token is
    /// averaged.
    ///
    /// With `start_token`, that special token comes first and the first token of the text
    /// is scored too. A text over `max_text_bytes` bytes is refused, as is one that gives
    /// nothing to predict.
    pub fn score(
        &mut self,
        text: &str,
        start_token: Option<&str>,
        max_text_bytes: usize,
    ) -> Result<TextScore, DecodeError> {
        if text.len() > max_text_bytes {
            return Err(DecodeError::PromptTooLong {
                bytes: text.len(),
                limit: max_text_bytes,
            });
        }
        let (vocabulary, context_length) = self.dimensions()?;
        let mut ids = Vec::new();
        if let Some(name) = start_token {
            ids.push(self.special(name)?);
        }
        ids.extend(self.tokenizer.encode(text));
        if ids.len() < 2 {
            return Err(DecodeError::NothingToScore);
        }
        let mut nats = CarefulSum::default();
        let mut hits = 0;
        for end in 1..ids.len() {
            let window = ids
                .get(end.saturating_sub(context_length)..end)
                .unwrap_or_default();
            let logits = self.logits(window, vocabulary)?;
            let shares = log_softmax(&logits)?;
            let raw = checked_scores(&logits)?;
            let target = ids.get(end).copied().unwrap_or_default();
            let share = shares
                .get(target as usize)
                .copied()
                .unwrap_or(f64::NEG_INFINITY);
            nats.add(-share);
            // The most likely token by the logits, as greedy decoding takes it: two logits can
            // differ although their log-probabilities round to the same number.
            if best_of(&raw).is_some_and(|(best, _)| best == target) {
                hits += 1;
            }
        }
        let scored_tokens = ids.len() - 1;
        let mean_nats = nats.value() / scored_tokens as f64;
        Ok(TextScore {
            scored_tokens,
            hits,
            mean_nats,
            perplexity: mean_nats.exp(),
        })
    }

    /// Runs `prompt` once per variant and compares the runs: lengths, repetition rate, mean
    /// log-probability, and per pair whether and where the tokens differ. With a reference
    /// text in `options`, the model is also scored on it ([`Decoder::score`]).
    pub fn compare(
        &mut self,
        prompt: &str,
        variants: &[Variant],
        options: &CompareOptions,
    ) -> Result<Comparison, DecodeError> {
        if variants.is_empty() {
            return Err(DecodeError::NoVariants);
        }
        if options.ngram == 0 {
            return Err(DecodeError::ZeroNgram);
        }
        let mut runs = Vec::with_capacity(variants.len());
        for variant in variants {
            let generated = self.generate(prompt, &variant.settings, &mut |_| {})?;
            let ids = generated.ids();
            runs.push(RunSummary {
                label: variant.label.clone(),
                length_tokens: ids.len(),
                length_characters: generated.text.chars().count(),
                repetition_rate: repetition_rate(&ids, options.ngram),
                mean_log_probability: generated.mean_log_probability(),
                generated,
            });
        }
        let mut pairs = Vec::new();
        for (first, one) in runs.iter().enumerate() {
            for (second, other) in runs.iter().enumerate().skip(first + 1) {
                let (left, right) = (one.generated.ids(), other.generated.ids());
                pairs.push(PairComparison {
                    first,
                    second,
                    same_tokens: left == right,
                    first_difference: first_difference(&left, &right),
                    edit_distance: edit_distance(&left, &right),
                });
            }
        }
        let reference = match &options.reference {
            Some(text) => Some(self.score(
                text,
                options.start_token.as_deref(),
                options.max_reference_bytes,
            )?),
            None => None,
        };
        Ok(Comparison {
            prompt: prompt.to_owned(),
            ngram: options.ngram,
            runs,
            pairs,
            reference,
        })
    }
}
