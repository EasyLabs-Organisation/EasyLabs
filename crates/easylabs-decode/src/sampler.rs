//! The filter chain as a [`Sampler`]: logits in, one token id per position out.

use crate::{DecodeError, SamplerSettings};
use easylabs_api::{BlockError, Distribution, LOGITS, Ops, Sampler, TensorHandle};
use easylabs_ir::DType;

/// The state key under which a sampler finds the tokens seen so far, for the repetition
/// penalty: a [`DType::I64`] tensor with one axis, read with [`Ops::state`].
///
/// The generation loop of this crate writes the tokens the model is shown into it before
/// every choice. Without it, nothing is penalised. A history belongs to one sequence: with
/// the penalty on and a history given, the logits have to hold one row, since several rows
/// would each need their own history.
pub const HISTORY_KEY: &str = "decode.history";

/// A sampler that applies the filter chain of [`SamplerSettings`] to every position.
///
/// The [`Ops`] vocabulary has no sorting, no cumulative sum and no draw from a
/// categorical distribution, so the sampler reads the logits into main memory once
/// ([`Ops::read`]), filters there, and hands the chosen ids back as a new tensor. Its random
/// numbers come from [`Ops::random`]: one uniform number per position and call, unless the
/// temperature is 0, so a run repeats with its seed.
#[derive(Debug, Clone, PartialEq)]
pub struct ChainSampler {
    settings: SamplerSettings,
}

impl ChainSampler {
    /// A sampler with these settings; settings outside their range are refused.
    pub fn new(settings: SamplerSettings) -> Result<Self, DecodeError> {
        settings.check()?;
        Ok(Self { settings })
    }

    /// The settings of the sampler.
    pub fn settings(&self) -> &SamplerSettings {
        &self.settings
    }

    fn choose(&self, ops: &mut dyn Ops, logits: TensorHandle) -> Result<TensorHandle, DecodeError> {
        let dtype = ops.dtype(logits)?;
        if dtype != DType::F32 {
            return Err(input_error(format!("holds {dtype} values; logits are f32")));
        }
        let mut positions = ops.shape(logits)?;
        let Some(vocabulary) = positions.pop() else {
            return Err(input_error(
                "has no axis; the vocabulary has to be its last axis".to_owned(),
            ));
        };
        if vocabulary == 0 {
            return Err(DecodeError::EmptyVocabulary);
        }
        let values = ops.read(logits)?;
        let rows = values.len() / vocabulary;
        let history = read_history(ops, vocabulary)?;
        if rows > 1 && !history.is_empty() && self.settings.repetition_penalty != 1.0 {
            return Err(DecodeError::History {
                reason: format!(
                    "it belongs to one sequence, but the logits hold {rows} rows; each row \
                     needs a choice of its own with its own history"
                ),
            });
        }
        let uniforms = if self.settings.needs_random() && rows > 0 {
            let drawn = ops.random(
                Distribution::Uniform {
                    low: 0.0,
                    high: 1.0,
                },
                &[rows],
            )?;
            ops.read(drawn)?
        } else {
            Vec::new()
        };
        let mut chosen = Vec::with_capacity(rows);
        for (index, row) in values.chunks_exact(vocabulary).enumerate() {
            let distribution = self.settings.distribution(row, &history)?;
            let uniform = uniforms.get(index).copied().unwrap_or(0.0);
            chosen.push(i64::from(distribution.choose(uniform)?));
        }
        Ok(ops.tensor_i64(&positions, &chosen)?)
    }
}

impl Sampler for ChainSampler {
    fn sample(
        &mut self,
        ops: &mut dyn Ops,
        logits: TensorHandle,
    ) -> Result<TensorHandle, BlockError> {
        self.choose(ops, logits)
            .map_err(DecodeError::into_block_error)
    }
}

/// The error for logits of the wrong form.
fn input_error(reason: String) -> DecodeError {
    DecodeError::Sampler(BlockError::Input {
        input: LOGITS.to_owned(),
        reason,
    })
}

/// The tokens under [`HISTORY_KEY`], checked against the vocabulary; none if the key holds
/// nothing.
fn read_history(ops: &mut dyn Ops, vocabulary: usize) -> Result<Vec<u32>, DecodeError> {
    let Some(kept) = ops.state(HISTORY_KEY)? else {
        return Ok(Vec::new());
    };
    let dtype = ops.dtype(kept)?;
    if dtype != DType::I64 {
        return Err(DecodeError::History {
            reason: format!("it holds {dtype} values, token ids are i64"),
        });
    }
    ops.read(kept)?
        .into_iter()
        .map(|value| {
            let whole = value.is_finite() && value.fract() == 0.0 && value >= 0.0;
            match u32::try_from(value as i64) {
                Ok(id) if whole && (id as usize) < vocabulary => Ok(id),
                _ => Err(DecodeError::History {
                    reason: format!(
                        "it holds the token {value}, the vocabulary has {vocabulary} tokens"
                    ),
                }),
            }
        })
        .collect()
}
