//! A session and its checkpoint: reading everything a checkpoint holds from the device,
//! and building, from a checkpoint, what a session continues with.

use super::{BurnSession, OPTIMIZER, Parameter};
use crate::{
    checkpoint::{self, Checkpoint, Described, SavedTensor, SavedValues, state_name},
    error::CheckpointError,
    fingerprint::STANDARD_BLOCKS_REVISION,
    ops::{Kept, guarded, transfer},
    tensor::{Budget, Stored, Value, padded},
};
use burn::tensor::{Device, Tensor, TensorData};
use easylabs_api::{EngineError, Generator, OpsError, element_count};
use easylabs_ir::DType;
use std::collections::BTreeMap;

impl BurnSession {
    /// Everything a checkpoint holds, read from the device.
    pub(super) fn snapshot(&self) -> Result<Checkpoint, OpsError> {
        let budget = self.ops.budget();
        let mut parameters = BTreeMap::new();
        for parameter in &self.parameters {
            parameters.insert(parameter.name.clone(), saved(&parameter.value, budget)?);
        }
        let kept = self.ops.kept();
        let mut states = BTreeMap::new();
        for (place, tensor) in &kept.states {
            states.insert(place.clone(), saved(tensor, budget)?);
        }
        Ok(Checkpoint {
            fingerprint: self.fingerprint.clone(),
            total_steps: self.recipe.total_steps,
            steps_done: self.steps_done,
            parameters,
            states,
            generators: kept
                .generators
                .iter()
                .map(|(block, generator)| (block.clone(), generator.state()))
                .collect(),
        })
    }

    /// Requires that a checkpoint of the session as it is now could be written and loaded
    /// again: the whole file, header included, must not take more bytes than a session
    /// reads. The size is computed from the names, types and shapes of the tensors, without
    /// their values. The header is counted as it is at the end of the run, with every
    /// stream of random numbers at the largest position it can have, so no later
    /// checkpoint of the same tensors is larger.
    pub(crate) fn check_checkpoint_size(&self) -> Result<(), EngineError> {
        let kept = self.ops.kept();
        let header = Checkpoint {
            fingerprint: self.fingerprint.clone(),
            total_steps: self.recipe.total_steps,
            steps_done: self.recipe.total_steps,
            generators: kept
                .generators
                .keys()
                .map(|block| (block.clone(), u64::MAX))
                .collect(),
            ..Checkpoint::default()
        };
        let parameters = self.parameters.iter().map(|parameter| {
            let value = &parameter.value;
            (parameter.name.clone(), value.dtype(), value.shape.clone())
        });
        let states = kept.states.iter().map(|((block, key), tensor)| {
            (state_name(block, key), tensor.dtype(), tensor.shape.clone())
        });
        let limits = self.header_limits();
        let bytes = checkpoint::encoded_size(&header, parameters.chain(states), &limits)
            .map_err(|error| error.before_saving())?;
        if bytes > self.max_checkpoint_bytes {
            let too_large = CheckpointError::TooLarge {
                bytes,
                limit: self.max_checkpoint_bytes,
            };
            return Err(too_large.before_saving());
        }
        Ok(())
    }

    /// Builds, from a checkpoint, what the session would hold after loading it. Nothing of
    /// the session changes.
    pub(super) fn restored(
        &self,
        checkpoint: &Checkpoint,
    ) -> Result<(Vec<Stored>, Kept), CheckpointError> {
        self.check_identity(checkpoint)?;
        let trainable: Vec<&Parameter> = self
            .parameters
            .iter()
            .filter(|parameter| !parameter.frozen)
            .collect();
        self.rules.check(checkpoint, &trainable)?;
        self.check_model_under_adapter(checkpoint)?;
        self.restored_tensors(checkpoint)
    }

    /// Requires what the header of `checkpoint` states to fit the session: the request
    /// it belongs to, the length of the run and the steps done. Its tensors are not looked
    /// at, so this can be asked before they are decoded.
    pub(super) fn check_identity(&self, checkpoint: &Checkpoint) -> Result<(), CheckpointError> {
        let revision = if checkpoint.fingerprint == self.fingerprint {
            Some(STANDARD_BLOCKS_REVISION)
        } else {
            // The same request and model with an earlier revision of the standard blocks.
            self.earlier_fingerprints
                .iter()
                .zip(&self.earlier_model_identities)
                .find(|((_, request), (_, model))| {
                    self.identity_of(request, model) == checkpoint.fingerprint
                })
                .map(|(&(revision, _), _)| revision)
        };
        checkpoint.check_stated(revision, self.recipe.total_steps)
    }

    /// Requires the tensors a checkpoint file describes, before any of their values is
    /// decoded, to be those of the model, with its element type and shape, and every
    /// tensor, kept state included, to fit the limit of a single tensor. The values are
    /// judged once they are decoded.
    pub(super) fn check_described(
        &self,
        described: &[Described<'_>],
    ) -> Result<(), CheckpointError> {
        let budget = self.ops.budget();
        let mut parameters = BTreeMap::new();
        for tensor in described {
            match tensor.state {
                Some((block, key)) => {
                    budget
                        .check("load", tensor.shape, tensor.dtype)
                        .map_err(|error| CheckpointError::StateUnusable {
                            block: block.to_owned(),
                            key: key.to_owned(),
                            reason: error.to_string(),
                        })?;
                }
                None => {
                    parameters.insert(tensor.name, tensor);
                }
            }
        }
        if parameters.len() != self.parameters.len() {
            return Err(CheckpointError::TensorCount {
                found: parameters.len(),
                expected: self.parameters.len(),
            });
        }
        for parameter in &self.parameters {
            let tensor = || parameter.name.clone();
            let found = parameters
                .get(parameter.name.as_str())
                .ok_or_else(|| CheckpointError::MissingTensor { tensor: tensor() })?;
            if found.dtype != DType::F32 {
                return Err(CheckpointError::TensorType { tensor: tensor() });
            }
            if found.shape != parameter.value.shape.as_slice() {
                return Err(CheckpointError::TensorShape {
                    tensor: tensor(),
                    found: found.shape.to_vec(),
                    expected: parameter.value.shape.clone(),
                });
            }
            budget
                .check("load", found.shape, DType::F32)
                .map_err(|error| CheckpointError::TensorUnusable {
                    tensor: tensor(),
                    reason: error.to_string(),
                })?;
        }
        Ok(())
    }

    /// The tensors of a checkpoint whose identity and kept state were checked, on the
    /// device of the session.
    fn restored_tensors(
        &self,
        checkpoint: &Checkpoint,
    ) -> Result<(Vec<Stored>, Kept), CheckpointError> {
        if checkpoint.parameters.len() != self.parameters.len() {
            return Err(CheckpointError::TensorCount {
                found: checkpoint.parameters.len(),
                expected: self.parameters.len(),
            });
        }
        checkpoint.check_finite(OPTIMIZER)?;
        // Every tensor has to fit the limit of a single tensor before any is made: a state
        // an optimizer from outside the standard blocks keeps can have any shape.
        let budget = self.ops.budget();
        for ((block, key), saved) in &checkpoint.states {
            budget
                .check("load", &saved.shape, saved_dtype(&saved.values))
                .map_err(|error| CheckpointError::StateUnusable {
                    block: block.clone(),
                    key: key.clone(),
                    reason: error.to_string(),
                })?;
        }
        let device = self.ops.device();
        let mut values = Vec::with_capacity(self.parameters.len());
        for parameter in &self.parameters {
            let tensor = || parameter.name.clone();
            let saved = checkpoint
                .parameters
                .get(&parameter.name)
                .ok_or_else(|| CheckpointError::MissingTensor { tensor: tensor() })?;
            let SavedValues::F32(numbers) = &saved.values else {
                return Err(CheckpointError::TensorType { tensor: tensor() });
            };
            if saved.shape != parameter.value.shape {
                return Err(CheckpointError::TensorShape {
                    tensor: tensor(),
                    found: saved.shape.clone(),
                    expected: parameter.value.shape.clone(),
                });
            }
            budget
                .check("load", &saved.shape, DType::F32)
                .map_err(|error| CheckpointError::TensorUnusable {
                    tensor: tensor(),
                    reason: error.to_string(),
                })?;
            let upload = || transfer::float_tensor(device, &saved.shape, numbers);
            let value =
                guarded("load", upload).map_err(|error| CheckpointError::TensorUnusable {
                    tensor: tensor(),
                    reason: error.to_string(),
                })?;
            values.push(value);
        }
        let mut kept = Kept::default();
        for ((block, key), saved) in &checkpoint.states {
            let tensor = guarded("load", || restore(device, saved)).map_err(|error| {
                CheckpointError::StateUnusable {
                    block: block.clone(),
                    key: key.clone(),
                    reason: error.to_string(),
                }
            })?;
            kept.states.insert((block.clone(), key.clone()), tensor);
        }
        kept.generators = checkpoint
            .generators
            .iter()
            .map(|(block, state)| (block.clone(), Generator::from_state(*state)))
            .collect();
        Ok((values, kept))
    }
}

/// A tensor of the device as a checkpoint holds it.
pub(super) fn saved(tensor: &Stored, budget: Budget) -> Result<SavedTensor, OpsError> {
    const OPERATION: &str = "save";
    let values = guarded(OPERATION, || read_values(OPERATION, tensor, budget))?;
    Ok(SavedTensor {
        shape: tensor.shape.clone(),
        values,
    })
}

/// The values of a tensor of the device, read to the host, each in the width of its own
/// type: no copy is wider than the tensor, which kept to `budget`.
fn read_values(
    operation: &'static str,
    tensor: &Stored,
    budget: Budget,
) -> Result<SavedValues, OpsError> {
    Ok(match &tensor.value {
        Value::Float(_) => SavedValues::F32(transfer::read_f32(operation, tensor, budget)?),
        Value::Int(_) => SavedValues::I64(transfer::read_i64(operation, tensor, budget)?),
        Value::Bool(_) => SavedValues::Bool(transfer::read_bool(operation, tensor)?),
    })
}

/// The type of the values of a tensor of a checkpoint.
fn saved_dtype(values: &SavedValues) -> DType {
    match values {
        SavedValues::F32(_) => DType::F32,
        SavedValues::I64(_) => DType::I64,
        SavedValues::Bool(_) => DType::Bool,
    }
}

/// A tensor of a checkpoint, back on the device.
fn restore(device: &Device, saved: &SavedTensor) -> Result<Stored, OpsError> {
    match &saved.values {
        SavedValues::F32(values) => transfer::float_tensor(device, &saved.shape, values),
        SavedValues::I64(values) => transfer::int_tensor(device, &saved.shape, values),
        SavedValues::Bool(values) => {
            let kept = padded("load", &saved.shape)?;
            if element_count(&saved.shape) != Some(values.len()) {
                return Err(OpsError::Shape {
                    operation: "load",
                    reason: format!(
                        "the shape {:?} does not hold {} values",
                        saved.shape,
                        values.len()
                    ),
                });
            }
            let data = TensorData::new(values.clone(), kept);
            Ok(Stored::bool(
                saved.shape.clone(),
                Tensor::from_data(data, device),
            ))
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::{BurnEngine, checkpoint, fingerprint::request_identity, standard_registry};
    use easylabs_api::{CompileRequest, Engine, EngineError, PortTypes, Session};
    use easylabs_ir::{
        BlockUse, DType, DeviceChoice, Dim, Graph, Hardware, ParamValue, SafetyProfile, TensorType,
        fingerprint, verify_file,
    };
    use std::{fs, path::PathBuf};

    /// A use of the block `id` with the parameters `params`.
    fn block_use(id: &str, params: &[(&str, ParamValue)]) -> BlockUse {
        BlockUse {
            id: id.into(),
            params: params
                .iter()
                .map(|(name, value)| ((*name).to_owned(), value.clone()))
                .collect(),
        }
    }

    /// The error with which a fresh session of the reference graph without attention
    /// refuses a checkpoint of itself whose header carries the identity `identity` instead
    /// of its own; `frozen` names the tensors frozen in both. The identity of the request
    /// with every revision of the standard blocks is handed to `identity`.
    fn refusal(
        file: &str,
        frozen: &[String],
        identity: impl FnOnce(&[(u32, String)], &str) -> String,
    ) -> EngineError {
        let graph = Graph::from_json(include_bytes!("../../tests/data/mlp.json")).unwrap();
        let registry = standard_registry().unwrap();
        let limits = SafetyProfile::Standard.limits(&Hardware { memory_mib: 16_384 });
        let token = TensorType {
            dtype: DType::I64,
            shape: vec![
                Dim::Symbol("batch".to_owned()),
                Dim::Symbol("seq".to_owned()),
            ],
        };
        let batch = PortTypes::from([
            ("ids".to_owned(), token.clone()),
            (easylabs_api::TARGET.to_owned(), token),
        ]);
        let (loss, optimizer) = (
            block_use("std.cross_entropy", &[]),
            block_use("std.sgd", &[]),
        );
        let schedule = block_use("std.constant", &[("lr", ParamValue::Float(0.5))]);
        let request = CompileRequest {
            graph: &graph,
            registry: &registry,
            limits: &limits,
            batch: &batch,
            loss: &loss,
            optimizer: &optimizer,
            schedule: &schedule,
            total_steps: 5,
            device: DeviceChoice::Cpu,
            seed: 3,
        };
        let session = || -> Box<dyn Session> {
            let mut session = BurnEngine::new().compile(&request).unwrap();
            session.freeze(frozen).unwrap();
            session
        };
        let path: PathBuf = std::env::temp_dir().join(format!(
            "easylabs-engine-revision-{}-{file}.safetensors",
            std::process::id()
        ));
        session().save(&path).unwrap();
        let mut written = checkpoint::decode(&fs::read(&path).unwrap()).unwrap();
        let known = request_identity(&request).unwrap();
        let mut revisions = known.earlier.clone();
        revisions.push((super::STANDARD_BLOCKS_REVISION, known.current));
        written.fingerprint = identity(&revisions, &written.fingerprint);
        let bytes = checkpoint::encode(&written).unwrap();
        fs::write(&path, &bytes).unwrap();
        let checked = verify_file(&path, &fingerprint(&bytes), None, u64::MAX).unwrap();
        let error = session().load(checked).unwrap_err();
        fs::remove_file(&path).unwrap();
        error
    }

    #[test]
    fn a_checkpoint_of_an_earlier_revision_of_the_standard_blocks_is_refused_as_such() {
        assert_eq!(super::STANDARD_BLOCKS_REVISION, 4);
        for frozen in [Vec::new(), vec!["l1/weight".to_owned()]] {
            let file = if frozen.is_empty() { "free" } else { "frozen" };
            // The identity of the same request and the same frozen tensors, as revision 3
            // computed it.
            let error = refusal(file, &frozen, |revisions, own| {
                let (three, four) = (&revisions[2], &revisions[3]);
                assert_eq!((three.0, four.0), (3, 4));
                if frozen.is_empty() {
                    assert_eq!(own, four.1);
                    three.1.clone()
                } else {
                    assert_ne!(own, four.1);
                    let frozen: std::collections::BTreeSet<&str> =
                        frozen.iter().map(String::as_str).collect();
                    easylabs_ir::fingerprint_json(
                        &serde_json::json!({ "request": three.1, "frozen": frozen }),
                    )
                }
            });
            assert_eq!(error.code(), "EL-API-405", "{error}");
            let message = error.to_string();
            assert!(
                message.ends_with(
                    "was written for this model and recipe, but by an earlier version of the \
                     built-in blocks (revision 3; this version computes revision 4), which \
                     computed differently; continue it with the version that wrote it, or \
                     start the run anew (EL-ENGINE-029)"
                ),
                "{message}"
            );
        }
        // Any other identity is another request, as before.
        let error = refusal("other", &[], |_, own| format!("{own}0"));
        assert!(error.to_string().ends_with("(EL-ENGINE-013)"), "{error}");
        // Revisions 1 and 2 are known as well.
        for revision in [1, 2] {
            let error = refusal(&format!("r{revision}"), &[], |revisions, _| {
                revisions[revision - 1].1.clone()
            });
            assert!(
                error.to_string().contains(&format!(
                    "(revision {revision}; this version computes revision 4)"
                )),
                "{error}"
            );
        }
    }
}
