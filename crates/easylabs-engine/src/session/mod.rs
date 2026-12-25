//! A model in training: the session behind [`Engine::compile`](easylabs_api::Engine).

mod adapter;
mod contract;
mod finite;
mod freeze;
mod import;
mod persist;
mod preference;
mod publish;
#[cfg(test)]
mod revision_tests;
mod step;

pub(crate) use adapter::{AdaptedModel, run_identity};
pub(crate) use contract::StateRules;
pub(crate) use preference::{LanguageModel, language_model, preference_identity};

use crate::{
    checkpoint::{self, HeaderLimits},
    error::{AdapterError, CheckpointError, PreferenceError, RunError},
    model::{Model, Sizes},
    ops::{BurnOps, Control},
    tensor::Stored,
};
use easylabs_api::{
    Batch, EngineError, EvalReport, Loss, Ops, Optimizer, ParamGroup, ParameterCount, PortTypes,
    PreferenceEvaluation, PreferencePair, PreferenceReference, PreferenceStepReport, Schedule,
    Session, StepReport, TARGET, TensorHandle, WeightMap, WeightPlan, WeightSource, shape,
};
use easylabs_ir::{BlockId, LoraSpec, PreferenceSpec, VerifiedFile, Written};
use std::{
    collections::{BTreeMap, BTreeSet},
    io::Read,
    path::Path,
    rc::Rc,
};
use step::engine_failed;

/// The names under which the blocks of the recipe keep state and draw random numbers.
const LOSS: &str = "loss";
const OPTIMIZER: &str = "optimizer";
const SCHEDULE: &str = "schedule";

/// One trainable tensor of the model.
pub(crate) struct Parameter {
    /// The name within the model: `<node>/<name>`.
    pub name: String,
    /// What the tensor is used for.
    pub group: ParamGroup,
    /// The current values, on the device, outside any recording.
    pub value: Stored,
    /// Whether the tensor is frozen: no step changes it, and the optimizer neither sees it
    /// nor keeps state for it.
    pub frozen: bool,
    /// The block of the node the tensor belongs to; for a tensor of an adapter, the block
    /// of the matrix it adapts.
    pub block: BlockId,
}

/// The blocks of the recipe, built for one session.
pub(crate) struct Recipe {
    /// The loss.
    pub loss: Box<dyn Loss>,
    /// The optimizer.
    pub optimizer: Box<dyn Optimizer>,
    /// The learning rate schedule.
    pub schedule: Box<dyn Schedule>,
    /// The number of steps of the whole run.
    pub total_steps: u64,
}

/// What a session is made from.
pub(crate) struct Parts {
    /// The tensor operations, on the device of the session.
    pub ops: BurnOps,
    /// The checked graph.
    pub model: Model,
    /// The blocks of the recipe.
    pub recipe: Recipe,
    /// The trainable tensors, one per slot of the model, with their starting values.
    pub parameters: Vec<Parameter>,
    /// The type of every field a batch may hold.
    pub batch_types: PortTypes,
    /// The fields the graph reads.
    pub batch_fields: BTreeSet<String>,
    /// The identity of the request, which a checkpoint has to match.
    pub fingerprint: String,
    /// The identity of the same request with each earlier revision of the standard blocks.
    pub earlier_fingerprints: Vec<(u32, String)>,
    /// The largest checkpoint file the session reads.
    pub max_checkpoint_bytes: u64,
    /// The most nodes a graph of the project may have, which bounds the header of a file.
    pub max_nodes: usize,
    /// What the blocks of the session keep, which a checkpoint is held to.
    pub rules: StateRules,
    /// The seed of the run, which the starting values of an adapter are drawn from.
    pub seed: u64,
    /// The most trainable numbers the safety profile allows, an adapter included.
    pub max_parameters: u64,
    /// The most rows of token ids a computation on preference pairs takes: two per pair.
    pub max_batch: u32,
    /// The identity of the model without its numbers: its graph and the blocks it uses.
    pub model_identity: String,
    /// The identity of the same model with each earlier revision of the standard blocks.
    pub earlier_model_identities: Vec<(u32, String)>,
    /// What preference pairs have to fit, or why the graph cannot score them.
    pub language: Result<LanguageModel, String>,
}

/// A model in training, on one device.
pub(crate) struct BurnSession {
    ops: BurnOps,
    control: Rc<Control>,
    model: Model,
    recipe: Recipe,
    parameters: Vec<Parameter>,
    batch_types: PortTypes,
    batch_fields: BTreeSet<String>,
    /// The identity of the request, as [`Engine::compile`](easylabs_api::Engine) made it.
    request_fingerprint: String,
    /// The identity of the same request with each earlier revision of the standard blocks,
    /// to tell a checkpoint of an earlier version from one of another request.
    earlier_fingerprints: Vec<(u32, String)>,
    /// The identity a checkpoint has to match: that of the request, and the names of the
    /// frozen tensors if there are any.
    fingerprint: String,
    max_checkpoint_bytes: u64,
    max_nodes: usize,
    rules: StateRules,
    steps_done: u64,
    /// The low-rank adapter, if one is attached.
    adapter: Option<adapter::Adapter>,
    seed: u64,
    max_parameters: u64,
    max_batch: u32,
    /// The identity of the model without its numbers, which an adapter and the reference
    /// of a run on preference pairs are bound to together with the numbers.
    model_identity: String,
    /// The identity of the same model with each earlier revision of the standard blocks, to
    /// tell an adapter file or a reference of an earlier version from one of another model.
    earlier_model_identities: Vec<(u32, String)>,
    /// What preference pairs have to fit, or why the graph cannot score them.
    language: Result<LanguageModel, String>,
    /// The run on preference pairs, if the session is one.
    preference: Option<preference::Preference>,
}

/// What a training step computed, before the session takes it over.
struct Outcome {
    report: StepReport,
    renewed: Vec<Stored>,
    /// For a step on preference pairs, the log-probability of every answer before the step:
    /// the chosen answers, then the rejected ones.
    log_probs: Option<Vec<f32>>,
}

impl BurnSession {
    /// A session before its first step.
    pub fn new(parts: Parts) -> Self {
        Self {
            control: parts.ops.control(),
            ops: parts.ops,
            model: parts.model,
            recipe: parts.recipe,
            parameters: parts.parameters,
            batch_types: parts.batch_types,
            batch_fields: parts.batch_fields,
            request_fingerprint: parts.fingerprint.clone(),
            earlier_fingerprints: parts.earlier_fingerprints,
            fingerprint: parts.fingerprint,
            max_checkpoint_bytes: parts.max_checkpoint_bytes,
            max_nodes: parts.max_nodes,
            rules: parts.rules,
            steps_done: 0,
            adapter: None,
            seed: parts.seed,
            max_parameters: parts.max_parameters,
            max_batch: parts.max_batch,
            model_identity: parts.model_identity,
            earlier_model_identities: parts.earlier_model_identities,
            language: parts.language,
            preference: None,
        }
    }

    /// Checks the batch against the types the session was prepared for and moves it to the
    /// device. `needs_target` says whether the field for the loss has to be there.
    fn upload(
        &mut self,
        batch: &Batch,
        needs_target: bool,
        sizes: &mut Sizes,
    ) -> Result<BTreeMap<String, TensorHandle>, EngineError> {
        let refused = |field: &str, reason: String| EngineError::Batch {
            field: field.to_owned(),
            reason,
        };
        let missing = self
            .batch_fields
            .iter()
            .map(String::as_str)
            .chain(needs_target.then_some(TARGET))
            .find(|field| !batch.contains_key(*field));
        if let Some(field) = missing {
            return Err(refused(field, "is missing".to_owned()));
        }
        let mut fields = BTreeMap::new();
        for (field, tensor) in batch {
            let Some(expected) = self.batch_types.get(field) else {
                let reason = "is not a field this session was prepared for".to_owned();
                return Err(refused(field, reason));
            };
            shape::bind(expected, tensor.dtype(), tensor.shape(), sizes).map_err(|fault| {
                refused(field, format!("does not have the type {expected}: {fault}"))
            })?;
            let handle = self
                .ops
                .tensor(tensor)
                .map_err(|source| refused(field, format!("cannot be used: {source}")))?;
            fields.insert(field.clone(), handle);
        }
        Ok(fields)
    }

    /// A handle to the current values of every trainable tensor.
    fn parameter_handles(&mut self) -> Vec<TensorHandle> {
        self.parameters
            .iter()
            .map(|parameter| self.ops.adopt(parameter.value.clone()))
            .collect()
    }
}

impl Session for BurnSession {
    fn steps_done(&self) -> u64 {
        self.steps_done
    }

    fn train_step(&mut self, batch: &Batch) -> Result<StepReport, EngineError> {
        if self.preference.is_some() {
            return Err(PreferenceError::PlainStep.refused());
        }
        self.take_step(batch, None).map(|outcome| outcome.report)
    }

    fn eval(&mut self, batch: &Batch) -> Result<EvalReport, EngineError> {
        let before = self.ops.kept().clone();
        let report = self.compute_eval(batch);
        self.ops.end_step();
        self.ops.set_kept(before);
        report
    }

    fn save(&self, path: &Path) -> Result<Written, EngineError> {
        let bytes = self.checkpoint_bytes().map_err(|error| error.at(path))?;
        publish::publish(path, &bytes).map_err(|error| error.at(path))
    }

    fn load(&mut self, checkpoint: VerifiedFile) -> Result<(), EngineError> {
        let path = checkpoint.path().to_owned();
        let bytes = self
            .read_checkpoint(checkpoint)
            .map_err(|error| error.at(&path))?;
        self.load_bytes(bytes).map_err(|error| error.at(&path))
    }

    fn load_weights(
        &mut self,
        source: &mut dyn WeightSource,
        plan: &WeightPlan,
    ) -> Result<(), EngineError> {
        self.model_may_change("loading weights from outside")?;
        if self.adapter.is_some() {
            return Err(AdapterError::WeightsAfterAdapter.refused());
        }
        self.import(source, plan).map_err(|error| error.refused())
    }

    fn freeze(&mut self, names: &[String]) -> Result<(), EngineError> {
        self.freeze_named(names).map_err(|error| error.refused())
    }

    fn parameter_count(&self) -> Result<ParameterCount, EngineError> {
        Ok(self.count_parameters())
    }

    fn adapt(&mut self, adapter: &LoraSpec) -> Result<(), EngineError> {
        self.model_may_change("attaching an adapter")?;
        self.adapt_new(adapter)
    }

    fn adapt_with(
        &mut self,
        adapter: &LoraSpec,
        numbers: &mut dyn WeightSource,
    ) -> Result<(), EngineError> {
        self.model_may_change("attaching an adapter")?;
        self.adapt_with_numbers(adapter, numbers)
    }

    fn save_adapter(&self, path: &Path) -> Result<Written, EngineError> {
        self.save_adapter_file(path)
    }

    fn load_adapter(
        &mut self,
        adapter: VerifiedFile,
        expected: &LoraSpec,
    ) -> Result<(), EngineError> {
        self.model_may_change("attaching an adapter")?;
        self.load_adapter_file(adapter, expected)
    }

    fn merged_weights(&self) -> Result<WeightMap, EngineError> {
        self.merged()
    }

    fn prefer(&mut self, preference: &PreferenceSpec) -> Result<(), EngineError> {
        self.prefer_pairs(preference)
    }

    fn preference_reference(
        &mut self,
        pairs: &[PreferencePair],
    ) -> Result<PreferenceReference, EngineError> {
        self.reference_of(pairs)
    }

    fn train_preferences(
        &mut self,
        pairs: &[PreferencePair],
        reference: &PreferenceReference,
    ) -> Result<PreferenceStepReport, EngineError> {
        self.train_on_pairs(pairs, reference)
    }

    fn eval_preferences(
        &mut self,
        pairs: &[PreferencePair],
        reference: Option<&PreferenceReference>,
    ) -> Result<PreferenceEvaluation, EngineError> {
        self.evaluate_pairs(pairs, reference)
    }

    fn save_preference_reference(
        &self,
        reference: &PreferenceReference,
        path: &Path,
    ) -> Result<Written, EngineError> {
        self.save_reference(reference, path)
    }

    fn load_preference_reference(
        &self,
        reference: VerifiedFile,
    ) -> Result<PreferenceReference, EngineError> {
        self.load_reference(reference)
    }
}

impl BurnSession {
    /// Takes one training step on `batch`, of preference pairs if `pairs` is given, and
    /// takes its new values over. Nothing of the session changes if the step fails.
    fn take_step(
        &mut self,
        batch: &Batch,
        pairs: Option<&preference::Prepared>,
    ) -> Result<Outcome, EngineError> {
        // A complete run takes no further step; the count after this step is known before
        // anything is computed, and it is taken over together with the new values.
        let total = self.recipe.total_steps;
        let done = self
            .steps_done
            .checked_add(1)
            .filter(|done| *done <= total)
            .ok_or_else(|| RunError::Complete { total }.refused())?;
        let before = self.ops.kept().clone();
        let outcome = self
            .compute_step(batch, &before, pairs)
            .and_then(|outcome| {
                // The optimizer may have made its state just now; the session must still be
                // able to save a checkpoint it can load again.
                self.check_checkpoint_size()?;
                Ok(outcome)
            });
        self.ops.end_step();
        match outcome {
            Ok(mut outcome) => {
                let trainable = self
                    .parameters
                    .iter_mut()
                    .filter(|parameter| !parameter.frozen);
                for (parameter, value) in trainable.zip(std::mem::take(&mut outcome.renewed)) {
                    parameter.value = value;
                }
                self.steps_done = done;
                Ok(outcome)
            }
            Err(error) => {
                self.ops.set_kept(before);
                Err(error)
            }
        }
    }
}

impl BurnSession {
    /// The bytes of a checked checkpoint file, read from its start. A file larger than the
    /// session reads is refused before it is read, and reading stops one byte past the
    /// limit, also if the file grew after its check. The bytes read are hashed once more:
    /// where the system lets a checked file be written to, it may have changed since.
    fn read_checkpoint(&self, checkpoint: VerifiedFile) -> Result<Vec<u8>, CheckpointError> {
        let limit = self.max_checkpoint_bytes;
        let recorded = checkpoint.sha256().to_owned();
        let too_large = || CheckpointError::Read {
            reason: format!("the file is larger than {limit} bytes"),
        };
        if checkpoint.size() > limit {
            return Err(too_large());
        }
        let mut bytes = Vec::new();
        bytes
            .try_reserve_exact(usize::try_from(checkpoint.size()).unwrap_or(usize::MAX))
            .map_err(|error| CheckpointError::Read {
                reason: format!("there is no memory for it: {error}"),
            })?;
        checkpoint
            .take(limit.saturating_add(1))
            .read_to_end(&mut bytes)
            .map_err(|error| CheckpointError::Read {
                reason: error.to_string(),
            })?;
        if u64::try_from(bytes.len()).unwrap_or(u64::MAX) > limit {
            return Err(too_large());
        }
        checkpoint::same_checksum(&bytes, &recorded)?;
        Ok(bytes)
    }

    /// How large the header of a file may be that the session reads or writes.
    fn header_limits(&self) -> HeaderLimits {
        HeaderLimits::for_model(self.max_nodes, self.parameters.len())
    }

    /// The bytes of a checkpoint of the session as it is now. Refused are a model or
    /// optimizer state with a number that is not finite, and a file larger than a session
    /// reads.
    fn checkpoint_bytes(&self) -> Result<Vec<u8>, CheckpointError> {
        let checkpoint = self.snapshot().map_err(|error| CheckpointError::Encode {
            reason: error.to_string(),
        })?;
        checkpoint.check_finite(OPTIMIZER)?;
        let bytes = checkpoint::encode(&checkpoint)?;
        let size = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
        if size > self.max_checkpoint_bytes {
            return Err(CheckpointError::TooLarge {
                bytes: size,
                limit: self.max_checkpoint_bytes,
            });
        }
        Ok(bytes)
    }

    /// Continues from the bytes of a checkpoint file. Nothing of the session changes if
    /// they are refused.
    ///
    /// Reading the file and judging its bytes are separate steps: a caller that has
    /// already read and verified a file hands its bytes here. The bytes are dropped as soon
    /// as they are decoded, so that they and the tensors on the device are not in memory at
    /// the same time. While they are decoded, the bytes and the decoded values are: about
    /// twice the size of the file, which the session limits.
    fn load_bytes(&mut self, bytes: Vec<u8>) -> Result<(), CheckpointError> {
        // A checkpoint of another request, length or beyond its end is refused from its
        // header, and so is one whose tensors are not those of the model or lie over the
        // limit of a single tensor: before a tensor is decoded into a second copy.
        let checkpoint = checkpoint::decode_accepted(
            &bytes,
            &self.header_limits(),
            |header| self.check_identity(header),
            |described| self.check_described(described),
        )?;
        drop(bytes);
        let (values, kept) = self.restored(&checkpoint)?;
        let steps_done = checkpoint.steps_done;
        drop(checkpoint);
        for (parameter, value) in self.parameters.iter_mut().zip(values) {
            parameter.value = value;
        }
        self.ops.set_kept(kept);
        self.steps_done = steps_done;
        Ok(())
    }
}
