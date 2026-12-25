//! A script as a loss, metric, optimizer, schedule or sampler.

use super::{ScriptInstance, with_tensors};
use crate::contract::{ACCEPTS, LEARNING_RATE, LOSS, MEASURE, SAMPLE, STEP, STEP_ALL};
use crate::dispatch::Allowance;
use crate::error::{Fault, Report, ScriptError};
use crate::exact;
use crate::protocol::Context;
use crate::types::{self, wrong_result};
use crate::value::Value;
use crate::worker::group_name;
use easylabs_api::{
    BlockError, BlockKind, Expected, HostTensor, Loss, Metric, Ops, Optimizer, ParamStep,
    Reevaluate, Sampler, Schedule, SchedulePoint, StepInfo, TensorHandle, shape,
};
use easylabs_ir::{DType, TensorType};

impl ScriptInstance {
    /// Refuses a step count beyond the largest whole number of the script language before
    /// the script runs, whether it reads the count or not, as `learning_rate` does.
    fn check_step(&self, step: u64) -> Result<(), BlockError> {
        match i64::try_from(step) {
            Ok(_) => Ok(()),
            Err(_) => Err(self.fail(count_too_large("step", step))),
        }
    }

    /// Checks that a prediction and a target fit, with `accepts` of the script if it has one.
    fn accepts_pair(
        &self,
        kind: BlockKind,
        prediction: &TensorType,
        target: &TensorType,
    ) -> Result<(), BlockError> {
        self.require_kind(kind)?;
        if !self.defined.accepts {
            return default_accepts(prediction, target);
        }
        let args = vec![types::type_value(prediction), types::type_value(target)];
        match self.describe(&ACCEPTS, args)? {
            Value::Bool(true) => Ok(()),
            Value::Bool(false) => Err(BlockError::Invalid {
                reason: "the script refuses a prediction and a target of these types".to_owned(),
            }),
            Value::Text(reason) => Err(BlockError::Invalid { reason }),
            other => Err(self.fail(wrong_result(
                ACCEPTS.name,
                other.describe(),
                ACCEPTS.returns,
            ))),
        }
    }

    /// Runs a function that compares a prediction with a target.
    fn compare(
        &self,
        kind: BlockKind,
        ops: &mut dyn Ops,
        entry: &crate::contract::Entry,
        prediction: TensorHandle,
        target: TensorHandle,
    ) -> Result<TensorHandle, BlockError> {
        self.require_kind(kind)?;
        let args = vec![Value::Tensor(prediction), Value::Tensor(target)];
        let mut allowance = self.host.allowance();
        let value = self.run(
            Some(&mut *ops),
            None,
            entry,
            args,
            (with_tensors(), &mut allowance),
        )?;
        let tensor = self.checked(types::tensor_from(value, entry.name, entry.returns))?;
        self.keep(ops, allowance)?;
        Ok(tensor)
    }

    /// Runs `step` of the script for one tensor, as part of a call of a block method.
    fn step_one(
        &self,
        ops: &mut dyn Ops,
        param: &ParamStep<'_>,
        info: &StepInfo,
        allowance: &mut Allowance,
    ) -> Result<TensorHandle, BlockError> {
        let context = Context {
            step: Some(info.step),
            param: Some((param.name.to_owned(), param.group)),
            ..with_tensors()
        };
        let args = vec![
            Value::Tensor(param.value),
            Value::Tensor(param.gradient),
            Value::Float(f64::from(info.learning_rate)),
        ];
        let value = self.run(Some(ops), None, &STEP, args, (context, allowance))?;
        self.checked(types::tensor_from(value, STEP.name, STEP.returns))
    }

    /// Runs `step_all` of the script, as part of a call of a block method; `reevaluate` is
    /// available to it only if given.
    fn step_every(
        &self,
        ops: &mut dyn Ops,
        params: &[ParamStep<'_>],
        (info, reevaluate): (&StepInfo, Option<&mut Reevaluate<'_>>),
        allowance: &mut Allowance,
    ) -> Result<Vec<TensorHandle>, BlockError> {
        let context = Context {
            step: Some(info.step),
            reevaluate: reevaluate.is_some(),
            ..with_tensors()
        };
        let list = params
            .iter()
            .map(|param| {
                Value::map([
                    ("name", Value::Text(param.name.to_owned())),
                    ("group", Value::Text(group_name(param.group).to_owned())),
                    ("value", Value::Tensor(param.value)),
                    ("gradient", Value::Tensor(param.gradient)),
                ])
            })
            .collect();
        let args = vec![
            Value::Array(list),
            Value::Float(f64::from(info.learning_rate)),
        ];
        let value = self.run(Some(ops), reevaluate, &STEP_ALL, args, (context, allowance))?;
        let tensors = self.checked(types::tensor_list_from(
            value,
            STEP_ALL.name,
            STEP_ALL.returns,
        ))?;
        if tensors.len() != params.len() {
            return Err(self.fail(wrong_result(
                STEP_ALL.name,
                format!(
                    "{} tensors for {} trainable tensors",
                    tensors.len(),
                    params.len()
                ),
                "one tensor for every entry of `params`, in the same order",
            )));
        }
        Ok(tensors)
    }
}

/// Without `accepts` in the script: both hold `f32` and their shapes broadcast.
fn default_accepts(prediction: &TensorType, target: &TensorType) -> Result<(), BlockError> {
    for (name, tensor_type) in [("prediction", prediction), ("target", target)] {
        if tensor_type.dtype != DType::F32 {
            return Err(BlockError::Input {
                input: name.to_owned(),
                reason: format!(
                    "holds {} values, but the script expects f32; a script that takes other \
                     types defines `fn accepts(prediction, target)`",
                    crate::worker::dtype_name(tensor_type.dtype)
                ),
            });
        }
    }
    shape::broadcast(&prediction.shape, &target.shape)
        .map(|_| ())
        .map_err(BlockError::from)
}

impl Loss for ScriptInstance {
    fn accepts(&self, prediction: &TensorType, target: &TensorType) -> Result<(), BlockError> {
        self.accepts_pair(BlockKind::Loss, prediction, target)
    }

    fn loss(
        &mut self,
        ops: &mut dyn Ops,
        prediction: TensorHandle,
        target: TensorHandle,
    ) -> Result<TensorHandle, BlockError> {
        self.compare(BlockKind::Loss, ops, &LOSS, prediction, target)
    }

    /// The script computed again in `f64` with bounds for its rounding, and held to the
    /// function `reference` of its author where it has one.
    fn reference(
        &self,
        prediction: &HostTensor,
        target: &HostTensor,
    ) -> Option<Result<Expected, BlockError>> {
        self.compared_again(BlockKind::Loss, &LOSS, [prediction, target])
    }
}

impl Metric for ScriptInstance {
    fn accepts(&self, prediction: &TensorType, target: &TensorType) -> Result<(), BlockError> {
        self.accepts_pair(BlockKind::Metric, prediction, target)
    }

    fn measure(
        &mut self,
        ops: &mut dyn Ops,
        prediction: TensorHandle,
        target: TensorHandle,
    ) -> Result<TensorHandle, BlockError> {
        self.compare(BlockKind::Metric, ops, &MEASURE, prediction, target)
    }

    /// As for a loss.
    fn reference(
        &self,
        prediction: &HostTensor,
        target: &HostTensor,
    ) -> Option<Result<Expected, BlockError>> {
        self.compared_again(BlockKind::Metric, &MEASURE, [prediction, target])
    }
}

impl Optimizer for ScriptInstance {
    /// Runs `step` of the script; a script with only `step_all` gets a list of one tensor
    /// and cannot evaluate the loss again.
    fn step(
        &mut self,
        ops: &mut dyn Ops,
        param: &ParamStep<'_>,
        info: &StepInfo,
    ) -> Result<TensorHandle, BlockError> {
        self.require_kind(BlockKind::Optimizer)?;
        self.check_step(info.step)?;
        let mut allowance = self.host.allowance();
        let tensor = if self.defined.step {
            self.step_one(&mut *ops, param, info, &mut allowance)?
        } else {
            let mut tensors = self.step_every(
                &mut *ops,
                std::slice::from_ref(param),
                (info, None),
                &mut allowance,
            )?;
            tensors.pop().ok_or_else(|| {
                self.fail(wrong_result(
                    STEP_ALL.name,
                    "an empty list",
                    STEP_ALL.returns,
                ))
            })?
        };
        self.keep(ops, allowance)?;
        Ok(tensor)
    }

    /// Runs `step_all` of the script; a script with only `step` has it run for each tensor.
    /// Either way it is one call: all functions it runs share one allowance, and the
    /// states are kept only once every tensor is done.
    fn step_all(
        &mut self,
        ops: &mut dyn Ops,
        params: &[ParamStep<'_>],
        info: &StepInfo,
        reevaluate: &mut Reevaluate<'_>,
    ) -> Result<Vec<TensorHandle>, BlockError> {
        self.require_kind(BlockKind::Optimizer)?;
        self.check_step(info.step)?;
        let mut allowance = self.host.allowance();
        let tensors = if self.defined.step_all {
            self.step_every(&mut *ops, params, (info, Some(reevaluate)), &mut allowance)?
        } else {
            params
                .iter()
                .map(|param| self.step_one(&mut *ops, param, info, &mut allowance))
                .collect::<Result<Vec<_>, _>>()?
        };
        self.keep(ops, allowance)?;
        Ok(tensors)
    }
}

impl Schedule for ScriptInstance {
    fn learning_rate(&mut self, ops: &mut dyn Ops, at: &SchedulePoint) -> Result<f32, BlockError> {
        self.require_kind(BlockKind::Schedule)?;
        let args = self.checked(counts(at))?.to_vec();
        let mut allowance = self.host.allowance();
        let value = self.run(
            Some(&mut *ops),
            None,
            &LEARNING_RATE,
            args,
            (with_tensors(), &mut allowance),
        )?;
        let rate = match value {
            Value::Float(number) => match exact::float_as_f32(number) {
                Some(rate) => rate,
                None if (number as f32).is_infinite() => {
                    return Err(self.fail(not_finite(LEARNING_RATE.name, number as f32)));
                }
                None => {
                    return Err(self.fail(rate_not_f32(&format!("{number:?}"), number as f32)));
                }
            },
            Value::Int(number) => match exact::int_as_f32(number) {
                Some(rate) => rate,
                None => return Err(self.fail(rate_not_f32(&number.to_string(), number as f32))),
            },
            other => {
                return Err(self.fail(wrong_result(
                    LEARNING_RATE.name,
                    other.describe(),
                    LEARNING_RATE.returns,
                )));
            }
        };
        if !rate.is_finite() {
            return Err(self.fail(not_finite(LEARNING_RATE.name, rate)));
        }
        self.keep(ops, allowance)?;
        Ok(rate)
    }

    /// As for a loss; `reference` of the script gets the same two counts.
    fn reference(&self, at: &SchedulePoint) -> Option<Result<Expected, BlockError>> {
        self.rate_again(at)
    }
}

impl Sampler for ScriptInstance {
    fn sample(
        &mut self,
        ops: &mut dyn Ops,
        logits: TensorHandle,
    ) -> Result<TensorHandle, BlockError> {
        self.require_kind(BlockKind::Sampler)?;
        let mut allowance = self.host.allowance();
        let value = self.run(
            Some(&mut *ops),
            None,
            &SAMPLE,
            vec![Value::Tensor(logits)],
            (with_tensors(), &mut allowance),
        )?;
        let tensor = self.checked(types::tensor_from(value, SAMPLE.name, SAMPLE.returns))?;
        self.keep(ops, allowance)?;
        Ok(tensor)
    }
}

/// The error for a number that is infinite or not a number.
pub(super) fn not_finite(function: &str, number: impl std::fmt::Display) -> ScriptError {
    Fault::NotFinite.with(Report::new(
        format!("`{function}` returned {number}, which is not a finite number"),
        "look for a division by zero, the logarithm of 0 or a number too large for f32 \
         (about 3.4e38)",
    ))
}

/// The step and the length of the run as whole numbers of the script language.
pub(super) fn counts(at: &SchedulePoint) -> Result<[Value; 2], ScriptError> {
    let whole = |name: &str, count: u64| {
        i64::try_from(count)
            .map(Value::Int)
            .map_err(|_| count_too_large(name, count))
    };
    Ok([
        whole("step", at.step)?,
        whole("total_steps", at.total_steps)?,
    ])
}

/// The error for a count of the caller that the whole numbers of the script language,
/// which end at 2^63 - 1, cannot hold.
fn count_too_large(name: &str, count: u64) -> ScriptError {
    Fault::Inexact.with(Report::new(
        format!(
            "`{name}` is {count}, more than the largest whole number of the script language, \
             9223372036854775807"
        ),
        "no run has that many steps; the count comes from the caller of the script, which \
         has to stay below 2^63",
    ))
}

/// The error for a learning rate that the `f32` of the caller cannot hold.
fn rate_not_f32(given: &str, became: f32) -> ScriptError {
    Fault::Inexact.with(Report::new(
        format!(
            "`{}` returned {given}, which an f32 cannot hold: it would become {became:?}",
            LEARNING_RATE.name
        ),
        "a learning rate is passed on as an f32, which holds numbers from about 1.2e-38 to \
         3.4e38 in size and whole numbers up to 16777216 exactly",
    ))
}
