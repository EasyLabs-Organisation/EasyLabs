//! The engine: [`Engine`] implemented with Burn.

use crate::{
    blocks::check_tables,
    device::{self, GpuPreference},
    error::{CheckpointError, RunError},
    fingerprint::{model_identity, request_identity},
    model::Model,
    ops::{BurnOps, guarded, transfer},
    session::{BurnSession, Parameter, Parts, Recipe, StateRules, language_model},
    tensor::Budget,
};
use easylabs_api::{
    BlockError, CompileRequest, DeviceInfo, Engine, EngineError, Init, Ops, OpsError, Session,
    TARGET, UseError, parameter_name, plan_graph,
};
use easylabs_ir::{BlockId, DType, DeviceChoice, EngineInfo, Limits, NodeId};
use std::collections::BTreeMap;

/// The name the engine records in a run manifest.
const ENGINE_NAME: &str = "burn";
/// The version of the library the engine computes with: the pin of `burn` in the workspace.
const ENGINE_VERSION: &str = "0.22.1";

/// The bytes of one trainable number in a checkpoint.
const BYTES_PER_PARAMETER: u64 = 4;

const BYTES_PER_MIB: u64 = 1024 * 1024;

/// Unless the caller sets it, a checkpoint may take this share of the worker's memory
/// (here a quarter). While one is loaded, three copies are in main memory at once: the
/// bytes of the file or the tensors decoded from them, the tensors made from those, and
/// the tensors of the session they replace. The last quarter is left for everything else.
const CHECKPOINT_SHARE_OF_MEMORY: u64 = 4;

/// The compute engine of EasyLabs, built on Burn.
///
/// It computes on the processor, where two runs with the same seed give the same bits, and
/// on a graphics card if the machine has one that can be used. A missing card is reported
/// as [`EngineError::DeviceUnavailable`]; nothing ends the program.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct BurnEngine {
    gpu: GpuPreference,
    checkpoint_limit: Option<u64>,
    tensor_limit: Option<u64>,
}

impl BurnEngine {
    /// An engine that uses the graphics card the graphics interface prefers.
    pub fn new() -> Self {
        Self::default()
    }

    /// An engine for which "the graphics card" means the card `preference` names.
    pub fn with_gpu(preference: GpuPreference) -> Self {
        Self {
            gpu: preference,
            ..Self::default()
        }
    }

    /// The same engine, whose sessions read checkpoints of up to `max_bytes` bytes.
    ///
    /// A checkpoint is not one of the small files the safety profile bounds with
    /// [`FileLimits::max_file_bytes`](easylabs_ir::FileLimits): it holds every trainable
    /// number and the state of the optimizer. Without this setting the limit is a quarter of
    /// the worker's memory ([`WorkerLimits::memory_mib`](easylabs_ir::WorkerLimits)), the
    /// most a checkpoint may take so that loading it fits beside the session.
    ///
    /// A session refuses to start, or to take a step, after which its checkpoint would be
    /// larger than this; so every checkpoint it writes can be loaded again.
    pub fn with_checkpoint_limit(self, max_bytes: u64) -> Self {
        Self {
            checkpoint_limit: Some(max_bytes),
            ..self
        }
    }

    /// The same engine, whose tensor operations refuse a result that would take more than
    /// `max_bytes` bytes, before anything is reserved for it. A session keeps to the same
    /// limit for every tensor it makes: its starting values, the numbers of a batch,
    /// weights loaded from outside and the tensors of a checkpoint. A copy in main memory
    /// keeps to it as well: what [`Ops::read`](easylabs_api::Ops::read) and
    /// [`Ops::read_i64`](easylabs_api::Ops::read_i64) hand out and the outputs of an
    /// evaluation, where a truth value takes 4 or 8 bytes.
    ///
    /// A number counts 4 bytes, a whole number 8, and a truth value the bytes its device
    /// keeps it in: 1 on the processor, 4 on a graphics card whose shader language has no
    /// single byte for it. The limit is checked for every result and every copy. What one
    /// operation holds for a moment while it computes is not counted: the norms, for
    /// instance, compute a line in twice or four times the width of its numbers. Operations
    /// on truth values keep them truth values throughout.
    ///
    /// Without this setting a session allows a single tensor the memory of the worker
    /// ([`WorkerLimits::memory_mib`](easylabs_ir::WorkerLimits)), and the operations of
    /// [`BurnEngine::ops`] allow what this machine can address. The limit holds for each
    /// tensor on its own, not for all of them together; the worker's own memory limit stays
    /// the last bound.
    pub fn with_tensor_limit(self, max_bytes: u64) -> Self {
        Self {
            tensor_limit: Some(max_bytes),
            ..self
        }
    }

    /// The largest checkpoint a session under `limits` reads.
    fn checkpoint_limit(&self, limits: &Limits) -> u64 {
        self.checkpoint_limit.unwrap_or_else(|| {
            u64::from(limits.worker.memory_mib).saturating_mul(BYTES_PER_MIB)
                / CHECKPOINT_SHARE_OF_MEMORY
        })
    }

    /// The device of kind `kind`, as [`Engine::devices`] lists it, or none if this machine
    /// has no such device to use. Unlike [`Engine::devices`], a request for the processor
    /// does not look for a graphics card.
    pub fn device(&self, kind: DeviceChoice) -> Option<DeviceInfo> {
        device::find(kind, self.gpu)
    }

    /// Whether this process has asked for a graphics card yet: then the graphics runtime
    /// and its driver may have been set up. Work on the processor alone never asks.
    pub fn gpu_asked() -> bool {
        device::gpu_asked()
    }

    /// Fresh tensor operations on a device of this engine, whose random numbers start from
    /// `seed`: what [`check_block`](easylabs_api::check_block) is run with, so that the
    /// acceptance check also covers the gradient.
    pub fn ops(&self, device: DeviceChoice, seed: u64) -> Result<Box<dyn Ops>, OpsError> {
        let opened = device::open(device, self.gpu).map_err(|error| OpsError::Unsupported {
            operation: "open",
            reason: error.to_string(),
        })?;
        let budget = self
            .tensor_limit
            .map_or_else(Budget::unbounded, Budget::new);
        Ok(Box::new(BurnOps::new(opened, seed, budget)))
    }
}

/// The error for a block of the recipe that cannot be used.
fn in_recipe(role: &'static str) -> impl Fn(UseError) -> EngineError {
    move |source| EngineError::Recipe { role, source }
}

/// Whether numbers can be drawn from `init`: a finite constant, a finite positive bound, or a
/// finite deviation that is not negative.
fn finite_init(init: Init) -> bool {
    match init {
        Init::Constant(value) => value.is_finite(),
        Init::Uniform { bound } => bound.is_finite() && bound > 0.0,
        Init::Normal { deviation } => deviation.is_finite() && deviation >= 0.0,
    }
}

/// Requires a run of at least one step and of no more than the safety profile allows.
fn check_steps(planned: u64, limits: &Limits) -> Result<(), EngineError> {
    let limit = limits.training.max_steps;
    if planned == 0 {
        return Err(RunError::NoSteps.refused());
    }
    if planned > limit {
        return Err(RunError::TooManySteps { planned, limit }.refused());
    }
    Ok(())
}

impl Engine for BurnEngine {
    fn info(&self) -> EngineInfo {
        EngineInfo {
            name: ENGINE_NAME.to_owned(),
            version: ENGINE_VERSION.to_owned(),
        }
    }

    fn devices(&self) -> Vec<DeviceInfo> {
        device::list(self.gpu)
    }

    fn compile(&self, request: &CompileRequest<'_>) -> Result<Box<dyn Session>, EngineError> {
        check_steps(request.total_steps, request.limits)?;
        let plan = plan_graph(
            request.graph,
            request.registry,
            request.limits,
            request.batch,
        )?;
        check_tables(request.graph, &plan)?;
        let registry = request.registry;
        let loss = registry.loss(request.loss).map_err(in_recipe("loss"))?;
        let optimizer = registry
            .optimizer(request.optimizer)
            .map_err(in_recipe("optimizer"))?;
        let schedule = registry
            .schedule(request.schedule)
            .map_err(in_recipe("schedule"))?;

        let rejected = |source: BlockError| {
            in_recipe("loss")(UseError::Rejected {
                block: request.loss.id.clone(),
                source,
            })
        };
        let Some(prediction) = plan.output_types.first() else {
            return Err(rejected(BlockError::Invalid {
                reason: "the graph has no output a loss could be computed from".to_owned(),
            }));
        };
        let Some(target) = request.batch.get(TARGET) else {
            return Err(rejected(BlockError::Invalid {
                reason: format!("the data has no field \"{TARGET}\" to compare the model with"),
            }));
        };
        loss.accepts(prediction, target).map_err(rejected)?;

        // The trainable numbers alone already have to fit; what the optimizer keeps is only
        // known after its first step, which checks the whole checkpoint.
        let max_checkpoint_bytes = self.checkpoint_limit(request.limits);
        let weight_bytes = plan.parameter_count.saturating_mul(BYTES_PER_PARAMETER);
        if weight_bytes > max_checkpoint_bytes {
            let too_large = CheckpointError::TooLarge {
                bytes: weight_bytes,
                limit: max_checkpoint_bytes,
            };
            return Err(too_large.before_saving());
        }

        let identity = request_identity(request)?;
        let model_identities = model_identity(request)?;
        let rules = StateRules::new(request);
        let device = device::open(request.device, self.gpu)?;
        let budget = Budget::new(self.tensor_limit.unwrap_or_else(|| {
            u64::from(request.limits.worker.memory_mib).saturating_mul(BYTES_PER_MIB)
        }));
        let ops = BurnOps::new(device, request.seed, budget);
        let batch_fields = plan.batch_fields.clone();
        let language = language_model(&plan, request.graph, request.batch);
        let model = Model::new(plan);
        let blocks: BTreeMap<&NodeId, &BlockId> = request
            .graph
            .nodes
            .iter()
            .map(|node| (&node.id, &node.block))
            .collect();
        let mut parameters = Vec::with_capacity(model.slots().len());
        // In the order of the slots of the model: node by node, as each layer declared them.
        for node in model.nodes() {
            let failed = |source: BlockError| EngineError::Block {
                place: format!("node \"{}\"", node.id),
                source,
            };
            let block = blocks
                .get(&node.id)
                .map(|block| (*block).clone())
                .ok_or_else(|| EngineError::Backend {
                    reason: format!("the node \"{}\" is not in the graph", node.id),
                })?;
            for declared in &node.params {
                let name = parameter_name(&node.id, &declared.name);
                // Before the starting values are computed: a tensor over the limit is not
                // reserved, on the host or on the device.
                budget
                    .check("tensor", &declared.shape, DType::F32)
                    .map_err(|source| failed(source.into()))?;
                // A session starts from finite numbers only: a constant, a bound or a
                // deviation that is not finite, or a draw past the largest `f32`, is refused.
                if !finite_init(declared.init) {
                    return Err(failed(BlockError::Invalid {
                        reason: format!(
                            "the trainable tensor \"{name}\" is to start as {:?}, which is no \
                             distribution of finite numbers",
                            declared.init
                        ),
                    }));
                }
                let values = declared
                    .initial_values(request.seed, &name)
                    .map_err(failed)?;
                if let Some(position) = values.iter().position(|value| !value.is_finite()) {
                    return Err(failed(BlockError::Invalid {
                        reason: format!(
                            "the starting value {position} of the trainable tensor \"{name}\" is \
                             {}, not a finite number ({:?})",
                            values[position], declared.init
                        ),
                    }));
                }
                let value = guarded("tensor", || {
                    transfer::float_tensor(ops.device(), &declared.shape, &values)
                })
                .map_err(|source| failed(source.into()))?;
                parameters.push(Parameter {
                    name,
                    group: declared.group,
                    value,
                    frozen: false,
                    block: block.clone(),
                });
            }
        }
        let session = BurnSession::new(Parts {
            ops,
            model,
            recipe: Recipe {
                loss,
                optimizer,
                schedule,
                total_steps: request.total_steps,
            },
            parameters,
            batch_types: request.batch.clone(),
            batch_fields,
            fingerprint: identity.current,
            earlier_fingerprints: identity.earlier,
            max_checkpoint_bytes,
            max_nodes: request.limits.graph.max_nodes,
            rules,
            seed: request.seed,
            max_parameters: request.limits.training.max_parameters,
            max_batch: request.limits.training.max_batch,
            model_identity: model_identities.current,
            earlier_model_identities: model_identities.earlier,
            language,
        });
        // The whole checkpoint, header included, has to fit as well; what the optimizer
        // keeps is checked after each step.
        session.check_checkpoint_size()?;
        Ok(Box::new(session))
    }
}
