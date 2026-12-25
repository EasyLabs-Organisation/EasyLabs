//! What a checkpoint may hold besides the trainable tensors: the state each block of the
//! session keeps and the streams of random numbers it draws from.
//!
//! Of its own blocks the engine knows this exactly, and a checkpoint is held to it before
//! anything of it reaches the device: nothing missing, nothing foreign, every tensor of
//! the right type and shape. Of a block it does not know, the engine only knows the name
//! under which the block keeps state and draws random numbers; what lies under that name
//! is taken over as it is.

use super::{LOSS, OPTIMIZER, Parameter, SCHEDULE};
use crate::{
    blocks,
    checkpoint::{Checkpoint, SavedTensor, SavedValues},
    error::CheckpointError,
    model::node_scope,
};
use easylabs_api::{CompileRequest, Registry};
use easylabs_ir::{BlockId, DType, ParamValue};
use std::collections::BTreeMap;

/// What a block keeps between steps.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Keeps {
    /// A standard block that keeps nothing and draws no random numbers.
    Nothing,
    /// `std.sgd` with momentum: from the first step on, `velocity/<name>` for every
    /// trainable tensor.
    Velocity,
    /// `std.adamw`: from the first step on, `mean/<name>` and `square/<name>` for every
    /// trainable tensor; a running mean of squares is never negative.
    Moments,
    /// A block the engine does not know.
    Unknown,
}

impl Keeps {
    /// The keys kept per trainable tensor once a step is done, each with whether its
    /// values are never negative.
    fn per_tensor(self) -> &'static [(&'static str, bool)] {
        match self {
            Self::Velocity => &[("velocity", false)],
            Self::Moments => &[("mean", false), ("square", true)],
            Self::Nothing | Self::Unknown => &[],
        }
    }
}

/// What every block of a session keeps, by the name it computes under.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct StateRules {
    scopes: BTreeMap<String, Keeps>,
}

impl StateRules {
    /// The rules for the blocks a request uses: every node of the graph and the three
    /// blocks of the recipe.
    pub fn new(request: &CompileRequest<'_>) -> Self {
        let registry = request.registry;
        let mut scopes: BTreeMap<String, Keeps> = request
            .graph
            .nodes
            .iter()
            .map(|node| {
                let keeps = keeps(registry, &node.block, &node.params);
                (node_scope(&node.id), keeps)
            })
            .collect();
        let recipe = [
            (LOSS, request.loss),
            (OPTIMIZER, request.optimizer),
            (SCHEDULE, request.schedule),
        ];
        for (scope, used) in recipe {
            scopes.insert(scope.to_owned(), keeps(registry, &used.id, &used.params));
        }
        Self { scopes }
    }

    /// Requires the kept state and the generators of `checkpoint` to be what the blocks of
    /// the session keep after its number of steps, for the trainable tensors `parameters`.
    pub fn check(
        &self,
        checkpoint: &Checkpoint,
        parameters: &[&Parameter],
    ) -> Result<(), CheckpointError> {
        let steps_done = checkpoint.steps_done;
        let unknown = |block: &str| self.scopes.get(block) == Some(&Keeps::Unknown);
        if let Some(block) = checkpoint.generators.keys().find(|block| !unknown(block)) {
            return Err(CheckpointError::ForeignGenerator {
                block: block.clone(),
            });
        }
        let mut expected: BTreeMap<(String, String), (&Parameter, bool)> = BTreeMap::new();
        if steps_done > 0 {
            for (scope, keeps) in &self.scopes {
                for (prefix, never_negative) in keeps.per_tensor() {
                    for parameter in parameters {
                        let key = format!("{prefix}/{}", parameter.name);
                        expected.insert((scope.clone(), key), (*parameter, *never_negative));
                    }
                }
            }
        }
        if let Some((block, key)) = expected
            .keys()
            .find(|place| !checkpoint.states.contains_key(*place))
        {
            return Err(CheckpointError::MissingState {
                block: block.clone(),
                key: key.clone(),
                steps_done,
            });
        }
        for (place, saved) in &checkpoint.states {
            let (block, key) = place;
            match expected.get(place) {
                Some((parameter, never_negative)) => {
                    check_values(block, key, saved, parameter, *never_negative)?;
                }
                None if unknown(block) => {}
                None => {
                    return Err(CheckpointError::ForeignState {
                        block: block.clone(),
                        key: key.clone(),
                        steps_done,
                    });
                }
            }
        }
        Ok(())
    }
}

/// What the block `id` with the parameters `params` keeps, as far as the engine knows.
fn keeps(registry: &Registry, id: &BlockId, params: &BTreeMap<String, ParamValue>) -> Keeps {
    let Some(block) = registry.get(id) else {
        return Keeps::Unknown;
    };
    if !blocks::is_standard(&block.spec) {
        return Keeps::Unknown;
    }
    match id.as_str() {
        "std.adamw" => Keeps::Moments,
        "std.sgd" => {
            let momentum = block
                .spec
                .resolve_params(params)
                .ok()
                .and_then(|params| params.float("momentum").ok());
            // The optimizer keeps a velocity exactly when its momentum, as it computes with
            // it, is not zero.
            match momentum.map(|momentum| momentum as f32 == 0.0) {
                Some(true) => Keeps::Nothing,
                Some(false) => Keeps::Velocity,
                None => Keeps::Unknown,
            }
        }
        _ => Keeps::Nothing,
    }
}

/// Requires a tensor an optimizer keeps per trainable tensor to hold `f32` values in the
/// shape of `parameter`, none of them negative if `never_negative`.
fn check_values(
    block: &str,
    key: &str,
    saved: &SavedTensor,
    parameter: &Parameter,
    never_negative: bool,
) -> Result<(), CheckpointError> {
    let wrong = |reason: String| CheckpointError::WrongState {
        block: block.to_owned(),
        key: key.to_owned(),
        reason,
    };
    let values = match &saved.values {
        SavedValues::F32(values) => values,
        SavedValues::I64(_) => {
            return Err(wrong(format!(
                "{} values, {} is needed",
                DType::I64,
                DType::F32
            )));
        }
        SavedValues::Bool(_) => {
            return Err(wrong(format!(
                "{} values, {} is needed",
                DType::Bool,
                DType::F32
            )));
        }
    };
    if saved.shape != parameter.value.shape {
        return Err(wrong(format!(
            "the shape {:?}, the trainable tensor \"{}\" has {:?}",
            saved.shape, parameter.name, parameter.value.shape
        )));
    }
    if never_negative && values.iter().any(|value| *value < 0.0) {
        return Err(wrong("a negative running mean of squares".to_owned()));
    }
    Ok(())
}
