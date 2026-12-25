//! Helpers shared by the integration tests.
#![allow(dead_code)]

use easylabs_api::{Ops, RefOps, Registry, Sampler};
use easylabs_decode::{
    BigramModel, Clock, GenerateLimits, GenerateSettings, ModelError, NextTokenModel,
    register_samplers,
};
use easylabs_ir::{BlockId, BlockUse, ParamValue};
use easylabs_tokenizer::{ByteTokenizer, TokenizerLimits};
use std::{
    cell::{Cell, RefCell},
    collections::BTreeMap,
    rc::Rc,
    time::Duration,
};

/// The id of the end token of [`byte_tokenizer`]: the first special token.
pub const EOS: u32 = 256;

/// Tokenizer limits that refuse nothing the types can hold: the tests here are about
/// generating, not about the bounds of a tokenizer. (`easylabs-tokenizer` has no such value;
/// the caller decides.)
pub fn no_bounds() -> TokenizerLimits {
    TokenizerLimits {
        max_text_bytes: usize::MAX,
        max_vocab_size: usize::MAX,
        max_token_bytes: usize::MAX,
        max_vocabulary_bytes: usize::MAX,
        max_special_name_bytes: usize::MAX,
        max_file_bytes: u64::MAX,
    }
}

/// A byte tokenizer with one special token, `<eos>`: 257 tokens.
pub fn byte_tokenizer() -> ByteTokenizer {
    ByteTokenizer::new(&["<eos>"], &no_bounds()).unwrap()
}

/// A registry with the sampler blocks of this crate.
pub fn registry() -> Registry {
    let mut registry = Registry::new();
    register_samplers(&mut registry).unwrap();
    registry
}

/// The use of a block with these parameters.
pub fn block_use(id: &str, params: &[(&str, ParamValue)]) -> BlockUse {
    BlockUse {
        id: BlockId::new(id),
        params: params
            .iter()
            .map(|(name, value)| ((*name).to_owned(), value.clone()))
            .collect::<BTreeMap<_, _>>(),
    }
}

/// Generous limits: 64 new tokens, an hour, 1024 bytes of prompt.
pub fn roomy_limits() -> GenerateLimits {
    GenerateLimits {
        max_new_tokens: 64,
        time_limit: Duration::from_secs(3600),
        max_prompt_bytes: 1024,
    }
}

/// Settings that stop at `<eos>` and keep three alternatives per token.
pub fn settings(sampler: BlockUse, seed: u64) -> GenerateSettings {
    GenerateSettings {
        sampler,
        seed,
        limits: roomy_limits(),
        start_token: None,
        end_tokens: vec!["<eos>".to_owned()],
        alternatives: 3,
    }
}

/// The logit every transition of [`spelling_model`] gets that is not part of the word.
pub const BACKGROUND: f32 = 0.0;
/// The logit of the transitions that spell the word.
pub const STRONG: f32 = 10.0;

/// A bigram model over the 257 tokens of [`byte_tokenizer`] in which each token of
/// `chain` is followed by the next one with the logit [`STRONG`]; every other next token has
/// the logit [`BACKGROUND`]. The last token of `chain` is followed by `<eos>`.
///
/// No token may occur twice in `chain`, so that the most likely successor of each token is
/// unique.
pub fn spelling_model(chain: &[u32], context_length: usize) -> BigramModel {
    let vocab = 257;
    let mut table = vec![BACKGROUND; vocab * vocab];
    let mut successors: Vec<(u32, u32)> = chain.windows(2).map(|pair| (pair[0], pair[1])).collect();
    if let Some(last) = chain.last() {
        successors.push((*last, EOS));
    }
    for (from, to) in successors {
        table[from as usize * vocab + to as usize] = STRONG;
    }
    BigramModel::new(vocab, context_length, table).unwrap()
}

/// A clock whose time only moves when a test moves it.
#[derive(Debug, Clone, Default)]
pub struct ManualClock {
    now: Rc<Cell<Duration>>,
}

impl ManualClock {
    /// Moves the time forward.
    pub fn advance(&self, by: Duration) {
        self.now.set(self.now.get() + by);
    }
}

impl Clock for ManualClock {
    fn now(&self) -> Duration {
        self.now.get()
    }
}

/// A model that passes every call to an inner model, records the context it was given and
/// moves a clock forward by a fixed time per call.
pub struct Recording<M> {
    pub inner: M,
    pub contexts: Rc<RefCell<Vec<Vec<u32>>>>,
    pub clock: Option<(ManualClock, Duration)>,
}

impl<M> Recording<M> {
    pub fn new(inner: M) -> Self {
        Self {
            inner,
            contexts: Rc::default(),
            clock: None,
        }
    }
}

impl<M: NextTokenModel> NextTokenModel for Recording<M> {
    fn vocab_size(&self) -> usize {
        self.inner.vocab_size()
    }

    fn context_length(&self) -> usize {
        self.inner.context_length()
    }

    fn next_logits(&mut self, context: &[u32]) -> Result<Vec<f32>, ModelError> {
        self.contexts.borrow_mut().push(context.to_vec());
        if let Some((clock, step)) = &self.clock {
            clock.advance(*step);
        }
        self.inner.next_logits(context)
    }
}

/// Samples one token per row of `rows` with `sampler` on fresh reference operations seeded
/// with `seed`, and returns the chosen ids.
pub fn sample_rows(sampler: &mut dyn Sampler, rows: &[Vec<f32>], seed: u64) -> Vec<u32> {
    let vocab = rows[0].len();
    let flat: Vec<f32> = rows.iter().flatten().copied().collect();
    let mut ops = RefOps::new(seed);
    let logits = ops.tensor_f32(&[rows.len(), vocab], &flat).unwrap();
    let chosen = sampler.sample(&mut ops, logits).unwrap();
    assert_eq!(ops.shape(chosen).unwrap(), [rows.len()]);
    assert_eq!(ops.dtype(chosen).unwrap(), easylabs_ir::DType::I64);
    ops.read(chosen)
        .unwrap()
        .into_iter()
        .map(|id| {
            assert!(id >= 0.0 && id.fract() == 0.0, "{id}");
            id as u32
        })
        .collect()
}

/// `n` copies of the same row.
pub fn repeated(row: &[f32], n: usize) -> Vec<Vec<f32>> {
    vec![row.to_vec(); n]
}

/// The natural logarithm of `value` as an `f32` logit.
pub fn ln(value: f64) -> f32 {
    value.ln() as f32
}

/// Asserts that two numbers differ by at most `tolerance`.
pub fn close(found: f64, expected: f64, tolerance: f64) {
    assert!(
        (found - expected).abs() <= tolerance,
        "found {found}, expected {expected} within {tolerance}"
    );
}
