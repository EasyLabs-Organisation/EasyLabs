//! The traits a block implements, one per kind of block.

use crate::{
    BlockError, Distribution, Expected, Generator, HostTensor, Ops, PortTypes, TensorHandle,
    Tensors, element_count,
};
use easylabs_ir::TensorType;
use std::collections::BTreeMap;

/// The name of the model output a loss, metric or sampler works on, in the example of a
/// block and in messages.
pub const PREDICTION: &str = "prediction";

/// The name of the batch field that holds what the model should have produced. A session
/// hands this field to the loss.
pub const TARGET: &str = "target";

/// The name of the trainable tensor in the example of an optimizer.
pub const PARAMETER: &str = "parameter";

/// The name of the scores in the example of a sampler.
pub const LOGITS: &str = "logits";

/// What a trainable tensor is used for. An optimizer may treat the groups differently, for
/// example shrink weights but not biases.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ParamGroup {
    /// A matrix that mixes its inputs.
    Weight,
    /// A value added to a result.
    Bias,
    /// A factor that scales a normalized value.
    Gain,
    /// A table with one row per token or position.
    Embedding,
}

/// How a trainable tensor is filled before the first step.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Init {
    /// Every element is this value.
    Constant(f32),
    /// Every element is drawn uniformly from `[-bound, bound)`.
    Uniform {
        /// The bound of the range.
        bound: f32,
    },
    /// Every element is drawn from a normal distribution around zero.
    Normal {
        /// The standard deviation.
        deviation: f32,
    },
}

impl Init {
    /// Why no initial value can be drawn this way, or `None` if one can: a constant has to
    /// be finite, a uniform bound finite and above zero, a deviation finite and not
    /// negative.
    fn fault(self) -> Option<String> {
        match self {
            Self::Constant(value) => {
                (!value.is_finite()).then(|| format!("the constant {value} is not a finite number"))
            }
            Self::Uniform { bound } => Distribution::Uniform {
                low: -bound,
                high: bound,
            }
            .fault(),
            Self::Normal { deviation } => Distribution::Normal {
                mean: 0.0,
                deviation,
            }
            .fault(),
        }
    }
}

/// A trainable tensor a layer asks the engine to hold.
#[derive(Debug, Clone, PartialEq)]
pub struct ParamDecl {
    /// The name within the layer, an identifier such as `weight`. [`Forward::params`] holds
    /// the tensor under this name.
    pub name: String,
    /// The length of every axis.
    pub shape: Vec<usize>,
    /// How the tensor is filled before the first step.
    pub init: Init,
    /// What the tensor is used for.
    pub group: ParamGroup,
}

impl ParamDecl {
    /// The number of trainable numbers, or `None` if it does not fit a `u64`.
    pub fn element_count(&self) -> Option<u64> {
        self.shape.iter().try_fold(1u64, |count, length| {
            count.checked_mul(u64::try_from(*length).ok()?)
        })
    }

    /// The values before the first step, for a run with `seed`.
    ///
    /// `qualified_name` is the name of the tensor within the whole model. Random values
    /// depend on the seed and that name only, not on the order in which tensors are made,
    /// so every engine and the acceptance check fill a tensor the same way.
    ///
    /// An `init` that holds no number, such as a negative deviation or a constant that is
    /// not finite, and a draw that leaves the range of `f32` are a [`BlockError::Invalid`].
    pub fn initial_values(&self, seed: u64, qualified_name: &str) -> Result<Vec<f32>, BlockError> {
        let count = element_count(&self.shape).ok_or_else(|| BlockError::Invalid {
            reason: format!(
                "the trainable tensor \"{}\" with shape {:?} holds more values than this \
                 machine can count",
                self.name, self.shape
            ),
        })?;
        let mut values = Vec::new();
        values
            .try_reserve_exact(count)
            .map_err(|error| BlockError::Invalid {
                reason: format!(
                    "the trainable tensor \"{}\" with shape {:?} does not fit in memory: {error}",
                    self.name, self.shape
                ),
            })?;
        if let Some(fault) = self.init.fault() {
            return Err(BlockError::Invalid {
                reason: format!(
                    "the trainable tensor \"{}\" cannot be filled as {:?}: {fault}",
                    self.name, self.init
                ),
            });
        }
        let mut generator = Generator::for_name(seed, qualified_name);
        match self.init {
            Init::Constant(value) => values.resize(count, value),
            Init::Uniform { bound } => {
                values.extend((0..count).map(|_| generator.uniform(-bound, bound)));
            }
            Init::Normal { deviation } => {
                values.extend((0..count).map(|_| generator.normal(0.0, deviation)));
            }
        }
        if let Some(value) = values.iter().find(|value| !value.is_finite()) {
            return Err(BlockError::Invalid {
                reason: format!(
                    "the trainable tensor \"{qualified_name}\" filled as {:?} drew {value}, not a \
                     finite number: the distribution reaches beyond the range of f32",
                    self.init
                ),
            });
        }
        Ok(values)
    }
}

/// What a layer is called with.
#[derive(Debug, Clone, Copy)]
pub struct Forward<'a> {
    /// The input tensors, by the names of the block's inputs.
    pub inputs: &'a Tensors,
    /// The trainable tensors, by the names the layer declared.
    pub params: &'a Tensors,
    /// Whether this call is part of a training step. A layer that behaves differently while
    /// training, such as dropout, reads it here.
    pub training: bool,
}

/// A node of a model graph.
///
/// The three methods are called in this order: [`Layer::infer`] and
/// [`Layer::declare_params`] once, when a graph is checked and no tensor exists yet;
/// [`Layer::forward`] at every step.
///
/// [`Layer::forward`] can run more than once in a step: an optimizer may evaluate the loss
/// again (see [`Reevaluate`]). Every such run starts from what the layer kept before the
/// step and draws the same random numbers; what it keeps is forgotten afterwards. A layer
/// therefore keeps what it has to remember only with [`Ops::set_state`]: the engine
/// restores, saves and loads that, never fields of the layer itself.
pub trait Layer {
    /// The types of the outputs for inputs of these types, by port name.
    ///
    /// This is the shape check of the layer: it refuses inputs it cannot work with, so
    /// that a wrong wiring is reported with the node's name before anything is computed.
    /// The result has exactly the outputs the block's description lists.
    fn infer(&self, inputs: &PortTypes) -> Result<PortTypes, BlockError>;

    /// The trainable tensors the layer needs for inputs of these types.
    fn declare_params(&self, inputs: &PortTypes) -> Result<Vec<ParamDecl>, BlockError>;

    /// Computes the outputs, by port name.
    fn forward(&mut self, ops: &mut dyn Ops, call: &Forward<'_>) -> Result<Tensors, BlockError>;

    /// What the layer should give when it is evaluated with these inputs and trainable
    /// tensors, computed independently of [`Ops`]: the values of every output by port name.
    /// The acceptance check compares the outputs with it at every probe point.
    ///
    /// A layer need not state one; then its values are held only to their gradient. `None`
    /// says that it states none, an error that it cannot compute these inputs faithfully.
    fn reference(
        &self,
        _inputs: &BTreeMap<String, HostTensor>,
        _params: &BTreeMap<String, HostTensor>,
    ) -> Option<Result<BTreeMap<String, Expected>, BlockError>> {
        None
    }
}

/// The number a training run makes small.
pub trait Loss {
    /// Checks that the loss can compare a prediction and a target of these types.
    fn accepts(&self, prediction: &TensorType, target: &TensorType) -> Result<(), BlockError>;

    /// The loss of `prediction` against `target`: a tensor without axes that holds one
    /// `f32`. The engine derives the gradients from the operations used here.
    ///
    /// It depends on the two tensors alone. What the loss kept at an earlier call with
    /// [`Ops::set_state`] must change neither it nor its gradients.
    fn loss(
        &mut self,
        ops: &mut dyn Ops,
        prediction: TensorHandle,
        target: TensorHandle,
    ) -> Result<TensorHandle, BlockError>;

    /// The loss of `prediction` against `target`, computed independently of [`Ops`], for
    /// the acceptance check. Every loss has to state one: without it, nothing holds the
    /// number it computes to the number it claims. An error says that the reference cannot
    /// compute these inputs faithfully.
    fn reference(
        &self,
        _prediction: &HostTensor,
        _target: &HostTensor,
    ) -> Option<Result<Expected, BlockError>> {
        None
    }
}

/// A number that describes how good a model is. Nothing is derived from it.
pub trait Metric {
    /// Checks that the metric can compare a prediction and a target of these types.
    fn accepts(&self, prediction: &TensorType, target: &TensorType) -> Result<(), BlockError>;

    /// The metric of `prediction` against `target`: a tensor without axes that holds one
    /// `f32`. It depends on the two tensors alone, not on what the metric kept at an
    /// earlier call with [`Ops::set_state`].
    fn measure(
        &mut self,
        ops: &mut dyn Ops,
        prediction: TensorHandle,
        target: TensorHandle,
    ) -> Result<TensorHandle, BlockError>;

    /// The metric of `prediction` against `target`, computed independently of [`Ops`], for
    /// the acceptance check. Every metric has to state one, as every loss does.
    fn reference(
        &self,
        _prediction: &HostTensor,
        _target: &HostTensor,
    ) -> Option<Result<Expected, BlockError>> {
        None
    }
}

/// One trainable tensor at the moment an optimizer changes it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ParamStep<'a> {
    /// The name of the tensor within the whole model. It is the same at every step, so it
    /// serves as part of a state key.
    pub name: &'a str,
    /// What the tensor is used for.
    pub group: ParamGroup,
    /// The current values.
    pub value: TensorHandle,
    /// The gradient of the loss with respect to the values, of the same shape.
    pub gradient: TensorHandle,
}

/// Where a training run stands when an optimizer is called.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StepInfo {
    /// The number of the step, counted from 0.
    pub step: u64,
    /// The learning rate the schedule gives for this step.
    pub learning_rate: f32,
}

/// The result of evaluating the loss once more inside an optimizer step.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Evaluation {
    /// The loss, a tensor without axes.
    pub loss: TensorHandle,
    /// The gradient with respect to each tensor the loss was evaluated at, in their order.
    pub gradients: Vec<TensorHandle>,
}

/// Evaluates the loss of the current batch at other values of the trainable tensors.
///
/// The function takes one tensor per trainable tensor, in the order of the `params` of
/// [`Optimizer::step_all`], and returns the loss and its gradients there. Methods with a
/// second pass, such as a line search, use it.
pub type Reevaluate<'a> =
    dyn FnMut(&mut dyn Ops, &[TensorHandle]) -> Result<Evaluation, BlockError> + 'a;

/// The rule that changes the trainable tensors.
///
/// An optimizer step is not recorded for derivatives: inside it, [`Ops::gradients`] is not
/// available, and the tensors it returns are plain values. What an optimizer has to
/// remember between steps, it keeps with [`Ops::set_state`]; the engine gives it a key
/// space of its own. A state that belongs to one tensor carries that tensor's
/// [`ParamStep::name`] in its key.
///
/// There are two forms. Most rules look at one tensor at a time and implement only
/// [`Optimizer::step`]. A rule that needs all tensors at once, or the loss at a second
/// point, also implements [`Optimizer::step_all`]. The engine always calls
/// [`Optimizer::step_all`].
pub trait Optimizer {
    /// The new values of one trainable tensor.
    ///
    /// A session calls only [`Optimizer::step_all`]; a rule that changes each tensor on
    /// its own implements this method and keeps that one as it is. A rule that can only
    /// change all tensors together implements `step_all` instead and leaves this one out:
    /// then it answers [`BlockError::Unsupported`].
    fn step(
        &mut self,
        _ops: &mut dyn Ops,
        param: &ParamStep<'_>,
        _info: &StepInfo,
    ) -> Result<TensorHandle, BlockError> {
        Err(BlockError::Unsupported {
            what: format!(
                "a step of the tensor \"{}\" on its own; this optimizer changes all trainable \
                 tensors together",
                param.name
            ),
        })
    }

    /// The new values of all trainable tensors, in the order of `params`.
    ///
    /// Unless a rule replaces it, this applies [`Optimizer::step`] to each tensor in turn
    /// and does not call `reevaluate`.
    fn step_all(
        &mut self,
        ops: &mut dyn Ops,
        params: &[ParamStep<'_>],
        info: &StepInfo,
        _reevaluate: &mut Reevaluate<'_>,
    ) -> Result<Vec<TensorHandle>, BlockError> {
        params
            .iter()
            .map(|param| self.step(ops, param, info))
            .collect()
    }
}

/// The point of a training run a schedule is asked about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SchedulePoint {
    /// The number of the step, counted from 0.
    pub step: u64,
    /// The number of steps of the whole run.
    pub total_steps: u64,
}

impl SchedulePoint {
    /// The largest step number and run length a schedule is asked about: `2^63 - 1`, the
    /// largest whole number of the script language.
    ///
    /// Schedules written as a formula or as a script refuse a point beyond it rather than
    /// compute with a count one of them cannot hold, so that both give the same answer for
    /// every point. The learning and standard safety profiles end far below it; only the
    /// free profile plans longer runs, and their schedule is refused at its first call.
    pub const MAX_COUNT: u64 = i64::MAX as u64;

    /// The first count of this point beyond [`Self::MAX_COUNT`], with its name (`step` or
    /// `total_steps`); `None` if both are within it.
    pub fn beyond_max_count(&self) -> Option<(&'static str, u64)> {
        [("step", self.step), ("total_steps", self.total_steps)]
            .into_iter()
            .find(|(_, count)| *count > Self::MAX_COUNT)
    }
}

/// The learning rate at every step.
pub trait Schedule {
    /// The learning rate at this point of the run.
    fn learning_rate(&mut self, ops: &mut dyn Ops, at: &SchedulePoint) -> Result<f32, BlockError>;

    /// The learning rate at this point of the run, computed independently, for the
    /// acceptance check. Every schedule has to state one; the check asks it about every
    /// step of runs of several lengths.
    fn reference(&self, _at: &SchedulePoint) -> Option<Result<Expected, BlockError>> {
        None
    }
}

/// The choice of the next token from the scores of a model.
pub trait Sampler {
    /// Chooses one token per position: `logits` has the vocabulary as its last axis, the
    /// result is a whole-number tensor of the same shape without that axis. Random choices
    /// draw from [`Ops::random`], so they repeat with the seed.
    fn sample(
        &mut self,
        ops: &mut dyn Ops,
        logits: TensorHandle,
    ) -> Result<TensorHandle, BlockError>;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn decl(shape: &[usize], init: Init) -> ParamDecl {
        ParamDecl {
            name: "weight".to_owned(),
            shape: shape.to_vec(),
            init,
            group: ParamGroup::Weight,
        }
    }

    #[test]
    fn initial_values_depend_on_seed_and_name_only() {
        let uniform = decl(&[4, 3], Init::Uniform { bound: 0.5 });
        let values = uniform.initial_values(1, "l1/weight").unwrap();
        assert_eq!(values.len(), 12);
        assert!(values.iter().all(|value| (-0.5..0.5).contains(value)));
        assert_eq!(values, uniform.initial_values(1, "l1/weight").unwrap());
        assert_ne!(values, uniform.initial_values(2, "l1/weight").unwrap());
        assert_ne!(values, uniform.initial_values(1, "l2/weight").unwrap());

        let constant = decl(&[3], Init::Constant(1.0));
        assert_eq!(constant.initial_values(9, "n/gain").unwrap(), [1.0; 3]);

        let normal = decl(&[64], Init::Normal { deviation: 0.02 });
        let values = normal.initial_values(1, "e/table").unwrap();
        assert!(values.iter().all(|value| value.abs() < 0.2));
        assert!(values.iter().any(|value| *value != values[0]));
    }

    #[test]
    fn a_tensor_too_large_to_count_is_an_error() {
        let huge = decl(&[usize::MAX, 2], Init::Constant(0.0));
        assert_eq!(huge.element_count(), None);
        assert_eq!(
            huge.initial_values(0, "x").unwrap_err().code(),
            "EL-API-104"
        );
        assert_eq!(decl(&[4, 3], Init::Constant(0.0)).element_count(), Some(12));
        assert_eq!(decl(&[], Init::Constant(0.0)).element_count(), Some(1));
    }

    #[test]
    fn a_tensor_too_large_for_memory_is_an_error_not_a_crash() {
        // 2^62 values can be counted, but not held: 2^64 bytes are more than any address
        // space.
        let side = 1usize << 31;
        for init in [
            Init::Constant(0.0),
            Init::Uniform { bound: 0.1 },
            Init::Normal { deviation: 0.1 },
        ] {
            let huge = decl(&[side, side], init);
            assert_eq!(huge.element_count(), Some(1 << 62));
            let error = huge.initial_values(0, "x").unwrap_err();
            assert_eq!(error.code(), "EL-API-104", "{init:?}");
            assert!(error.to_string().contains("memory"), "{error}");
        }
    }
}
