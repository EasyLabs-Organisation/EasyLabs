//! A rough estimate of the memory a run needs, as a range.
//!
//! **This is an estimate, not a measurement.** It gives a lower and an upper bound, and
//! the true need of a run can lie outside them: the engine, its memory pool and the
//! driver add costs the formula does not know. Every result carries
//! [`EstimateNature::RoughEstimate`] so that no interface shows it as a fact.
//!
//! # The formula (version 1)
//!
//! Symbols: `P` parameters, `b` bytes per value of the data type (4 for `f32`, 2 for `f16`
//! and `bf16`), `B` batch, `T` context length, and for the model shape `L` layers, `h`
//! hidden size and `a` attention heads. All sizes are in bytes.
//!
//! | Part | Training | Inference |
//! |---|---|---|
//! | weights `W` | `P·b` | `P·b` |
//! | gradients `G` | `P·b` | 0 |
//! | optimizer state `O` | `P·4·m`; `m` = 0 SGD, 1 SGD with momentum, 2 Adam | 0 |
//! | activations, low `A₋` | `L·B·T·10h·b` | `2·L·B·T·h·b + B·T·4h·b` |
//! | activations, high `A₊` | `L·B·T·(17h + 2.5·a·T)·b` | `2·L·B·T·h·b + B·T·(8h + a·T)·b` |
//!
//! - **low** = `W + G + O + A₋`
//! - **high** = `(W + G + O + A₊) · 1.25`, rounded up to a whole byte
//!
//! Where the numbers come from:
//!
//! - The optimizer state is kept in `f32` (4 bytes) whatever the data type of the
//!   weights: one value per parameter for momentum, two (first and second moment) for
//!   Adam.
//! - With a 16-bit data type the formula counts weights and gradients at 2 bytes. Training
//!   in mixed precision usually also keeps an `f32` copy of the weights (`P·4` more bytes);
//!   the formula does not count it, so for such training the estimate is low by that much.
//! - Training, high: a transformer layer that keeps every intermediate value for the
//!   backward pass stores about `34h + 5aT` bytes per token at 16-bit precision
//!   (Korthikanti et al., *Reducing Activation Recomputation in Large Transformer
//!   Models*, 2022), that is `17h + 2.5aT` values; the last term is the attention matrix.
//! - Training, low: an engine that keeps only the inputs of the matrix products and no
//!   attention matrix; taken as `10h` values per token and layer.
//! - Inference: the key-value cache (`2·L·B·T·h` values) plus the working values of one
//!   layer at a time: at least the widest intermediate (`4h`), at most input, query, key,
//!   value, the feed-forward intermediate and the attention matrix (`8h + aT`).
//! - The factor 1.25 on the upper bound stands for the memory pool of the engine, for
//!   alignment and for buffers the formula does not name.
//!
//! Without the model shape the activations are unknown: the estimate then has a lower
//! bound only (`W + G + O`) and lists [`MissingInput::ModelShape`].

use crate::DevicesError;
use serde::{Deserialize, Serialize};

/// The version of the formula above.
pub const FORMULA_VERSION: u32 = 1;

/// The data type of weights and activations.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DType {
    /// 32-bit floating point.
    F32,
    /// 16-bit floating point.
    F16,
    /// 16-bit brain floating point.
    Bf16,
}

impl DType {
    /// Bytes per value.
    pub fn bytes(self) -> u64 {
        match self {
            Self::F32 => 4,
            Self::F16 | Self::Bf16 => 2,
        }
    }
}

/// The optimizer of a training run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Optimizer {
    /// Plain gradient descent: no state.
    Sgd,
    /// Gradient descent with momentum: one value per parameter.
    SgdMomentum,
    /// Adam or AdamW: two values per parameter.
    Adam,
}

impl Optimizer {
    /// The `f32` values the optimizer keeps per parameter.
    pub fn state_values(self) -> u64 {
        match self {
            Self::Sgd => 0,
            Self::SgdMomentum => 1,
            Self::Adam => 2,
        }
    }
}

/// What a run does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case", deny_unknown_fields)]
pub enum Mode {
    /// Only computing outputs.
    Inference,
    /// Training.
    Training {
        /// The optimizer.
        optimizer: Optimizer,
    },
}

/// The shape of a transformer-like model.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModelShape {
    /// Layers.
    pub layers: u32,
    /// Hidden size.
    pub hidden: u32,
    /// Attention heads.
    pub heads: u32,
}

/// What a run is planned to be.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RunPlan {
    /// Parameters of the model.
    pub parameters: u64,
    /// The data type.
    pub dtype: DType,
    /// Sequences per step.
    pub batch: u32,
    /// Tokens per sequence.
    pub context: u32,
    /// Training or inference.
    pub mode: Mode,
    /// The model shape; without it the activations are unknown.
    pub shape: Option<ModelShape>,
}

/// Marks a value as an estimate.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EstimateNature {
    /// A rough estimate by the formula of this module; not a measurement.
    RoughEstimate,
}

/// An input the estimate lacks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MissingInput {
    /// Layers, hidden size and heads; without them there is no upper bound.
    ModelShape,
}

/// The parts of an estimate, in bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EstimateParts {
    /// The weights.
    pub weights: u64,
    /// The gradients.
    pub gradients: u64,
    /// The optimizer state.
    pub optimizer_state: u64,
    /// The activations, low.
    pub activations_low: Option<u64>,
    /// The activations, high, before the factor 1.25.
    pub activations_high: Option<u64>,
}

/// The estimated memory of a run, as a range in bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MemoryEstimate {
    /// Always [`EstimateNature::RoughEstimate`].
    pub nature: EstimateNature,
    /// The version of the formula.
    pub formula_version: u32,
    /// The lower bound.
    pub low_bytes: u64,
    /// The upper bound; `None` when an input is missing.
    pub high_bytes: Option<u64>,
    /// The parts.
    pub parts: EstimateParts,
    /// What the estimate lacks.
    pub missing: Option<MissingInput>,
}

/// Estimates the memory `plan` needs.
///
/// # Errors
///
/// [`DevicesError::InvalidInput`] for a parameter count, batch, context or shape value of
/// zero, and [`DevicesError::EstimateOverflow`] beyond 2^64 bytes.
pub fn estimate(plan: &RunPlan) -> Result<MemoryEstimate, DevicesError> {
    let positive = |value: u64, field: &'static str| {
        if value == 0 {
            Err(DevicesError::InvalidInput {
                field,
                reason: "must be greater than zero",
            })
        } else {
            Ok(u128::from(value))
        }
    };
    let p = positive(plan.parameters, "parameters")?;
    let batch = positive(plan.batch.into(), "batch")?;
    let context = positive(plan.context.into(), "context")?;
    let b = u128::from(plan.dtype.bytes());

    let weights = product(&[p, b])?;
    let (gradients, optimizer_state) = match plan.mode {
        Mode::Inference => (0, 0),
        Mode::Training { optimizer } => (
            product(&[p, b])?,
            product(&[p, 4, u128::from(optimizer.state_values())])?,
        ),
    };
    let fixed = sum(&[weights, gradients, optimizer_state])?;

    let activations = match plan.shape {
        None => None,
        Some(shape) => {
            let layers = positive(shape.layers.into(), "shape.layers")?;
            let h = positive(shape.hidden.into(), "shape.hidden")?;
            let heads = positive(shape.heads.into(), "shape.heads")?;
            let tokens = product(&[batch, context])?;
            let attention = product(&[heads, context])?;
            Some(match plan.mode {
                Mode::Training { .. } => {
                    // 17h + 2.5aT values, written as (34h + 5aT) / 2.
                    let per_token = sum(&[product(&[34, h])?, product(&[5, attention])?])?;
                    (
                        product(&[layers, tokens, 10, h, b])?,
                        product(&[layers, tokens, per_token, b])?.div_ceil(2),
                    )
                }
                Mode::Inference => {
                    let cache = product(&[2, layers, tokens, h, b])?;
                    let widest = sum(&[product(&[8, h])?, attention])?;
                    (
                        sum(&[cache, product(&[tokens, 4, h, b])?])?,
                        sum(&[cache, product(&[tokens, widest, b])?])?,
                    )
                }
            })
        }
    };

    let fit = |value: u128| u64::try_from(value).map_err(|_| DevicesError::EstimateOverflow);
    let (low, high) = match activations {
        None => (fixed, None),
        Some((low, high)) => (
            sum(&[fixed, low])?,
            Some(product(&[sum(&[fixed, high])?, 5])?),
        ),
    };
    Ok(MemoryEstimate {
        nature: EstimateNature::RoughEstimate,
        formula_version: FORMULA_VERSION,
        low_bytes: fit(low)?,
        high_bytes: high.map(|high| fit(high.div_ceil(4))).transpose()?,
        parts: EstimateParts {
            weights: fit(weights)?,
            gradients: fit(gradients)?,
            optimizer_state: fit(optimizer_state)?,
            activations_low: activations.map(|(low, _)| fit(low)).transpose()?,
            activations_high: activations.map(|(_, high)| fit(high)).transpose()?,
        },
        missing: plan.shape.is_none().then_some(MissingInput::ModelShape),
    })
}

/// The product of `factors`, or an overflow error.
fn product(factors: &[u128]) -> Result<u128, DevicesError> {
    factors.iter().try_fold(1_u128, |total, factor| {
        total
            .checked_mul(*factor)
            .ok_or(DevicesError::EstimateOverflow)
    })
}

/// The sum of `terms`, or an overflow error.
fn sum(terms: &[u128]) -> Result<u128, DevicesError> {
    terms.iter().try_fold(0_u128, |total, term| {
        total
            .checked_add(*term)
            .ok_or(DevicesError::EstimateOverflow)
    })
}
