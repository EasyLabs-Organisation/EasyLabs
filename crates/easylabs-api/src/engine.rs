//! The engine: the one place where a graph meets a library that computes.

use crate::{
    BlockError, HostTensor, PlanError, PortTypes, PreferenceEvaluation, PreferencePair,
    PreferenceReference, PreferenceStepReport, Registry, UseError, WeightMap, WeightPlan,
    WeightSource,
};
use easylabs_ir::{
    BlockUse, DeviceChoice, EngineInfo, Graph, Limits, LoraSpec, PreferenceSpec, VerifiedFile,
    Written,
};
use std::{collections::BTreeMap, path::Path};

/// The data of one step: a tensor per field, for example `ids` and
/// [`TARGET`](crate::TARGET).
pub type Batch = BTreeMap<String, HostTensor>;

/// A device an engine can compute on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceInfo {
    /// The kind of device, as a recipe asks for it.
    pub kind: DeviceChoice,
    /// The name of the device for people, for example the model of a graphics card and the
    /// graphics interface it is reached through.
    pub name: String,
    /// Whether two runs with the same seed on this device give the same bits.
    pub repeats_exactly: bool,
}

/// Everything an engine needs to prepare a training run.
#[derive(Debug, Clone, Copy)]
pub struct CompileRequest<'a> {
    /// The model graph.
    pub graph: &'a Graph,
    /// The blocks the graph and the recipe may use.
    pub registry: &'a Registry,
    /// The bounds of the project.
    pub limits: &'a Limits,
    /// The type of every field a batch will hold.
    pub batch: &'a PortTypes,
    /// The loss. It compares the first output of the graph with the batch field
    /// [`TARGET`](crate::TARGET).
    pub loss: &'a BlockUse,
    /// The optimizer.
    pub optimizer: &'a BlockUse,
    /// The learning rate schedule.
    pub schedule: &'a BlockUse,
    /// The number of steps of the whole run, which a schedule may depend on.
    pub total_steps: u64,
    /// The kind of device to compute on.
    pub device: DeviceChoice,
    /// The seed of every random number of the run.
    pub seed: u64,
}

/// What one training step did.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StepReport {
    /// The number of the step, counted from 0.
    pub step: u64,
    /// The loss of the batch before the step changed the model. Always finite: a step with
    /// another loss fails with [`EngineError::NonFiniteLoss`].
    pub loss: f32,
    /// The learning rate the step used.
    pub learning_rate: f32,
}

/// What a model gives for a batch, without changing the model.
#[derive(Debug, Clone, PartialEq)]
pub struct EvalReport {
    /// The loss, if the batch holds the field [`TARGET`](crate::TARGET).
    pub loss: Option<f32>,
    /// The outputs of the graph, in the order of the graph file.
    pub outputs: Vec<HostTensor>,
}

/// A library that computes, behind the one interface the rest of EasyLabs knows.
///
/// The interface is on the level of a graph, not of single tensor operations: check and
/// prepare a graph, run a step, evaluate, save, load, list devices.
pub trait Engine {
    /// The name and version of the engine, as a run manifest records them.
    fn info(&self) -> EngineInfo;

    /// The devices this engine can compute on, on this machine. The processor is always
    /// among them.
    fn devices(&self) -> Vec<DeviceInfo>;

    /// Checks the request and prepares a session for it.
    ///
    /// Everything that can be known without data is checked here: the graph against the
    /// registry ([`plan_graph`](crate::plan_graph)), the blocks of the recipe, and whether
    /// the device exists. A missing device is an [`EngineError::DeviceUnavailable`], never
    /// a crash.
    fn compile(&self, request: &CompileRequest<'_>) -> Result<Box<dyn Session>, EngineError>;
}

/// A model in training: its trainable tensors, the state of its optimizer and its random
/// generators, on one device.
pub trait Session {
    /// The number of training steps done so far, including those before a checkpoint that
    /// was loaded.
    fn steps_done(&self) -> u64;

    /// Runs one training step on `batch`: forward, loss, gradients, optimizer.
    ///
    /// The graph is walked anew at every step. A loss that is not finite ends the step
    /// with [`EngineError::NonFiniteLoss`] and leaves the model unchanged.
    fn train_step(&mut self, batch: &Batch) -> Result<StepReport, EngineError>;

    /// Runs the model on `batch` without changing it.
    fn eval(&mut self, batch: &Batch) -> Result<EvalReport, EngineError>;

    /// Writes a checkpoint: the trainable tensors, the state of the optimizer, the state
    /// of the random generators and the number of steps done. The file is written whole or
    /// not at all, and an existing file is not replaced.
    ///
    /// Returns what the write did ([`easylabs_ir::write_atomic`]): a temporary file that
    /// could not be removed once the checkpoint had its name is named in
    /// [`Written::left_over`], never passed over.
    fn save(&self, path: &Path) -> Result<Written, EngineError>;

    /// Continues from a checkpoint that a session for the same request wrote. A checkpoint
    /// that belongs to another model is refused and leaves the session unchanged.
    ///
    /// The checkpoint comes as a [`VerifiedFile`]: its size and checksum were checked
    /// against the event log, and it is read from its start. It is made by
    /// [`CheckpointRef::open`](easylabs_ir::CheckpointRef::open) from
    /// [`EventLog::resume_point`](easylabs_ir::EventLog::resume_point); a path from a run
    /// folder never reaches the engine unchecked.
    fn load(&mut self, checkpoint: VerifiedFile) -> Result<(), EngineError>;

    /// Puts weights from outside EasyLabs, such as those of a published model, into the
    /// trainable tensors, before the first step.
    ///
    /// `plan` says which tensor of `source` goes into which trainable tensor. Everything is
    /// checked before anything changes: every trainable tensor is filled or listed to keep
    /// its starting values, every tensor of the source is used, names, shapes and types
    /// fit, and every number is finite. A refused import, or one that fails on the way,
    /// leaves the session as it was. The state of the optimizer and the count of steps are
    /// not touched; a session that has taken a step refuses.
    ///
    /// A frozen trainable tensor is filled like any other: freezing keeps a tensor out of the
    /// steps, not out of loading. Weights loaded before or after [`Session::freeze`] give
    /// the same tensors.
    ///
    /// The default refuses with [`EngineError::Unsupported`].
    fn load_weights(
        &mut self,
        source: &mut dyn WeightSource,
        plan: &WeightPlan,
    ) -> Result<(), EngineError> {
        let _ = (source, plan);
        Err(EngineError::Unsupported {
            what: "loading weights from outside EasyLabs".to_owned(),
        })
    }

    /// Freezes the trainable tensors called `names` (`<node>/<name>`): from now on no step
    /// changes them, no gradient is computed for them, and the optimizer neither sees them
    /// nor keeps state for them. This is how a loaded base model is kept as it is while
    /// other tensors, such as adapters, train.
    ///
    /// Freezing is part of what a checkpoint is checked against: a checkpoint continues only
    /// a session with the same tensors frozen. It is therefore done before the first step
    /// and before a checkpoint is loaded; a session that has taken a step refuses. A name
    /// the model does not have is refused, and nothing is frozen then.
    ///
    /// A frozen tensor still takes the weights of [`Session::load_weights`] before the first
    /// step; from then on it keeps them.
    ///
    /// The default refuses with [`EngineError::Unsupported`].
    fn freeze(&mut self, names: &[String]) -> Result<(), EngineError> {
        let _ = names;
        Err(EngineError::Unsupported {
            what: "freezing trainable tensors".to_owned(),
        })
    }

    /// How many trainable numbers the model has, split into those the steps change and
    /// those that are frozen. An adapter counts with the numbers the steps change, the
    /// model under it with the frozen ones.
    ///
    /// The default refuses with [`EngineError::Unsupported`].
    fn parameter_count(&self) -> Result<ParameterCount, EngineError> {
        Err(EngineError::Unsupported {
            what: "counting trainable numbers".to_owned(),
        })
    }

    /// Attaches a low-rank adapter (LoRA), before the first step: every trainable tensor
    /// the model has so far is frozen, and every matrix `W` that `adapter` chooses is
    /// computed as `W + (alpha / rank) * A * B` from now on, where only `A` and `B` train.
    /// `B` starts as zeros, so the model gives exactly what it gave before.
    ///
    /// The adapter is part of what a checkpoint is checked against, like
    /// [`Session::freeze`]. Weights from outside are loaded before it is attached. A
    /// session takes one adapter; a refused adapter leaves the session as it was.
    ///
    /// The default refuses with [`EngineError::Unsupported`].
    fn adapt(&mut self, adapter: &LoraSpec) -> Result<(), EngineError> {
        let _ = adapter;
        Err(EngineError::Unsupported {
            what: "low-rank adapters".to_owned(),
        })
    }

    /// Attaches a low-rank adapter as [`Session::adapt`] does, with the numbers `numbers`
    /// holds in place of new ones: `A` and `B` of every chosen matrix `W` and nothing else,
    /// under the names a checkpoint gives them, `lora:<W>:a` and `lora:<W>:b`.
    ///
    /// Unlike [`Session::load`], this does not ask for the batches the adapter was trained
    /// on, and unlike [`Session::load_adapter`] not for the model under it: whoever gives the
    /// numbers answers for both. A refused adapter leaves the session as it was.
    ///
    /// The default refuses with [`EngineError::Unsupported`].
    fn adapt_with(
        &mut self,
        adapter: &LoraSpec,
        numbers: &mut dyn WeightSource,
    ) -> Result<(), EngineError> {
        let _ = (adapter, numbers);
        Err(EngineError::Unsupported {
            what: "low-rank adapters".to_owned(),
        })
    }

    /// Writes the adapter alone, without the model under it: `A` and `B` of every adapted
    /// matrix, the adapter as it was asked for, and the identity of the model under it.
    /// The file is written whole or not at all, and an existing file is not replaced.
    ///
    /// Returns what the write did, as [`Session::save`] does: a temporary file that could not
    /// be removed is named in [`Written::left_over`].
    ///
    /// The default refuses with [`EngineError::Unsupported`].
    fn save_adapter(&self, path: &Path) -> Result<Written, EngineError> {
        let _ = path;
        Err(EngineError::Unsupported {
            what: "low-rank adapters".to_owned(),
        })
    }

    /// Attaches the adapter of a file that [`Session::save_adapter`] wrote, with the
    /// numbers it holds, before the first step. `expected` is the adapter the recipe asks
    /// for: a file whose rank, alpha or targets differ from it is refused. So is a file
    /// written for another model, one with another graph or other names, shapes or numbers
    /// under the adapter. A refused file leaves the session as it was.
    ///
    /// The default refuses with [`EngineError::Unsupported`].
    fn load_adapter(
        &mut self,
        adapter: VerifiedFile,
        expected: &LoraSpec,
    ) -> Result<(), EngineError> {
        let _ = (adapter, expected);
        Err(EngineError::Unsupported {
            what: "low-rank adapters".to_owned(),
        })
    }

    /// The trainable tensors of the model with the adapter merged in, under their names:
    /// every adapted matrix as `W + (alpha / rank) * A * B`, every other tensor as it is,
    /// and no tensor of the adapter. Loaded with [`Session::load_weights`] into a session
    /// for the same graph without an adapter, they give that model. The session itself is
    /// not changed.
    ///
    /// The default refuses with [`EngineError::Unsupported`].
    fn merged_weights(&self) -> Result<WeightMap, EngineError> {
        Err(EngineError::Unsupported {
            what: "low-rank adapters".to_owned(),
        })
    }

    /// Turns the session into a run on preference pairs (DPO), before the first step: from
    /// now on it learns from pairs of a chosen and a rejected answer with
    /// [`Session::train_preferences`], measured against the reference, the model as it is
    /// now. The graph has to be a language model: it reads token ids, one sequence per row,
    /// and its first output gives scores over the vocabulary at every position, where the
    /// scores at a position depend on that position and those before it only.
    ///
    /// The model as it is now is part of what a checkpoint is checked against, like
    /// [`Session::freeze`] and [`Session::adapt`]: weights from outside and an adapter come
    /// before, and nothing that changes the model is taken afterwards. A session takes
    /// [`Session::train_step`] no longer. A refused request leaves the session as it was.
    ///
    /// The default refuses with [`EngineError::Unsupported`].
    fn prefer(&mut self, preference: &PreferenceSpec) -> Result<(), EngineError> {
        let _ = preference;
        Err(EngineError::Unsupported {
            what: "training on preference pairs".to_owned(),
        })
    }

    /// What the reference gives `pairs`, computed with the model as it was when
    /// [`Session::prefer`] was called, and therefore only before the first step. The
    /// answer is handed to every step on these pairs, in any grouping
    /// ([`PreferenceReference::select`]); no copy of the model is kept for it.
    ///
    /// The reference runs the model as outside training, a step runs it in training. With
    /// blocks that compute the same in both, the first step starts at a loss of exactly
    /// `ln 2`; with blocks that draw random numbers in training (dropout) it does not, and
    /// the reference is the model as it judges, without randomness.
    ///
    /// The default refuses with [`EngineError::Unsupported`].
    fn preference_reference(
        &mut self,
        pairs: &[PreferencePair],
    ) -> Result<PreferenceReference, EngineError> {
        let _ = pairs;
        Err(EngineError::Unsupported {
            what: "training on preference pairs".to_owned(),
        })
    }

    /// Runs one training step on `pairs`: the loss of Direct Preference Optimization,
    /// gradients and optimizer. `reference` is what [`Session::preference_reference`] gave
    /// for these pairs, in their order; a reference of another model or of other pairs is
    /// refused. A loss that is not finite ends the step with [`EngineError::NonFiniteLoss`]
    /// and leaves the model unchanged.
    ///
    /// The default refuses with [`EngineError::Unsupported`].
    fn train_preferences(
        &mut self,
        pairs: &[PreferencePair],
        reference: &PreferenceReference,
    ) -> Result<PreferenceStepReport, EngineError> {
        let _ = (pairs, reference);
        Err(EngineError::Unsupported {
            what: "training on preference pairs".to_owned(),
        })
    }

    /// How the model judges `pairs` now, without changing it, and, with their `reference`,
    /// how far it has moved from it and what the loss is.
    ///
    /// The default refuses with [`EngineError::Unsupported`].
    fn eval_preferences(
        &mut self,
        pairs: &[PreferencePair],
        reference: Option<&PreferenceReference>,
    ) -> Result<PreferenceEvaluation, EngineError> {
        let _ = (pairs, reference);
        Err(EngineError::Unsupported {
            what: "training on preference pairs".to_owned(),
        })
    }

    /// Writes `reference`, a reference of this run on preference pairs, to `path`, bit for
    /// bit, so that a run that continues from a checkpoint reads it back instead of
    /// computing it again: once the run has taken a step, the model is no longer the one
    /// it started with, and a reference of it would be another. A reference of another
    /// start or with a value that is not finite is refused. The file is written whole or not
    /// at all, and an existing file is not replaced.
    ///
    /// Returns what the write did, as [`Session::save`] does: a temporary file that could not
    /// be removed is named in [`Written::left_over`].
    ///
    /// The default refuses with [`EngineError::Unsupported`].
    fn save_preference_reference(
        &self,
        reference: &PreferenceReference,
        path: &Path,
    ) -> Result<Written, EngineError> {
        let _ = (reference, path);
        Err(EngineError::Unsupported {
            what: "training on preference pairs".to_owned(),
        })
    }

    /// Reads a reference that [`Session::save_preference_reference`] wrote, bit for bit. A
    /// reference of another start than this run's is refused, and so is a damaged file.
    ///
    /// The default refuses with [`EngineError::Unsupported`].
    fn load_preference_reference(
        &self,
        reference: VerifiedFile,
    ) -> Result<PreferenceReference, EngineError> {
        let _ = reference;
        Err(EngineError::Unsupported {
            what: "training on preference pairs".to_owned(),
        })
    }
}

/// How many trainable numbers a model has.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ParameterCount {
    /// The numbers the steps change.
    pub trainable: u64,
    /// The numbers that are frozen: named in [`Session::freeze`], or the model under an
    /// adapter.
    pub frozen: u64,
}

impl ParameterCount {
    /// All trainable numbers of the model, frozen or not. Saturates at [`u64::MAX`].
    pub fn total(&self) -> u64 {
        self.trainable.saturating_add(self.frozen)
    }
}

/// Why an engine refused a request or failed a step. Each kind has a stable code.
///
/// New kinds may be added; code outside this crate matches with a wildcard arm, or on
/// [`EngineError::code`].
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
#[non_exhaustive]
pub enum EngineError {
    /// The graph cannot be run. The code is the code of the [`PlanError`].
    #[error(transparent)]
    Plan(#[from] PlanError),
    /// A block of the recipe cannot be used. The code is the code of the [`UseError`].
    #[error("the {role} of the recipe cannot be used: {source}")]
    Recipe {
        /// The place in the recipe: `loss`, `optimizer` or `schedule`.
        role: &'static str,
        /// What is wrong with the use of the block.
        source: UseError,
    },
    /// The asked device does not exist on this machine or cannot be used.
    #[error(
        "no usable {} was found: {reason}. The run can use the processor instead: \
         set the device to \"cpu\"",
        device_name(.requested)
    )]
    DeviceUnavailable {
        /// The kind of device that was asked for.
        requested: DeviceChoice,
        /// What was found instead, or why the device cannot be used.
        reason: String,
    },
    /// A batch does not hold what the graph reads.
    #[error("the batch field \"{field}\" {reason}")]
    Batch {
        /// The name of the field.
        field: String,
        /// What is wrong with it, as the rest of the sentence.
        reason: String,
    },
    /// A block failed while it computed.
    #[error("{place}: {source}")]
    Block {
        /// Where the block runs: `node "<id>"`, or its place in the recipe.
        place: String,
        /// What the block reported.
        source: BlockError,
    },
    /// The loss of a step is not a finite number.
    #[error(
        "the loss is {loss} at step {step}; the step was not applied. A smaller learning \
         rate or a look at the data usually helps"
    )]
    NonFiniteLoss {
        /// The number of the step, counted from 0.
        step: u64,
        /// The value of the loss.
        loss: f32,
    },
    /// A checkpoint could not be written or read, or belongs to another model.
    #[error("the checkpoint \"{path}\" {reason}")]
    Checkpoint {
        /// The path of the checkpoint file.
        path: String,
        /// What went wrong, as the rest of the sentence.
        reason: String,
        /// The code the engine itself has for what went wrong, if it has one.
        cause: Option<&'static str>,
    },
    /// The request needs something this engine does not offer.
    #[error("this engine does not offer {what}")]
    Unsupported {
        /// What is not offered.
        what: String,
    },
    /// Weights could not be put into the trainable tensors, a trainable tensor could not be
    /// frozen, or an adapter could not be attached. The trainable tensors were left as they
    /// were.
    #[error("the trainable tensors were left as they were: {reason}")]
    Parameters {
        /// What was refused or failed, as the rest of the sentence.
        reason: String,
        /// The code the engine itself has for what is wrong, if it has one.
        cause: Option<&'static str>,
    },
    /// The library or device behind the engine failed.
    #[error("the engine failed: {reason}")]
    Backend {
        /// The message of the library or device.
        reason: String,
    },
}

impl EngineError {
    /// The stable code of this kind of error.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Plan(error) => error.code(),
            Self::Recipe { source, .. } => source.code(),
            Self::DeviceUnavailable { .. } => "EL-API-401",
            Self::Batch { .. } => "EL-API-402",
            Self::Block { .. } => "EL-API-403",
            Self::NonFiniteLoss { .. } => "EL-API-404",
            Self::Checkpoint { .. } => "EL-API-405",
            Self::Unsupported { .. } => "EL-API-406",
            Self::Backend { .. } => "EL-API-407",
            Self::Parameters { .. } => "EL-API-408",
        }
    }

    /// The most exact code for what went wrong: the one of the engine where the error states
    /// one, else [`EngineError::code`].
    pub fn cause_code(&self) -> &'static str {
        match self {
            Self::Checkpoint {
                cause: Some(cause), ..
            }
            | Self::Parameters {
                cause: Some(cause), ..
            } => cause,
            _ => self.code(),
        }
    }

    /// Whether the run could go on if it used the processor instead of the device it asked
    /// for. An interface offers that choice when this is true.
    pub fn can_fall_back_to_cpu(&self) -> bool {
        matches!(
            self,
            Self::DeviceUnavailable {
                requested: DeviceChoice::Gpu,
                ..
            }
        )
    }
}

fn device_name(device: &DeviceChoice) -> &'static str {
    match device {
        DeviceChoice::Cpu => "processor",
        DeviceChoice::Gpu => "graphics card",
    }
}
