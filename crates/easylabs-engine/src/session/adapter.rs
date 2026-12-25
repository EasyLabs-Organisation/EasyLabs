//! Low-rank adapters (LoRA): a small trainable addition to chosen matrices of a model whose
//! own trainable tensors are frozen.
//!
//! The adapter wraps the trainable tensors, not the blocks. Before the model computes, every
//! adapted matrix `W` (`[d_in, d_out]`, as EasyLabs keeps a matrix) is replaced by
//! `W + s * A * B` with `s = alpha / rank`, `A` of shape `[d_in, rank]` and `B` of shape
//! `[rank, d_out]`; the block gets that matrix as if it were its own. So every block that
//! takes a matrix can be adapted, a linear layer as well as the projections of an attention
//! or a table shared by an embedding and an output head, without a second version of it.
//!
//! The addition is computed as `W - ((A * B) * (-s) + 0)`. Adding `+0` turns a `-0` into
//! `+0` and changes no other number, and subtracting `+0` gives every number back bit for
//! bit, `-0` included. So while `B` holds zeros the model computes with exactly its own
//! matrices, and a model with the adapter merged in computes exactly as the adapted one.

use super::{
    BurnSession, Parameter, freeze, import::read_numbers, persist::saved, preference::identity_of,
    publish,
};
use crate::{
    checkpoint::{
        Checkpoint, SavedValues,
        adapter::{self as file, AdaptedMatrix, AdapterFile, Unreadable},
    },
    error::{AdapterError, CheckpointError, ParameterError},
    ops::{BurnOps, guarded, transfer},
    tensor::Stored,
};
use burn::tensor::Device;
use easylabs_api::{
    CompileRequest, EngineError, Init, Ops, OpsError, ParamDecl, ParamGroup, ParameterCount,
    TensorHandle, WeightMap, WeightSource, element_count, parameter_name, plan_graph,
};
use easylabs_ir::{BlockId, DType, LoraSpec, NodeId, VerifiedFile, Written};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

/// What the name of a tensor of an adapter starts with. A node id holds no colon, so no
/// trainable tensor of a model is named like this.
const PREFIX: &str = "lora:";

/// The name of `A`, the tensor of the adapter of the matrix `base` that its input meets.
pub(crate) fn down_name(base: &str) -> String {
    format!("{PREFIX}{base}:a")
}

/// The name of `B`, the tensor of the adapter of the matrix `base` that starts as zeros.
pub(crate) fn up_name(base: &str) -> String {
    format!("{PREFIX}{base}:b")
}

/// One adapted matrix: where it and its two tensors are among the trainable tensors of the
/// session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Adapted {
    /// The matrix `W` of the model.
    pub base: usize,
    /// `A`, of shape `[d_in, rank]`.
    pub down: usize,
    /// `B`, of shape `[rank, d_out]`.
    pub up: usize,
}

/// The adapter of a session.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Adapter {
    /// The adapter as it was asked for.
    pub spec: LoraSpec,
    /// `alpha / rank`, as the model computes with it.
    pub scale: f32,
    /// The adapted matrices, in the order of the trainable tensors of the model.
    pub layers: Vec<Adapted>,
}

impl Adapter {
    /// What a checkpoint is held to: the adapter as it was asked for, its scale and the
    /// names of the matrices it adapts.
    pub fn identity(&self, parameters: &[Parameter]) -> Value {
        let adapted: Vec<&str> = self
            .layers
            .iter()
            .map(|layer| parameters[layer.base].name.as_str())
            .collect();
        stated(&self.spec, self.scale, &adapted)
    }
}

/// What a checkpoint is held to of the adapter `spec` with the scale `scale` that adapts the
/// matrices `adapted`, in the order of the trainable tensors of the model.
fn stated(spec: &LoraSpec, scale: f32, adapted: &[&str]) -> Value {
    json!({
        "spec": spec,
        "scale": scale.to_bits(),
        "adapted": adapted,
    })
}

/// What an adapter adds to the identity of a request, told without a session.
pub(crate) struct AdaptedModel {
    /// Every trainable tensor of the model: all of them are frozen under an adapter.
    frozen: BTreeSet<String>,
    /// The identity of the adapter.
    adapter: Value,
}

impl AdaptedModel {
    /// The model of `request` with the adapter `spec`.
    pub fn of(request: &CompileRequest<'_>, spec: &LoraSpec) -> Result<Self, EngineError> {
        let scale = scale(spec).map_err(|error| error.refused())?;
        let plan = plan_graph(
            request.graph,
            request.registry,
            request.limits,
            request.batch,
        )?;
        let blocks: BTreeMap<&NodeId, &BlockId> = request
            .graph
            .nodes
            .iter()
            .map(|node| (&node.id, &node.block))
            .collect();
        let mut names = Vec::new();
        let mut adapted = Vec::new();
        for node in &plan.nodes {
            for declared in &node.params {
                let name = parameter_name(&node.id, &declared.name);
                let chosen = blocks.get(&node.id).is_some_and(|block| {
                    spec.targets
                        .iter()
                        .any(|target| target.chooses(&name, block))
                });
                if chosen {
                    adapted.push(name.clone());
                }
                names.push(name);
            }
        }
        let adapted: Vec<&str> = adapted.iter().map(String::as_str).collect();
        Ok(Self {
            adapter: stated(spec, scale, &adapted),
            frozen: names.into_iter().collect(),
        })
    }
}

/// The identity a checkpoint of a session carries, where `request` is the identity of its
/// request, with the adapter of `adapted` and the run on preference pairs `preference`
/// ([`preference_identity`](super::preference_identity)).
pub(crate) fn run_identity(
    request: &str,
    adapted: Option<&AdaptedModel>,
    preference: Option<Value>,
) -> String {
    let frozen = adapted
        .into_iter()
        .flat_map(|model| &model.frozen)
        .map(String::as_str);
    let adapter = adapted.map(|model| model.adapter.clone());
    freeze::identity(request, frozen, adapter, preference)
}

/// The matrices an adapter chooses in a model, checked, before anything is made.
pub(super) struct Planned {
    /// `alpha / rank` as a 32-bit number.
    scale: f32,
    /// The positions of the chosen matrices among the trainable tensors.
    bases: Vec<usize>,
}

/// The tensors the model computes with: `handles` holds one tensor per trainable tensor of
/// the session, model and adapter; the answer holds one per trainable tensor of the model,
/// each adapted matrix replaced by `W + s * A * B`.
pub(crate) fn effective(
    ops: &mut dyn Ops,
    adapter: Option<&Adapter>,
    handles: &[TensorHandle],
    slots: usize,
) -> Result<Vec<TensorHandle>, OpsError> {
    let Some(mut used) = handles.get(..slots).map(<[TensorHandle]>::to_vec) else {
        return Err(OpsError::Shape {
            operation: "adapter",
            reason: format!(
                "the model has {slots} trainable tensors, {} were given",
                handles.len()
            ),
        });
    };
    if let Some(adapter) = adapter {
        for layer in &adapter.layers {
            let tensor = |position: usize| {
                handles
                    .get(position)
                    .copied()
                    .ok_or_else(|| OpsError::Shape {
                        operation: "adapter",
                        reason: format!("the trainable tensor {position} was not given"),
                    })
            };
            used[layer.base] = adapted(
                ops,
                tensor(layer.base)?,
                tensor(layer.down)?,
                tensor(layer.up)?,
                adapter.scale,
            )?;
        }
    }
    Ok(used)
}

/// `W + s * A * B`, computed as `W - ((A * B) * (-s) + 0)`: bit for bit `W` while `A * B`
/// holds zeros of either sign, and `W + s * A * B` rounded once otherwise.
fn adapted(
    ops: &mut dyn Ops,
    weight: TensorHandle,
    down: TensorHandle,
    up: TensorHandle,
    scale: f32,
) -> Result<TensorHandle, OpsError> {
    let product = ops.matmul(down, up)?;
    let scaled = ops.mul_scalar(product, -scale)?;
    let positive_zeros = ops.add_scalar(scaled, 0.0)?;
    ops.sub(weight, positive_zeros)
}

/// The scale `alpha / rank` as the model computes with it, or the refusal of `alpha`.
fn scale(spec: &LoraSpec) -> Result<f32, AdapterError> {
    let refused = AdapterError::Alpha {
        alpha: spec.alpha,
        rank: spec.rank,
    };
    if !(spec.alpha.is_finite() && spec.alpha > 0.0) {
        return Err(refused);
    }
    let scale = (spec.alpha / f64::from(spec.rank)) as f32;
    if scale.is_finite() && scale > 0.0 {
        Ok(scale)
    } else {
        Err(refused)
    }
}

/// The number of elements of a tensor of `shape`, as a whole number of 64 bits.
fn count(shape: &[usize]) -> Option<u64> {
    element_count(shape).and_then(|count| u64::try_from(count).ok())
}

/// The tensor `name` of an adapter, of shape `shape`, read from `source`.
fn adapter_tensor(
    source: &mut dyn WeightSource,
    device: &Device,
    name: &str,
    shape: &[usize],
) -> Result<Stored, ParameterError> {
    let info = source
        .info(name)
        .ok_or_else(|| ParameterError::UnknownSource {
            source_name: name.to_owned(),
        })?;
    if info.shape != shape {
        return Err(ParameterError::Shape {
            source_name: name.to_owned(),
            parameter: name.to_owned(),
            found: info.shape,
            expected: shape.to_vec(),
            layout: "as the model holds it",
        });
    }
    let numbers = read_numbers(source, name, &info)?;
    guarded("adapter", || {
        transfer::float_tensor(device, shape, &numbers)
    })
    .map_err(|error| ParameterError::Device {
        parameter: name.to_owned(),
        reason: error.to_string(),
    })
}

impl BurnSession {
    /// The number of trainable tensors of the model, without those of an adapter.
    fn model_tensors(&self) -> usize {
        self.model.slots().len()
    }

    /// The trainable numbers of the session, split by whether the steps change them.
    pub(super) fn count_parameters(&self) -> ParameterCount {
        let mut counted = ParameterCount::default();
        for parameter in &self.parameters {
            let numbers = count(&parameter.value.shape).unwrap_or(u64::MAX);
            let into = match parameter.frozen {
                true => &mut counted.frozen,
                false => &mut counted.trainable,
            };
            *into = into.saturating_add(numbers);
        }
        counted
    }

    /// Finds and checks the matrices `spec` chooses, before anything is made.
    fn plan_adapter(&self, spec: &LoraSpec) -> Result<Planned, EngineError> {
        self.ready_for_adapter()?;
        let refused = |error: AdapterError| Err(error.refused());
        if spec.rank == 0 {
            return refused(AdapterError::NoRank);
        }
        let scale = scale(spec).map_err(|error| error.refused())?;
        if spec.targets.is_empty() {
            return refused(AdapterError::NoTargets);
        }
        let model = &self.parameters[..self.model_tensors()];
        // Every chosen matrix, with the target that chose it.
        let mut chosen: BTreeMap<usize, usize> = BTreeMap::new();
        for (index, target) in spec.targets.iter().enumerate() {
            let mut found = false;
            for (position, parameter) in model.iter().enumerate() {
                if target.chooses(&parameter.name, &parameter.block) {
                    if let Some(&first) = chosen.get(&position) {
                        return refused(AdapterError::SameMatrix {
                            tensor: parameter.name.clone(),
                            first,
                            second: index,
                        });
                    }
                    chosen.insert(position, index);
                    found = true;
                }
            }
            if !found {
                return refused(AdapterError::NoMatch {
                    index,
                    tensor: target.tensor.clone(),
                    block: target.block.as_ref().map(ToString::to_string),
                });
            }
        }
        let rank = usize::try_from(spec.rank).unwrap_or(usize::MAX);
        let mut added = 0_u64;
        let budget = self.ops.budget();
        for &position in chosen.keys() {
            let parameter = &model[position];
            let shape = &parameter.value.shape;
            let &[rows, columns] = shape.as_slice() else {
                return refused(AdapterError::NotAMatrix {
                    tensor: parameter.name.clone(),
                    shape: shape.clone(),
                });
            };
            let largest = rows.min(columns);
            if rank > largest {
                return refused(AdapterError::RankTooLarge {
                    rank: spec.rank,
                    tensor: parameter.name.clone(),
                    shape: shape.clone(),
                    largest,
                });
            }
            for (name, tensor_shape) in [
                (down_name(&parameter.name), [rows, rank]),
                (up_name(&parameter.name), [rank, columns]),
            ] {
                budget
                    .check("adapter", &tensor_shape, DType::F32)
                    .map_err(|error| {
                        AdapterError::TensorUnusable {
                            tensor: name,
                            reason: error.to_string(),
                        }
                        .refused()
                    })?;
            }
            // r * (d_in + d_out) numbers per matrix.
            added = u64::try_from(rows)
                .ok()
                .and_then(|rows| rows.checked_add(u64::try_from(columns).ok()?))
                .and_then(|sides| sides.checked_mul(u64::from(spec.rank)))
                .and_then(|numbers| added.checked_add(numbers))
                .unwrap_or(u64::MAX);
        }
        let found = self.count_parameters().total().saturating_add(added);
        if found > self.max_parameters {
            return refused(AdapterError::TooManyParameters {
                found,
                limit: self.max_parameters,
            });
        }
        Ok(Planned {
            scale,
            bases: chosen.into_keys().collect(),
        })
    }

    /// Attaches a new adapter: `A` with small random numbers named after it and seeded from
    /// the seed of the run, `B` with zeros.
    pub(super) fn adapt_new(&mut self, spec: &LoraSpec) -> Result<(), EngineError> {
        let planned = self.plan_adapter(spec)?;
        let rank = usize::try_from(spec.rank).unwrap_or(usize::MAX);
        let device = self.ops.device().clone();
        let mut tensors = Vec::with_capacity(planned.bases.len());
        for &base in &planned.bases {
            let parameter = &self.parameters[base];
            let (rows, columns) = (parameter.value.shape[0], parameter.value.shape[1]);
            let unusable = |tensor: &str, reason: String| {
                AdapterError::TensorUnusable {
                    tensor: tensor.to_owned(),
                    reason,
                }
                .refused()
            };
            let down = ParamDecl {
                name: down_name(&parameter.name),
                shape: vec![rows, rank],
                // As the matrices of the standard layers: about the size of one input.
                init: Init::Uniform {
                    bound: 1.0 / (rows as f32).sqrt(),
                },
                group: ParamGroup::Weight,
            };
            let values = down
                .initial_values(self.seed, &down.name)
                .map_err(|error| unusable(&down.name, error.to_string()))?;
            if values.iter().any(|value| !value.is_finite()) {
                return Err(unusable(
                    &down.name,
                    "its starting values are not finite".to_owned(),
                ));
            }
            let down_value = guarded("adapter", || {
                transfer::float_tensor(&device, &down.shape, &values)
            })
            .map_err(|error| unusable(&down.name, error.to_string()))?;
            let up = up_name(&parameter.name);
            let zeros = vec![0.0_f32; rank.saturating_mul(columns)];
            let up_value = guarded("adapter", || {
                transfer::float_tensor(&device, &[rank, columns], &zeros)
            })
            .map_err(|error| unusable(&up, error.to_string()))?;
            tensors.push((down_value, up_value));
        }
        self.install(spec, planned, tensors)
    }

    /// Attaches an adapter with the numbers of `source`, which holds `A` and `B` of every
    /// chosen matrix and nothing else.
    pub(super) fn adapt_with_numbers(
        &mut self,
        spec: &LoraSpec,
        source: &mut dyn WeightSource,
    ) -> Result<(), EngineError> {
        let planned = self.plan_adapter(spec)?;
        let rank = usize::try_from(spec.rank).unwrap_or(usize::MAX);
        let device = self.ops.device().clone();
        let mut tensors = Vec::with_capacity(planned.bases.len());
        let mut used = BTreeSet::new();
        for &base in &planned.bases {
            let parameter = &self.parameters[base];
            let (rows, columns) = (parameter.value.shape[0], parameter.value.shape[1]);
            let mut tensor = |name: String, shape: [usize; 2]| -> Result<Stored, ParameterError> {
                let value = adapter_tensor(source, &device, &name, &shape)?;
                used.insert(name);
                Ok(value)
            };
            let pair = tensor(down_name(&parameter.name), [rows, rank]).and_then(|down| {
                let up = tensor(up_name(&parameter.name), [rank, columns])?;
                Ok((down, up))
            });
            tensors.push(pair.map_err(|error: ParameterError| error.refused())?);
        }
        if let Some(name) = source.names().into_iter().find(|name| !used.contains(name)) {
            return Err(ParameterError::Unused { source_name: name }.refused());
        }
        self.install(spec, planned, tensors)
    }

    /// Puts an adapter with these tensors into the session: the matrices of `planned`, each
    /// with its `A` and `B`. Every trainable tensor of the model is frozen. If a checkpoint
    /// of the session would then be larger than a session reads, nothing changes.
    fn install(
        &mut self,
        spec: &LoraSpec,
        planned: Planned,
        tensors: Vec<(Stored, Stored)>,
    ) -> Result<(), EngineError> {
        let model_tensors = self.model_tensors();
        let frozen_before: Vec<bool> = self.parameters.iter().map(|p| p.frozen).collect();
        let fingerprint_before = self.fingerprint.clone();
        let mut layers = Vec::with_capacity(planned.bases.len());
        for (&base, (down, up)) in planned.bases.iter().zip(tensors) {
            let name = self.parameters[base].name.clone();
            let block = self.parameters[base].block.clone();
            let down_position = self.parameters.len();
            layers.push(Adapted {
                base,
                down: down_position,
                up: down_position + 1,
            });
            for (tensor_name, value) in [(down_name(&name), down), (up_name(&name), up)] {
                self.parameters.push(Parameter {
                    name: tensor_name,
                    group: ParamGroup::Weight,
                    value,
                    frozen: false,
                    block: block.clone(),
                });
            }
        }
        for parameter in &mut self.parameters[..model_tensors] {
            parameter.frozen = true;
        }
        self.adapter = Some(Adapter {
            spec: spec.clone(),
            scale: planned.scale,
            layers,
        });
        self.renew_fingerprint();
        if let Err(error) = self.check_checkpoint_size() {
            self.parameters.truncate(model_tensors);
            for (parameter, frozen) in self.parameters.iter_mut().zip(frozen_before) {
                parameter.frozen = frozen;
            }
            self.adapter = None;
            self.fingerprint = fingerprint_before;
            return Err(error);
        }
        Ok(())
    }

    /// The trainable tensors of the model with the adapter merged in, computed on the
    /// device of the session exactly as a step computes them.
    pub(super) fn merged(&self) -> Result<WeightMap, EngineError> {
        let adapter = self.adapter.as_ref().ok_or_else(|| {
            AdapterError::NoAdapter {
                action: "merging an adapter",
            }
            .refused()
        })?;
        let failed = |error: OpsError| EngineError::Backend {
            reason: error.to_string(),
        };
        let mut ops = BurnOps::new(self.ops.device().clone(), 0, self.ops.budget());
        ops.control().set_recording(false);
        let handles: Vec<TensorHandle> = self
            .parameters
            .iter()
            .map(|parameter| ops.adopt(parameter.value.clone()))
            .collect();
        let used =
            effective(&mut ops, Some(adapter), &handles, self.model_tensors()).map_err(failed)?;
        let mut merged = WeightMap::new();
        for (parameter, handle) in self.parameters.iter().zip(used) {
            let values = ops.read(handle).map_err(failed)?;
            merged
                .insert_f32(&parameter.name, &parameter.value.shape, &values)
                .map_err(|reason| EngineError::Backend { reason })?;
        }
        Ok(merged)
    }

    /// The identity of the model under an adapter: the name, shape and checksum of the
    /// numbers of every trainable tensor of the model, read from the device.
    pub(super) fn base_identity(&self) -> Result<String, CheckpointError> {
        identity_of(&self.parameters[..self.model_tensors()], self.ops.budget()).map_err(|error| {
            CheckpointError::Encode {
                reason: error.to_string(),
            }
        })
    }
}

/// The adapted matrices as a sentence: names and shapes.
fn described(matrix: &AdaptedMatrix) -> String {
    format!("\"{}\" of shape {:?}", matrix.tensor, matrix.shape)
}

/// What differs between the matrices a file adapts and those its adapter chooses in a
/// model, as the rest of a sentence.
fn difference(in_file: &[AdaptedMatrix], here: &[AdaptedMatrix]) -> String {
    match in_file.iter().zip(here).find(|(file, model)| file != model) {
        Some((file, model)) => format!(
            "it adapts {}, where in this model its adapter chooses {}",
            described(file),
            described(model)
        ),
        None => format!(
            "it adapts {} matrices, in this model its adapter chooses {}",
            in_file.len(),
            here.len()
        ),
    }
}

/// The targets of an adapter as a sentence.
fn described_targets(spec: &LoraSpec) -> String {
    let targets: Vec<String> = spec
        .targets
        .iter()
        .map(|target| match &target.block {
            Some(block) => format!("\"{}\" of the block {block}", target.tensor),
            None => format!("\"{}\"", target.tensor),
        })
        .collect();
    targets.join(", ")
}

/// What differs between the adapter of a file and the adapter the recipe asks for, as the
/// rest of a sentence, or nothing if they are the same: the same rank, the same alpha and
/// the same targets, in any order.
fn spec_difference(in_file: &LoraSpec, expected: &LoraSpec) -> Option<String> {
    if in_file.rank != expected.rank {
        return Some(format!(
            "the file holds an adapter of rank {}, the recipe asks for rank {}",
            in_file.rank, expected.rank
        ));
    }
    if in_file.alpha.to_bits() != expected.alpha.to_bits() {
        return Some(format!(
            "the file holds an adapter with alpha {}, the recipe asks for alpha {}",
            in_file.alpha, expected.alpha
        ));
    }
    let targets = |spec: &LoraSpec| -> BTreeSet<(String, Option<String>)> {
        spec.targets
            .iter()
            .map(|target| {
                let block = target.block.as_ref().map(ToString::to_string);
                (target.tensor.clone(), block)
            })
            .collect()
    };
    if targets(in_file) != targets(expected) {
        return Some(format!(
            "the file holds an adapter with the targets {}, the recipe asks for the targets {}",
            described_targets(in_file),
            described_targets(expected)
        ));
    }
    None
}

impl BurnSession {
    /// Requires a checkpoint to hold exactly the numbers of the model under the adapter, if
    /// the session has one: with an adapter attached, the model under it stays as it is,
    /// and a checkpoint is no way around that. A tensor the checkpoint lacks or holds in
    /// another shape or type is left to the checks of the tensors.
    pub(super) fn check_model_under_adapter(
        &self,
        checkpoint: &Checkpoint,
    ) -> Result<(), CheckpointError> {
        if self.adapter.is_none() {
            return Ok(());
        }
        for parameter in &self.parameters[..self.model_tensors()] {
            let Some(saved) = checkpoint.parameters.get(&parameter.name) else {
                continue;
            };
            let SavedValues::F32(numbers) = &saved.values else {
                continue;
            };
            if saved.shape != parameter.value.shape {
                continue;
            }
            let current = guarded("load", || {
                transfer::read_f32("load", &parameter.value, self.ops.budget())
            })
            .map_err(|error| CheckpointError::TensorUnusable {
                tensor: parameter.name.clone(),
                reason: error.to_string(),
            })?;
            let same = numbers.len() == current.len()
                && numbers
                    .iter()
                    .zip(&current)
                    .all(|(saved, now)| saved.to_bits() == now.to_bits());
            if !same {
                return Err(CheckpointError::ModelUnderAdapter {
                    tensor: parameter.name.clone(),
                });
            }
        }
        Ok(())
    }

    /// Refuses what cannot take an adapter: a session that has taken a step, or one that
    /// has an adapter.
    fn ready_for_adapter(&self) -> Result<(), EngineError> {
        if self.steps_done > 0 {
            let started = ParameterError::Started {
                action: "attaching an adapter",
                steps_done: self.steps_done,
            };
            return Err(started.refused());
        }
        if self.adapter.is_some() {
            return Err(AdapterError::AlreadyAdapted.refused());
        }
        Ok(())
    }

    /// Writes the adapter file of the session to `path`.
    pub(super) fn save_adapter_file(&self, path: &Path) -> Result<Written, EngineError> {
        let adapter = self.adapter.as_ref().ok_or_else(|| {
            AdapterError::NoAdapter {
                action: "saving an adapter",
            }
            .refused()
        })?;
        let at = |error: CheckpointError| error.at(path);
        let budget = self.ops.budget();
        let mut tensors = BTreeMap::new();
        let mut adapted = Vec::with_capacity(adapter.layers.len());
        for layer in &adapter.layers {
            let base = &self.parameters[layer.base];
            adapted.push(AdaptedMatrix {
                tensor: base.name.clone(),
                shape: base.value.shape.clone(),
            });
            for position in [layer.down, layer.up] {
                let parameter = &self.parameters[position];
                let tensor = saved(&parameter.value, budget).map_err(|error| {
                    at(CheckpointError::Encode {
                        reason: error.to_string(),
                    })
                })?;
                if let SavedValues::F32(values) = &tensor.values
                    && values.iter().any(|value| !value.is_finite())
                {
                    return Err(at(CheckpointError::NotFinite {
                        tensor: parameter.name.clone(),
                    }));
                }
                tensors.insert(parameter.name.clone(), tensor);
            }
        }
        let contents = AdapterFile {
            spec: adapter.spec.clone(),
            adapted,
            graph: self.model_identity.clone(),
            base: self.base_identity().map_err(at)?,
            tensors,
        };
        let bytes = file::encode(&contents).map_err(at)?;
        let size = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
        if size > self.max_checkpoint_bytes {
            return Err(at(CheckpointError::TooLarge {
                bytes: size,
                limit: self.max_checkpoint_bytes,
            }));
        }
        publish::publish(path, &bytes).map_err(at)
    }

    /// Attaches the adapter of a checked adapter file, with its numbers, if it is the
    /// adapter `expected` the recipe asks for and belongs to exactly this model: the same
    /// graph and the same numbers. Nothing of the session changes if it is refused.
    pub(super) fn load_adapter_file(
        &mut self,
        adapter: VerifiedFile,
        expected: &LoraSpec,
    ) -> Result<(), EngineError> {
        let path = adapter.path().to_owned();
        let at = |error: CheckpointError| error.at(&path);
        // Refused before a byte is read.
        self.ready_for_adapter()?;
        let bytes = self.read_checkpoint(adapter).map_err(at)?;
        let limits = self.header_limits();
        let contents = file::decode(&bytes, &limits).map_err(|error| match error {
            Unreadable::File(error) => at(error),
            Unreadable::Unbound(error) => error.at(&path),
        })?;
        drop(bytes);
        if let Some(reason) = spec_difference(&contents.spec, expected) {
            return Err(AdapterError::OtherSpec { reason }.at(&path));
        }
        let planned = self.plan_adapter(expected)?;
        let here: Vec<AdaptedMatrix> = planned
            .bases
            .iter()
            .map(|&base| AdaptedMatrix {
                tensor: self.parameters[base].name.clone(),
                shape: self.parameters[base].value.shape.clone(),
            })
            .collect();
        if here != contents.adapted {
            let reason = difference(&contents.adapted, &here);
            return Err(AdapterError::OtherBase { reason }.at(&path));
        }
        if contents.graph != self.model_identity {
            let earlier = self
                .earlier_model_identities
                .iter()
                .find(|(_, model)| *model == contents.graph);
            let reason = match earlier {
                Some((found, _)) => format!(
                    "it was trained on this model by an earlier version of the built-in blocks \
                     (revision {found}; this version computes revision {}), which computed \
                     differently",
                    crate::fingerprint::STANDARD_BLOCKS_REVISION
                ),
                None => "it was trained on a model with another graph: other blocks, other \
                         connections, other settings or another name, though perhaps with the \
                         same numbers"
                    .to_owned(),
            };
            return Err(AdapterError::OtherBase { reason }.at(&path));
        }
        if self.base_identity().map_err(at)? != contents.base {
            let reason = "the numbers of the model under the adapter are not those it was \
                          trained on"
                .to_owned();
            return Err(AdapterError::OtherBase { reason }.at(&path));
        }
        let count = here.len().saturating_mul(2);
        if contents.tensors.len() != count {
            return Err(at(CheckpointError::TensorCount {
                found: contents.tensors.len(),
                expected: count,
            }));
        }
        let rank = usize::try_from(contents.spec.rank).unwrap_or(usize::MAX);
        let budget = self.ops.budget();
        let device = self.ops.device().clone();
        let mut tensors = Vec::with_capacity(here.len());
        for matrix in &here {
            let (rows, columns) = (matrix.shape[0], matrix.shape[1]);
            let mut pair = Vec::with_capacity(2);
            for (name, shape) in [
                (down_name(&matrix.tensor), vec![rows, rank]),
                (up_name(&matrix.tensor), vec![rank, columns]),
            ] {
                let tensor = || name.clone();
                let saved = contents
                    .tensors
                    .get(&name)
                    .ok_or_else(|| at(CheckpointError::MissingTensor { tensor: tensor() }))?;
                let SavedValues::F32(values) = &saved.values else {
                    return Err(at(CheckpointError::TensorType { tensor: tensor() }));
                };
                if saved.shape != shape {
                    return Err(at(CheckpointError::TensorShape {
                        tensor: tensor(),
                        found: saved.shape.clone(),
                        expected: shape,
                    }));
                }
                if values.iter().any(|value| !value.is_finite()) {
                    return Err(at(CheckpointError::NotFinite { tensor: tensor() }));
                }
                let unusable = |reason: String| {
                    at(CheckpointError::TensorUnusable {
                        tensor: tensor(),
                        reason,
                    })
                };
                budget
                    .check("load", &shape, DType::F32)
                    .map_err(|error| unusable(error.to_string()))?;
                let value = guarded("load", || transfer::float_tensor(&device, &shape, values))
                    .map_err(|error| unusable(error.to_string()))?;
                pair.push(value);
            }
            let up = pair.pop();
            let down = pair.pop();
            if let (Some(down), Some(up)) = (down, up) {
                tensors.push((down, up));
            }
        }
        // The adapter as the recipe states it: the same as in the file, its targets perhaps
        // in another order. So the run is the same as one that attached it anew.
        self.install(expected, planned, tensors)
    }
}
