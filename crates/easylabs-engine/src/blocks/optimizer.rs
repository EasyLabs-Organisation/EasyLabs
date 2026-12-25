//! `std.sgd` and `std.adamw`: the rules that change the trainable tensors.

use easylabs_api::{
    Block, BlockError, BlockFactory, BlockKind, BlockSpec, CheckCase, ExampleInput, Ops, Optimizer,
    PARAMETER, ParamGroup, ParamKind, ParamSpec, ParamStep, Params, StepInfo, TensorHandle,
};
use easylabs_ir::{DType, Dim, ParamValue, TensorType};
use std::collections::BTreeMap;

/// Reads a parameter that has to lie in `[low, high)` as the 32-bit number a step computes
/// with: a value just below `high` can round up to it, and is refused then.
fn within(params: &Params, name: &str, low: f64, high: f64) -> Result<f32, BlockError> {
    let value = params.float(name)?;
    let narrowed = value as f32;
    let used = f64::from(narrowed);
    if used >= low && used < high {
        return Ok(narrowed);
    }
    let rounded = if used.to_bits() == value.to_bits() {
        String::new()
    } else {
        format!(" (as a 32-bit number {narrowed})")
    };
    Err(BlockError::Param {
        param: name.to_owned(),
        reason: format!(
            "is {value}{rounded}, a number from {low} up to, but not including, {high} is needed"
        ),
    })
}

/// Whether weight decay shrinks a tensor of this group. Biases and gains are left alone:
/// shrinking them does not make a model simpler.
fn decays(group: ParamGroup) -> bool {
    matches!(group, ParamGroup::Weight | ParamGroup::Embedding)
}

/// The tensor an earlier step kept under `key`, or zeros in the shape of `like`.
fn kept_or_zeros(
    ops: &mut dyn Ops,
    key: &str,
    like: TensorHandle,
) -> Result<TensorHandle, BlockError> {
    match ops.state(key)? {
        Some(kept) => Ok(kept),
        None => Ok(ops.zeros_like(like)?),
    }
}

/// `first * weight + second * (1 - weight)`
fn blend(
    ops: &mut dyn Ops,
    first: TensorHandle,
    second: TensorHandle,
    weight: f32,
) -> Result<TensorHandle, BlockError> {
    let kept = ops.mul_scalar(first, weight)?;
    let added = ops.mul_scalar(second, 1.0 - weight)?;
    Ok(ops.add(kept, added)?)
}

/// Stochastic gradient descent: a step against the gradient, optionally with momentum and
/// weight decay.
struct Sgd {
    momentum: f32,
    weight_decay: f32,
}

impl Optimizer for Sgd {
    fn step(
        &mut self,
        ops: &mut dyn Ops,
        param: &ParamStep<'_>,
        info: &StepInfo,
    ) -> Result<TensorHandle, BlockError> {
        let mut direction = param.gradient;
        if self.weight_decay != 0.0 && decays(param.group) {
            let shrink = ops.mul_scalar(param.value, self.weight_decay)?;
            direction = ops.add(direction, shrink)?;
        }
        if self.momentum != 0.0 {
            let key = format!("velocity/{}", param.name);
            let velocity = kept_or_zeros(ops, &key, param.value)?;
            let carried = ops.mul_scalar(velocity, self.momentum)?;
            direction = ops.add(carried, direction)?;
            ops.set_state(&key, direction)?;
        }
        let change = ops.mul_scalar(direction, info.learning_rate)?;
        Ok(ops.sub(param.value, change)?)
    }
}

/// Adam with decoupled weight decay: a step whose size per element follows running means
/// of the gradient and of its square.
struct AdamW {
    beta1: f32,
    beta2: f32,
    epsilon: f32,
    weight_decay: f32,
}

impl Optimizer for AdamW {
    fn step(
        &mut self,
        ops: &mut dyn Ops,
        param: &ParamStep<'_>,
        info: &StepInfo,
    ) -> Result<TensorHandle, BlockError> {
        let (mean_key, square_key) = (
            format!("mean/{}", param.name),
            format!("square/{}", param.name),
        );
        let mean = kept_or_zeros(ops, &mean_key, param.value)?;
        let mean = blend(ops, mean, param.gradient, self.beta1)?;
        ops.set_state(&mean_key, mean)?;
        let square = kept_or_zeros(ops, &square_key, param.value)?;
        let squared_gradient = ops.square(param.gradient)?;
        let square = blend(ops, square, squared_gradient, self.beta2)?;
        ops.set_state(&square_key, square)?;

        // The running means start at zero; early steps are corrected for that.
        let steps = (info.step.saturating_add(1)) as f64;
        let mean_correction = 1.0 - f64::from(self.beta1).powf(steps);
        let square_correction = 1.0 - f64::from(self.beta2).powf(steps);
        let corrected_mean = ops.mul_scalar(mean, (1.0 / mean_correction) as f32)?;
        let corrected_square = ops.mul_scalar(square, (1.0 / square_correction) as f32)?;
        let spread = ops.sqrt(corrected_square)?;
        let spread = ops.add_scalar(spread, self.epsilon)?;
        let direction = ops.div(corrected_mean, spread)?;
        let change = ops.mul_scalar(direction, info.learning_rate)?;
        let mut renewed = ops.sub(param.value, change)?;
        if self.weight_decay != 0.0 && decays(param.group) {
            let shrink = ops.mul_scalar(param.value, info.learning_rate * self.weight_decay)?;
            renewed = ops.sub(renewed, shrink)?;
        }
        Ok(renewed)
    }
}

fn example() -> CheckCase {
    let parameter = ExampleInput {
        tensor_type: TensorType {
            dtype: DType::F32,
            shape: vec![Dim::Fixed(3), Dim::Fixed(4)],
        },
        low: -1.0,
        high: 1.0,
    };
    CheckCase {
        params: BTreeMap::new(),
        inputs: BTreeMap::from([(PARAMETER.to_owned(), parameter)]),
        sizes: BTreeMap::new(),
        steps: 4,
        learning_rate: 0.05,
    }
}

fn float(name: &str, default: f64, summary: &str) -> ParamSpec {
    ParamSpec::optional(name, ParamKind::Float, ParamValue::Float(default), summary)
}

/// The blocks of this file.
pub(super) fn blocks() -> Vec<Block> {
    const DECAY: &str = "How strongly every step pulls weights towards 0.";
    let sgd = Block {
        spec: BlockSpec {
            params: vec![
                float(
                    "momentum",
                    0.0,
                    "How much of the previous step is carried into the next one.",
                ),
                float("weight_decay", 0.0, DECAY).advanced(),
            ],
            ..BlockSpec::native(
                "std.sgd",
                BlockKind::Optimizer,
                "SGD",
                "The plainest rule: move every trainable number a small step in the direction \
                 that lowers the loss.",
            )
        },
        example: CheckCase {
            params: BTreeMap::from([("momentum".to_owned(), ParamValue::Float(0.9))]),
            ..example()
        },
        factory: BlockFactory::optimizer(|params| {
            Ok(Box::new(Sgd {
                momentum: within(params, "momentum", 0.0, 1.0)?,
                weight_decay: within(params, "weight_decay", 0.0, 1.0)?,
            }))
        }),
    };
    let adamw = Block {
        spec: BlockSpec {
            params: vec![
                float(
                    "beta1",
                    0.9,
                    "How long the running mean of the gradient remembers.",
                )
                .advanced(),
                float(
                    "beta2",
                    0.999,
                    "How long the running mean of the squared gradient remembers.",
                )
                .advanced(),
                float(
                    "epsilon",
                    1e-8,
                    "A small number that keeps the division safe.",
                )
                .advanced(),
                float("weight_decay", 0.01, DECAY),
            ],
            ..BlockSpec::native(
                "std.adamw",
                BlockKind::Optimizer,
                "AdamW",
                "Gives every trainable number its own step size, from how its gradient \
                 behaved so far. The usual choice for transformers.",
            )
        },
        example: example(),
        factory: BlockFactory::optimizer(|params| {
            let epsilon = params.float("epsilon")? as f32;
            if !(epsilon.is_finite() && epsilon > 0.0) {
                return Err(BlockError::Param {
                    param: "epsilon".to_owned(),
                    reason: format!("is {epsilon}, a small positive number is needed"),
                });
            }
            Ok(Box::new(AdamW {
                beta1: within(params, "beta1", 0.0, 1.0)?,
                beta2: within(params, "beta2", 0.0, 1.0)?,
                epsilon,
                weight_decay: within(params, "weight_decay", 0.0, 1.0)?,
            }))
        }),
    };
    vec![sgd, adamw]
}
