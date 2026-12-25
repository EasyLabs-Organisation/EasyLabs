//! The samplers as blocks of the registry.

use crate::{ChainSampler, DecodeError, ParamRange, SamplerSettings};
use easylabs_api::{
    Block, BlockError, BlockFactory, BlockKind, BlockSpec, CheckCase, ExampleInput, LOGITS,
    ParamKind, ParamSpec, Params, Registry, RegistryError, Sampler,
};
use easylabs_ir::{DType, Dim, ParamValue, TensorType};
use std::collections::BTreeMap;

/// The ids of the sampler blocks.
pub mod block_ids {
    /// Always the most likely token.
    pub const GREEDY: &str = "decode.greedy";
    /// Sampling with a temperature.
    pub const TEMPERATURE: &str = "decode.temperature";
    /// Sampling from the k most likely tokens.
    pub const TOP_K: &str = "decode.top_k";
    /// Sampling from the smallest set of tokens that reaches a share (nucleus sampling).
    pub const TOP_P: &str = "decode.top_p";
    /// Sampling from the tokens that reach a share of the best one.
    pub const MIN_P: &str = "decode.min_p";
    /// Sampling with a penalty for tokens seen before.
    pub const REPETITION_PENALTY: &str = "decode.repetition_penalty";
    /// Every filter in the fixed order of the chain.
    pub const CHAIN: &str = "decode.chain";
}

/// One parameter: its range and what it does.
struct Setting {
    range: ParamRange,
    kind: ParamKind,
    explanation: &'static str,
}

const TEMPERATURE: Setting = Setting {
    range: ParamRange::TEMPERATURE,
    kind: ParamKind::Float,
    explanation: "Divides the logits before sampling. Below 1 the likely tokens become more \
                  likely, above 1 the choice becomes more even; 0 always takes the most \
                  likely token.",
};
const TOP_K: Setting = Setting {
    range: ParamRange::TOP_K,
    kind: ParamKind::Int,
    explanation: "Keeps only this many of the most likely tokens; 0 keeps all, and a number \
                  larger than the vocabulary keeps all.",
};
const TOP_P: Setting = Setting {
    range: ParamRange::TOP_P,
    kind: ParamKind::Float,
    explanation: "Keeps the most likely tokens until their shares add up to this value; the \
                  token that reaches it stays. 1 keeps all.",
};
const MIN_P: Setting = Setting {
    range: ParamRange::MIN_P,
    kind: ParamKind::Float,
    explanation: "Keeps only tokens whose share is at least this part of the share of the \
                  most likely token; 0 keeps all.",
};
const PENALTY: Setting = Setting {
    range: ParamRange::REPETITION_PENALTY,
    kind: ParamKind::Float,
    explanation: "Divides the chance of every token already in view (among the tokens the \
                  model reads) by this value, whatever the sign of its logit; 1 is off, below \
                  1 favours repetition. It comes before the temperature, so at temperature T \
                  the chance is divided by this value to the power 1/T.",
};

impl Setting {
    /// The parameter with this default, its explanation followed by its range.
    fn spec(&self, default: ParamValue) -> ParamSpec {
        let summary = format!("{} Range: {}.", self.explanation, self.range.describe());
        ParamSpec::optional(self.range.name, self.kind, default, &summary)
    }
}

/// The settings a block reads from its parameters, starting from `base`.
fn read_settings(params: &Params, base: SamplerSettings) -> Result<SamplerSettings, BlockError> {
    let float = |name: &str, fallback: f64| match params.get(name) {
        Some(_) => params.float(name),
        None => Ok(fallback),
    };
    let top_k = match params.get(TOP_K.range.name) {
        Some(_) => {
            let value = params.int(TOP_K.range.name)?;
            usize::try_from(value).map_err(|_| BlockError::Param {
                param: TOP_K.range.name.to_owned(),
                reason: format!("is {value}, a number {} is needed", TOP_K.range.describe()),
            })?
        }
        None => base.top_k,
    };
    Ok(SamplerSettings {
        repetition_penalty: float(PENALTY.range.name, base.repetition_penalty)?,
        temperature: float(TEMPERATURE.range.name, base.temperature)?,
        top_k,
        top_p: float(TOP_P.range.name, base.top_p)?,
        min_p: float(MIN_P.range.name, base.min_p)?,
    })
}

/// Builds the sampler of a block from its parameters.
fn build(params: &Params, base: SamplerSettings) -> Result<Box<dyn Sampler>, BlockError> {
    let settings = read_settings(params, base)?;
    let sampler = ChainSampler::new(settings).map_err(DecodeError::into_block_error)?;
    Ok(Box::new(sampler))
}

/// The example `check_block` runs: logits of shape `[batch, 7]` with values from -4 to 4.
fn example() -> CheckCase {
    CheckCase {
        inputs: BTreeMap::from([(
            LOGITS.to_owned(),
            ExampleInput {
                tensor_type: TensorType {
                    dtype: DType::F32,
                    shape: vec![Dim::Symbol("batch".to_owned()), Dim::Fixed(7)],
                },
                low: -4.0,
                high: 4.0,
            },
        )]),
        sizes: BTreeMap::from([("batch".to_owned(), 3)]),
        ..CheckCase::default()
    }
}

/// A sampler block whose parameters fill `base`.
fn block(
    id: &str,
    title: &str,
    summary: &str,
    params: Vec<ParamSpec>,
    base: SamplerSettings,
) -> Block {
    Block {
        spec: BlockSpec {
            params,
            ..BlockSpec::native(id, BlockKind::Sampler, title, summary)
        },
        example: example(),
        factory: BlockFactory::sampler(move |params| build(params, base)),
    }
}

/// Every sampler block of this crate.
///
/// Every block is the filter chain of [`SamplerSettings`] with some filters fixed to off;
/// `decode.chain` offers all of them, with the defaults temperature 0.8, top-k 40, top-p
/// 0.95, min-p 0.05 and no penalty.
pub fn sampler_blocks() -> Vec<Block> {
    let off = SamplerSettings::default();
    let float = ParamValue::Float;
    vec![
        block(
            block_ids::GREEDY,
            "Greedy",
            "Always takes the most likely token; of equal ones the one with the lowest id. \
             Draws no random number.",
            Vec::new(),
            SamplerSettings::greedy(),
        ),
        block(
            block_ids::TEMPERATURE,
            "Temperature",
            "Draws the next token from the softmax of the logits divided by the temperature.",
            vec![TEMPERATURE.spec(float(0.8))],
            off,
        ),
        block(
            block_ids::TOP_K,
            "Top-k",
            "Draws the next token from the k most likely ones.",
            vec![
                TOP_K.spec(ParamValue::Int(40)),
                TEMPERATURE.spec(float(1.0)).advanced(),
            ],
            off,
        ),
        block(
            block_ids::TOP_P,
            "Top-p (nucleus)",
            "Draws the next token from the smallest set of most likely tokens whose shares \
             reach p.",
            vec![
                TOP_P.spec(float(0.95)),
                TEMPERATURE.spec(float(1.0)).advanced(),
            ],
            off,
        ),
        block(
            block_ids::MIN_P,
            "Min-p",
            "Draws the next token from those whose share is at least min-p times the share of \
             the most likely token.",
            vec![
                MIN_P.spec(float(0.05)),
                TEMPERATURE.spec(float(1.0)).advanced(),
            ],
            off,
        ),
        block(
            block_ids::REPETITION_PENALTY,
            "Repetition penalty",
            "Divides the chance of every token already in view by the penalty, then draws the \
             next token.",
            vec![
                PENALTY.spec(float(1.1)),
                TEMPERATURE.spec(float(1.0)).advanced(),
            ],
            off,
        ),
        block(
            block_ids::CHAIN,
            "Sampling chain",
            "Applies, in this order, repetition penalty, temperature, top-k, top-p and min-p, \
             then draws the next token.",
            vec![
                PENALTY.spec(float(1.0)).advanced(),
                TEMPERATURE.spec(float(0.8)),
                TOP_K.spec(ParamValue::Int(40)),
                TOP_P.spec(float(0.95)),
                MIN_P.spec(float(0.05)),
            ],
            off,
        ),
    ]
}

/// Registers every sampler block of this crate. The first refusal ends the registration;
/// blocks registered before it stay.
pub fn register_samplers(registry: &mut Registry) -> Result<(), RegistryError> {
    for block in sampler_blocks() {
        registry.register(block)?;
    }
    Ok(())
}
