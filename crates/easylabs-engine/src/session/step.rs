//! One training step and one evaluation: the walk through the graph, the loss, the
//! gradients and the optimizer.

use super::{
    BurnSession, LOSS, OPTIMIZER, Outcome, Parameter, Recipe, SCHEDULE,
    adapter::{Adapter, effective},
    finite,
    preference::{self, Inputs, Prepared},
};
use crate::{
    model::{Model, Sizes},
    ops::{BurnOps, Control, Kept, guarded, transfer},
    tensor::{Stored, Value},
};
use easylabs_api::{
    Batch, BlockError, EngineError, EvalReport, Evaluation, HostValues, Loss, Ops, ParamStep,
    SchedulePoint, StepInfo, StepReport, TARGET, TensorHandle,
};
use easylabs_ir::DType;
use std::collections::BTreeMap;

/// The error of a block of the recipe that failed while it computed.
fn in_recipe(place: &'static str) -> impl Fn(BlockError) -> EngineError {
    move |source| EngineError::Block {
        place: format!("the {place} of the recipe"),
        source,
    }
}

/// The error of a tensor operation the session itself asked for.
pub(super) fn engine_failed(source: easylabs_api::OpsError) -> EngineError {
    EngineError::Backend {
        reason: source.to_string(),
    }
}

/// What the loss of a step compares the output of the model with.
#[derive(Debug, Clone, Copy)]
enum Goal {
    /// The target of the batch, with the loss of the recipe.
    Recipe(TensorHandle),
    /// Preference pairs, with the loss of Direct Preference Optimization.
    Preference(Inputs),
}

impl Goal {
    /// The error of the loss that failed while it computed.
    fn failed(&self, source: BlockError) -> EngineError {
        match self {
            Self::Recipe(_) => in_recipe(LOSS)(source),
            Self::Preference(_) => preference::in_pairs(source),
        }
    }
}

/// The loss of `prediction` and, for preference pairs, the log-probability of every answer.
fn goal_loss(
    ops: &mut dyn Ops,
    control: &Control,
    loss: &mut dyn Loss,
    prediction: TensorHandle,
    goal: &Goal,
) -> Result<(TensorHandle, Option<TensorHandle>), BlockError> {
    control.enter(LOSS);
    match goal {
        Goal::Recipe(target) => Ok((loss.loss(ops, prediction, *target)?, None)),
        Goal::Preference(inputs) => {
            let scored = preference::score(ops, prediction, inputs)?;
            let loss = scored.loss.ok_or_else(|| BlockError::Invalid {
                reason: "a step on preference pairs needs their reference".to_owned(),
            })?;
            Ok((loss, Some(scored.log_probs)))
        }
    }
}

impl BurnSession {
    /// Computes one training step without changing the session. `before` is what the
    /// operations kept before the step: every evaluation the optimizer asks for starts
    /// from it. With `pairs`, the step learns from preference pairs, whose token ids
    /// `batch` holds.
    pub(super) fn compute_step(
        &mut self,
        batch: &Batch,
        before: &Kept,
        pairs: Option<&Prepared>,
    ) -> Result<Outcome, EngineError> {
        let step = self.steps_done;
        self.control.set_recording(true);
        let mut sizes = Sizes::new();
        let fields = self.upload(batch, pairs.is_none(), &mut sizes)?;
        let goal = match pairs {
            Some(pairs) => Goal::Preference(pairs.inputs(&mut self.ops).map_err(engine_failed)?),
            None => Goal::Recipe(*fields.get(TARGET).ok_or_else(|| EngineError::Batch {
                field: TARGET.to_owned(),
                reason: "is missing".to_owned(),
            })?),
        };
        // The model computes with every trainable tensor; derivatives are recorded only for
        // those that are not frozen.
        let plain = self.parameter_handles();
        let mut leaves = Vec::with_capacity(plain.len());
        let mut watched = Vec::with_capacity(plain.len());
        for (parameter, handle) in self.parameters.iter().zip(plain) {
            if parameter.frozen {
                leaves.push(handle);
            } else {
                let leaf = self.ops.watch(handle).map_err(engine_failed)?;
                leaves.push(leaf);
                watched.push(leaf);
            }
        }

        let Self {
            ops,
            control,
            model,
            recipe,
            parameters,
            adapter,
            ..
        } = self;
        let adapter: Option<&Adapter> = adapter.as_ref();
        // An adapted matrix is computed from the matrix and its adapter, so that the
        // derivatives reach the adapter.
        let used = effective(ops, adapter, &leaves, model.slots().len()).map_err(engine_failed)?;
        let outputs = model.forward(ops, control, &fields, &used, true, &mut sizes)?;
        let prediction = first_output(&outputs)?;
        let (loss, log_probs) = goal_loss(ops, control, recipe.loss.as_mut(), prediction, &goal)
            .map_err(|source| goal.failed(source))?;
        // The value of the loss is read at the end, together with the check of what the step
        // leaves behind: the step waits for the device once. A loss that is not finite still
        // refuses the step, and it is named before anything that followed from it.
        finite::loss_form(ops, loss).map_err(|source| goal.failed(source))?;
        let parameters: &[Parameter] = parameters;
        let trainable: Vec<&Parameter> = parameters
            .iter()
            .filter(|parameter| !parameter.frozen)
            .collect();
        let descent = (|| -> Result<(f32, Vec<Stored>), EngineError> {
            let gradients = if watched.is_empty() {
                Vec::new()
            } else {
                ops.gradients(loss, &watched).map_err(engine_failed)?
            };

            control.set_recording(false);
            control.enter(SCHEDULE);
            let at = SchedulePoint {
                step,
                total_steps: recipe.total_steps,
            };
            let learning_rate = recipe
                .schedule
                .learning_rate(ops, &at)
                .map_err(in_recipe(SCHEDULE))?;
            if !learning_rate.is_finite() {
                let reason = format!("the learning rate at step {step} is {learning_rate}");
                return Err(in_recipe(SCHEDULE)(BlockError::Invalid { reason }));
            }

            control.enter(OPTIMIZER);
            let steps: Vec<ParamStep<'_>> = trainable
                .iter()
                .zip(watched.iter().zip(&gradients))
                .map(|(parameter, (value, gradient))| ParamStep {
                    name: &parameter.name,
                    group: parameter.group,
                    value: *value,
                    gradient: *gradient,
                })
                .collect();
            let info = StepInfo {
                step,
                learning_rate,
            };
            let Recipe {
                loss: loss_block,
                optimizer,
                ..
            } = recipe;
            let mut reevaluate = |ops: &mut dyn Ops, at: &[TensorHandle]| {
                let was_recording = control.set_recording(true);
                // Every evaluation starts from what the blocks kept before the step: the state
                // and the random numbers of the step itself. What it changes is forgotten, so
                // the state after the step and the optimizer's own stay as they are.
                control.begin_probe(before.clone());
                let mut sizes = sizes.clone();
                let evaluation = evaluate_at(
                    ops,
                    control,
                    model,
                    loss_block.as_mut(),
                    &Probe {
                        fields: &fields,
                        goal: &goal,
                        parameters,
                        leaves: &leaves,
                        adapter,
                    },
                    at,
                    &mut sizes,
                );
                control.end_probe();
                control.set_recording(was_recording);
                control.enter(OPTIMIZER);
                evaluation
            };
            let renewed = optimizer
                .step_all(ops, &steps, &info, &mut reevaluate)
                .map_err(in_recipe(OPTIMIZER))?;
            let renewed =
                renewed_values(ops, &trainable, &renewed).map_err(in_recipe(OPTIMIZER))?;
            Ok((learning_rate, renewed))
        })();
        let (learning_rate, renewed) = match descent {
            Ok(descent) => descent,
            Err(error) => {
                return Err(match ops.item(loss) {
                    Ok(value) if !value.is_finite() => {
                        EngineError::NonFiniteLoss { step, loss: value }
                    }
                    _ => error,
                });
            }
        };
        let (value, all_finite) = finite::loss_and_finite(
            ops.stored(LOSS, loss).map_err(engine_failed)?,
            ops.kept(),
            &trainable,
            &renewed,
        )
        .map_err(engine_failed)?;
        if !value.is_finite() {
            return Err(EngineError::NonFiniteLoss { step, loss: value });
        }
        if !all_finite {
            let refusal = finite::not_finite(ops.kept(), &trainable, &renewed);
            return Err(in_recipe(OPTIMIZER)(
                refusal.unwrap_or_else(BlockError::from),
            ));
        }
        // The log-probabilities of the answers are known only now that the device has
        // finished; they are read for what the step reports.
        let log_probs = match log_probs {
            Some(log_probs) => {
                let values = ops.read(log_probs).map_err(engine_failed)?;
                preference::finite(&values, pairs.map_or(0, |pairs| pairs.pairs))?;
                Some(values)
            }
            None => None,
        };
        Ok(Outcome {
            report: StepReport {
                step,
                loss: value,
                learning_rate,
            },
            renewed,
            log_probs,
        })
    }

    /// Computes the outputs and, if the batch holds a target, the loss. A loss or an output
    /// with a number that is not finite is no result: the evaluation is refused and names
    /// it. The outputs are checked in main memory, where they are read anyway.
    pub(super) fn compute_eval(&mut self, batch: &Batch) -> Result<EvalReport, EngineError> {
        self.control.set_recording(false);
        let mut sizes = Sizes::new();
        let fields = self.upload(batch, false, &mut sizes)?;
        let plain = self.parameter_handles();
        let Self {
            ops,
            control,
            model,
            recipe,
            adapter,
            ..
        } = self;
        let used =
            effective(ops, adapter.as_ref(), &plain, model.slots().len()).map_err(engine_failed)?;
        let outputs = model.forward(ops, control, &fields, &used, false, &mut sizes)?;
        let loss = match fields.get(TARGET) {
            Some(target) => {
                control.enter(LOSS);
                let loss = recipe
                    .loss
                    .loss(ops, first_output(&outputs)?, *target)
                    .map_err(in_recipe(LOSS))?;
                let value = finite::single_number(ops, loss).map_err(in_recipe(LOSS))?;
                if !value.is_finite() {
                    let reason = format!(
                        "the loss of this batch is {value}, a number that is not finite, so the \
                         evaluation has no result. A smaller learning rate usually helps"
                    );
                    return Err(in_recipe(LOSS)(BlockError::Invalid { reason }));
                }
                Some(value)
            }
            None => None,
        };
        let budget = ops.budget();
        let outputs = outputs
            .iter()
            .map(|output| {
                let stored = ops.stored("eval", *output)?;
                guarded("eval", || transfer::download("eval", stored, budget))
            })
            .collect::<Result<Vec<_>, _>>()
            .map_err(engine_failed)?;
        for (port, output) in model.outputs().iter().zip(&outputs) {
            let finite = match output.values() {
                HostValues::F32(values) => values.iter().all(|value| value.is_finite()),
                HostValues::I64(_) => true,
            };
            if !finite {
                return Err(EngineError::Block {
                    place: format!("node \"{}\"", port.node),
                    source: BlockError::Invalid {
                        reason: format!(
                            "its output \"{}\" holds numbers that are not finite on this batch, \
                             so the evaluation has no result",
                            port.port
                        ),
                    },
                });
            }
        }
        Ok(EvalReport { loss, outputs })
    }
}

/// The output of the graph the loss compares with the target.
pub(super) fn first_output(outputs: &[TensorHandle]) -> Result<TensorHandle, EngineError> {
    outputs
        .first()
        .copied()
        .ok_or_else(|| EngineError::Unsupported {
            what: "a loss for a graph without outputs".to_owned(),
        })
}

/// The batch an evaluation the optimizer asks for computes on, and the trainable tensors
/// whose place the tensors it is given take.
struct Probe<'a> {
    fields: &'a BTreeMap<String, TensorHandle>,
    /// What the loss compares the output with.
    goal: &'a Goal,
    /// Every trainable tensor of the model, frozen or not.
    parameters: &'a [Parameter],
    /// What the step computed with, one per trainable tensor: a frozen tensor keeps its
    /// place in every evaluation.
    leaves: &'a [TensorHandle],
    /// The adapter of the model, if it has one.
    adapter: Option<&'a Adapter>,
}

/// The loss of the current batch and its gradients at other values of the trainable
/// tensors: what an optimizer gets when it evaluates the loss again.
///
/// The tensors have to be what the optimizer was given: one per trainable tensor that is
/// not frozen, in their order, of their type and shape. The loss is held to the rules of
/// the loss of a step: one finite number. Anything else is refused with an error the
/// optimizer can handle, for example by trying a smaller step.
fn evaluate_at(
    ops: &mut dyn Ops,
    control: &Control,
    model: &mut Model,
    loss: &mut dyn Loss,
    probe: &Probe<'_>,
    at: &[TensorHandle],
    sizes: &mut Sizes,
) -> Result<Evaluation, BlockError> {
    let trainable = probe
        .parameters
        .iter()
        .filter(|parameter| !parameter.frozen);
    let given = trainable.clone().count();
    if at.len() != given {
        return Err(BlockError::Invalid {
            reason: format!(
                "the loss was asked for at {} tensors, the optimizer was given {given} trainable \
                 tensors",
                at.len(),
            ),
        });
    }
    for (parameter, tensor) in trainable.zip(at) {
        let (dtype, shape) = (ops.dtype(*tensor)?, ops.shape(*tensor)?);
        if dtype != DType::F32 || shape != parameter.value.shape {
            return Err(BlockError::Invalid {
                reason: format!(
                    "the loss was asked for at {dtype} values of shape {shape:?} in place of the \
                     trainable tensor \"{}\", which holds {} values of shape {:?}",
                    parameter.name,
                    DType::F32,
                    parameter.value.shape
                ),
            });
        }
    }
    let mut inputs = Vec::with_capacity(probe.leaves.len());
    let mut watched = Vec::with_capacity(at.len());
    let mut at = at.iter();
    for (parameter, leaf) in probe.parameters.iter().zip(probe.leaves) {
        let given = if parameter.frozen { None } else { at.next() };
        match given {
            Some(tensor) => {
                let leaf = ops.watch(*tensor)?;
                inputs.push(leaf);
                watched.push(leaf);
            }
            None => inputs.push(*leaf),
        }
    }
    let inputs = effective(ops, probe.adapter, &inputs, model.slots().len())?;
    let outputs = model
        .forward(ops, control, probe.fields, &inputs, true, sizes)
        .and_then(|outputs| first_output(&outputs))
        .map_err(|error| BlockError::Invalid {
            reason: format!("the model could not be evaluated again: {error}"),
        })?;
    let (loss, _) = goal_loss(ops, control, loss, outputs, probe.goal)?;
    let value = finite::single_number(ops, loss)?;
    if !value.is_finite() {
        return Err(BlockError::Invalid {
            reason: format!(
                "the loss at the tensors the optimizer asked for is {value}, not a finite number"
            ),
        });
    }
    let gradients = if watched.is_empty() {
        Vec::new()
    } else {
        ops.gradients(loss, &watched)?
    };
    Ok(Evaluation { loss, gradients })
}

/// The values an optimizer returned, taken out of the step. Each has to be a tensor of
/// floating point numbers in the shape of the tensor it renews.
fn renewed_values(
    ops: &BurnOps,
    parameters: &[&Parameter],
    renewed: &[TensorHandle],
) -> Result<Vec<Stored>, BlockError> {
    if renewed.len() != parameters.len() {
        return Err(BlockError::Invalid {
            reason: format!(
                "the optimizer was given {} trainable tensors and returned {}",
                parameters.len(),
                renewed.len()
            ),
        });
    }
    parameters
        .iter()
        .zip(renewed)
        .map(|(parameter, handle)| {
            let stored = ops.stored("optimizer", *handle)?;
            match &stored.value {
                Value::Float(values) if stored.shape == parameter.value.shape => {
                    Ok(Stored::float(stored.shape.clone(), values.clone().inner()))
                }
                _ => Err(BlockError::Invalid {
                    reason: format!(
                        "the tensor \"{}\" holds {} values of shape {:?}, but the optimizer \
                         returned {} values of shape {:?}",
                        parameter.name,
                        DType::F32,
                        parameter.value.shape,
                        stored.dtype(),
                        stored.shape
                    ),
                }),
            }
        })
        .collect()
}
