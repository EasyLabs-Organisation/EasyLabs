//! The generation loop: a prompt in, token after token out, each handed over at once.

use crate::{
    Alternative, Clock, DecodeError, FinishReason, GenerateSettings, Generated, GeneratedIds,
    GeneratedToken, HISTORY_KEY, NextTokenModel, SystemClock, TokenBytes, Truncation, Utf8Stream,
    distribution::checked_scores, log_softmax,
};
use easylabs_api::{Ops, RefOps, Registry, Sampler};
use easylabs_ir::DType;
use easylabs_tokenizer::Tokenizer;
use std::{
    cmp, fmt,
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};

/// The largest vocabulary the loop accepts: [`Ops::read`] gives whole numbers as `f32`,
/// which holds every whole number up to 2^24 exactly, and no larger range.
const EXACT_IDS: usize = 1 << 24;

/// Generates text with a model, a tokenizer and the samplers of a registry, and evaluates
/// it (see [`Decoder::score`] and [`Decoder::compare`]).
///
/// The clock is the one of the operating system unless [`Decoder::with_clock`] sets
/// another; without [`Decoder::with_cancel`] a run cannot be cancelled from outside.
pub struct Decoder<'a> {
    pub(crate) model: &'a mut dyn NextTokenModel,
    pub(crate) tokenizer: &'a dyn Tokenizer,
    registry: &'a Registry,
    clock: Option<&'a dyn Clock>,
    cancel: Option<&'a AtomicBool>,
    system_clock: SystemClock,
}

impl fmt::Debug for Decoder<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Decoder")
            .field("vocab_size", &self.model.vocab_size())
            .field("context_length", &self.model.context_length())
            .field("cancellable", &self.cancel.is_some())
            .finish_non_exhaustive()
    }
}

impl<'a> Decoder<'a> {
    /// A decoder for `model`, which has to count the tokens of `tokenizer`; samplers are
    /// built from `registry`.
    pub fn new(
        model: &'a mut dyn NextTokenModel,
        tokenizer: &'a dyn Tokenizer,
        registry: &'a Registry,
    ) -> Self {
        Self {
            model,
            tokenizer,
            registry,
            clock: None,
            cancel: None,
            system_clock: SystemClock::new(),
        }
    }

    /// The same decoder, timed with `clock`.
    pub fn with_clock(self, clock: &'a dyn Clock) -> Self {
        Self {
            clock: Some(clock),
            ..self
        }
    }

    /// The same decoder; a run stops before its next token once `cancel` is true.
    pub fn with_cancel(self, cancel: &'a AtomicBool) -> Self {
        Self {
            cancel: Some(cancel),
            ..self
        }
    }

    fn now(&self) -> Duration {
        match self.clock {
            Some(clock) => clock.now(),
            None => self.system_clock.now(),
        }
    }

    /// The vocabulary size and context length, after checking that model and tokenizer
    /// fit each other and the loop.
    pub(crate) fn dimensions(&self) -> Result<(usize, usize), DecodeError> {
        let vocabulary = self.tokenizer.vocab_size();
        if self.model.vocab_size() != vocabulary {
            return Err(DecodeError::VocabularyMismatch {
                model: self.model.vocab_size(),
                tokenizer: vocabulary,
            });
        }
        model_dimensions(self.model)
    }

    /// The id of the special token called `name`.
    pub(crate) fn special(&self, name: &str) -> Result<u32, DecodeError> {
        self.tokenizer
            .special_id(name)
            .ok_or_else(|| DecodeError::UnknownSpecialToken {
                name: name.to_owned(),
            })
    }

    /// The logits of the token after `window`, checked for their number.
    pub(crate) fn logits(
        &mut self,
        window: &[u32],
        vocabulary: usize,
    ) -> Result<Vec<f32>, DecodeError> {
        logits_of(self.model, window, vocabulary)
    }

    /// Generates a continuation of `prompt`.
    ///
    /// The prompt is encoded (after the start token of the settings, if any); a prompt over
    /// the byte limit, or one that gives no token, is refused. If it holds more tokens than
    /// the model reads, its end is kept (see [`Truncation`]). Then, until a reason in
    /// [`FinishReason`] holds, the model gives the logits of the next position, the sampler
    /// of the settings chooses a token, and `on_token` receives it at once. Before every
    /// token the loop checks, in this order, cancellation, the number of new tokens and the
    /// time limit.
    ///
    /// The sampler runs on [`RefOps`] seeded with the seed of the settings, built anew for
    /// every run, so a run repeats with its settings and carries nothing over from an
    /// earlier one. Before each choice the tokens the model is shown are written under
    /// [`HISTORY_KEY`] for the repetition penalty.
    pub fn generate(
        &mut self,
        prompt: &str,
        settings: &GenerateSettings,
        on_token: &mut dyn FnMut(&GeneratedToken),
    ) -> Result<Generated, DecodeError> {
        let start = self.now();
        let limits = settings.limits;
        if prompt.len() > limits.max_prompt_bytes {
            return Err(DecodeError::PromptTooLong {
                bytes: prompt.len(),
                limit: limits.max_prompt_bytes,
            });
        }
        self.dimensions()?;
        let mut prompt_tokens = Vec::new();
        if let Some(name) = &settings.start_token {
            prompt_tokens.push(self.special(name)?);
        }
        let end_tokens = settings
            .end_tokens
            .iter()
            .map(|name| self.special(name))
            .collect::<Result<Vec<u32>, _>>()?;
        prompt_tokens.extend(self.tokenizer.encode(prompt));
        if prompt_tokens.is_empty() {
            return Err(DecodeError::EmptyPrompt);
        }
        let bytes = TokenBytes::of(self.tokenizer)?;
        let mut stream = Utf8Stream::new();
        let clock: &dyn Clock = match self.clock {
            Some(clock) => clock,
            None => &self.system_clock,
        };
        let GeneratedIds {
            tokens,
            finish,
            truncation,
        } = run(
            self.model,
            self.registry,
            &Watch {
                clock,
                start,
                cancel: self.cancel,
            },
            &Order {
                prompt: &prompt_tokens,
                end_tokens: &end_tokens,
                settings,
            },
            &mut |id| Ok(stream.push(bytes.get(id)?.unwrap_or_default())),
            on_token,
        )?;

        let elapsed = self.now().saturating_sub(start);
        let text: String = tokens.iter().map(|token| token.text.as_str()).collect();
        let ids: Vec<u32> = tokens.iter().map(|token| token.id).collect();
        if stream.held_back_bytes() == 0 && stream.dropped_invalid_bytes() == 0 {
            let decoded = self.tokenizer.decode(&ids)?;
            if decoded != text {
                return Err(DecodeError::TokenizerMismatch {
                    reason: format!(
                        "token by token the text is {text:?}, decoded at once {decoded:?}"
                    ),
                });
            }
        }
        let seconds = elapsed.as_secs_f64();
        Ok(Generated {
            settings: settings.clone(),
            prompt_tokens,
            truncation,
            text,
            finish,
            elapsed,
            tokens_per_second: (seconds > 0.0).then(|| tokens.len() as f64 / seconds),
            held_back_bytes: stream.held_back_bytes(),
            dropped_invalid_bytes: stream.dropped_invalid_bytes(),
            tokens,
        })
    }
}

/// Continues a sequence of token ids with `model`, for a model whose tokens are not those of a
/// tokenizer: the same loop as [`Decoder::generate`], with the same samplers of `registry`,
/// but the caller gives ids and gets ids. The text of every token it hands over is empty.
///
/// The run ends before its next token once `cancel` is true. A `prompt` without a token or
/// with an id the model does not know is refused, and so are settings that name a special
/// token, since only a tokenizer knows them. The limit of the prompt in bytes does not apply.
pub fn generate_ids(
    model: &mut dyn NextTokenModel,
    registry: &Registry,
    prompt: &[u32],
    settings: &GenerateSettings,
    cancel: Option<&AtomicBool>,
    on_token: &mut dyn FnMut(&GeneratedToken),
) -> Result<GeneratedIds, DecodeError> {
    let clock = SystemClock::new();
    let start = clock.now();
    let (vocabulary, _) = model_dimensions(model)?;
    if let Some(name) = settings
        .start_token
        .iter()
        .chain(&settings.end_tokens)
        .next()
    {
        return Err(DecodeError::UnknownSpecialToken { name: name.clone() });
    }
    if prompt.is_empty() {
        return Err(DecodeError::EmptyPrompt);
    }
    if let Some(id) = prompt.iter().find(|id| **id as usize >= vocabulary) {
        return Err(DecodeError::UnknownToken {
            id: *id,
            vocabulary,
        });
    }
    run(
        model,
        registry,
        &Watch {
            clock: &clock,
            start,
            cancel,
        },
        &Order {
            prompt,
            end_tokens: &[],
            settings,
        },
        &mut |_| Ok(String::new()),
        on_token,
    )
}

/// What can end a run from outside: the time since its start, and a cancellation.
struct Watch<'a> {
    clock: &'a dyn Clock,
    /// When the run started, on `clock`.
    start: Duration,
    cancel: Option<&'a AtomicBool>,
}

/// What a run is asked to do, in token ids.
struct Order<'a> {
    prompt: &'a [u32],
    end_tokens: &'a [u32],
    settings: &'a GenerateSettings,
}

/// The loop of every run, see [`Decoder::generate`]. `text_of` gives the text that becomes
/// complete with a token; it is asked once per token, in order.
fn run(
    model: &mut dyn NextTokenModel,
    registry: &Registry,
    watch: &Watch<'_>,
    order: &Order<'_>,
    text_of: &mut dyn FnMut(u32) -> Result<String, DecodeError>,
    on_token: &mut dyn FnMut(&GeneratedToken),
) -> Result<GeneratedIds, DecodeError> {
    let (vocabulary, context_length) = model_dimensions(model)?;
    let settings = order.settings;
    let limits = settings.limits;
    let mut sampler = registry.sampler(&settings.sampler)?;

    let kept = order.prompt.len().min(context_length);
    let dropped = order.prompt.len() - kept;
    let truncation = (dropped > 0).then_some(Truncation {
        prompt_tokens: order.prompt.len(),
        kept_tokens: kept,
        dropped_tokens: dropped,
    });
    let mut sequence = order.prompt.get(dropped..).unwrap_or_default().to_vec();
    let mut ops = RefOps::new(settings.seed);
    let mut tokens: Vec<GeneratedToken> = Vec::new();

    let finish = loop {
        if watch.cancel.is_some_and(|flag| flag.load(Ordering::SeqCst)) {
            break FinishReason::Cancelled;
        }
        if tokens.len() >= limits.max_new_tokens {
            break FinishReason::MaxNewTokens;
        }
        if watch.clock.now().saturating_sub(watch.start) >= limits.time_limit {
            break FinishReason::TimeLimit;
        }
        let window = sequence
            .get(sequence.len().saturating_sub(context_length)..)
            .unwrap_or_default();
        let logits = logits_of(model, window, vocabulary)?;
        let shares = log_softmax(&logits)?;
        let raw = checked_scores(&logits)?;
        let id = choose(&mut ops, sampler.as_mut(), &logits, window)?;
        let token = GeneratedToken {
            index: tokens.len(),
            id,
            text: text_of(id)?,
            log_probability: shares
                .get(id as usize)
                .copied()
                .unwrap_or(f64::NEG_INFINITY),
            rank: rank_of(&raw, id),
            alternatives: best_tokens(&raw, &shares, settings.alternatives),
        };
        on_token(&token);
        tokens.push(token);
        sequence.push(id);
        if order.end_tokens.contains(&id) {
            break FinishReason::EndToken;
        }
    };
    Ok(GeneratedIds {
        tokens,
        finish,
        truncation,
    })
}

/// The vocabulary size and context length of `model`, after checking that the loop can
/// handle them.
fn model_dimensions(model: &dyn NextTokenModel) -> Result<(usize, usize), DecodeError> {
    let vocabulary = model.vocab_size();
    if vocabulary > EXACT_IDS {
        return Err(DecodeError::VocabularyTooLarge {
            size: vocabulary,
            limit: EXACT_IDS,
            reason: "are read back from tensors as f32, exact only up to 2^24",
        });
    }
    match model.context_length() {
        0 => Err(DecodeError::ZeroContext),
        length => Ok((vocabulary, length)),
    }
}

/// The logits `model` gives for the token after `window`, checked for their number.
fn logits_of(
    model: &mut dyn NextTokenModel,
    window: &[u32],
    vocabulary: usize,
) -> Result<Vec<f32>, DecodeError> {
    let logits = model.next_logits(window)?;
    if logits.len() != vocabulary {
        return Err(DecodeError::LogitsLength {
            expected: vocabulary,
            found: logits.len(),
        });
    }
    Ok(logits)
}

/// Lets `sampler` choose one token from `logits`, with `window` as the history, and
/// checks that the answer is one id of the vocabulary.
fn choose(
    ops: &mut RefOps,
    sampler: &mut dyn Sampler,
    logits: &[f32],
    window: &[u32],
) -> Result<u32, DecodeError> {
    ops.end_step();
    let seen: Vec<i64> = window.iter().map(|id| i64::from(*id)).collect();
    let history = ops.tensor_i64(&[seen.len()], &seen)?;
    ops.set_state(HISTORY_KEY, history)?;
    let scores = ops.tensor_f32(&[logits.len()], logits)?;
    let chosen = sampler.sample(ops, scores).map_err(DecodeError::Sampler)?;
    let invalid = |chosen: String| DecodeError::InvalidChoice {
        chosen,
        vocabulary: logits.len(),
    };
    let (dtype, shape) = (ops.dtype(chosen)?, ops.shape(chosen)?);
    if dtype != DType::I64 || !shape.is_empty() {
        return Err(invalid(format!(
            "a tensor of {dtype} values with the shape {shape:?}"
        )));
    }
    let value = ops.item(chosen)?;
    let whole = value.is_finite() && value.fract() == 0.0 && value >= 0.0;
    match u32::try_from(value as i64) {
        Ok(id) if whole && (id as usize) < logits.len() => Ok(id),
        _ => Err(invalid(value.to_string())),
    }
}

/// The order of the tokens by the model: higher logit first, of equal logits the lower id.
/// The logits decide, not their log-probabilities, which can round to the same number
/// although the logits differ; so the order is the one greedy decoding without a penalty
/// follows.
fn model_order(logits: &[f64], left: usize, right: usize) -> cmp::Ordering {
    let logit = |id: usize| logits.get(id).copied().unwrap_or(f64::NEG_INFINITY);
    logit(right)
        .partial_cmp(&logit(left))
        .unwrap_or(cmp::Ordering::Equal)
        .then(left.cmp(&right))
}

/// The place of `id` among all tokens in [`model_order`], counted from 1.
fn rank_of(logits: &[f64], id: u32) -> usize {
    let own = id as usize;
    1 + (0..logits.len())
        .filter(|other| model_order(logits, *other, own) == cmp::Ordering::Less)
        .count()
}

/// The `count` first tokens in [`model_order`], with their log-probabilities `shares`.
fn best_tokens(logits: &[f64], shares: &[f64], count: usize) -> Vec<Alternative> {
    let count = count.min(logits.len());
    if count == 0 {
        return Vec::new();
    }
    let order = |left: &usize, right: &usize| model_order(logits, *left, *right);
    let mut ids: Vec<usize> = (0..logits.len()).collect();
    if count < ids.len() {
        ids.select_nth_unstable_by(count - 1, order);
        ids.truncate(count);
    }
    ids.sort_by(order);
    ids.into_iter()
        .map(|id| Alternative {
            id: id as u32,
            log_probability: shares.get(id).copied().unwrap_or(f64::NEG_INFINITY),
        })
        .collect()
}
