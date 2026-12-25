//! Runs that train a low-rank adapter (LoRA) on a model that stays as it is.
//!
//! The adapter lies on exactly the numbers it was made for, so the model comes first: the
//! weights the recipe starts from in a new run, the ones a checkpoint of the run holds next
//! to the adapter everywhere else. Such a checkpoint holds the model bit for bit as the run
//! started with it, and its checksum is the one the log recorded; what the run started from
//! is not needed once more, and may be gone.

use crate::{
    checkpoint::{self, ADAPTER_PREFIX, Recorded, STATE_PREFIX},
    failure::engine_call,
};
use easylabs_api::{GraphPlan, Session, WeightSource, parameter_name};
use easylabs_core::{Failure, protocol::AdapterMatrix};
use easylabs_ir::{BlockId, Graph, LoraSpec, NodeId, Recipe};
use std::collections::BTreeMap;

/// The name of the file of a trained adapter in the staging folder.
pub(crate) const ADAPTER_FILE: &str = "adapter.safetensors";

/// Attaches the new adapter of `recipe` to `session`, which holds the weights the recipe
/// starts from; does nothing for a recipe without one.
pub(crate) fn attach(session: &mut dyn Session, recipe: &Recipe) -> Result<(), Failure> {
    match &recipe.adapter {
        Some(adapter) => engine_call("attaching the adapter", || session.adapt(adapter)),
        None => Ok(()),
    }
}

/// Prepares `session` to load `checkpoint` of a run of `recipe` as a whole: with an adapter,
/// the session takes the model under it from the checkpoint and gets the adapter attached.
pub(crate) fn before_loading(
    session: &mut dyn Session,
    recipe: &Recipe,
    checkpoint: &Recorded<'_>,
) -> Result<(), Failure> {
    if recipe.adapter.is_none() {
        return Ok(());
    }
    let mut model = checkpoint::tensors(checkpoint.open()?, checkpoint.limits, is_model)?;
    let plan = checkpoint::same_names(&model.names());
    engine_call("loading the model under the adapter", || {
        session.load_weights(&mut model, &plan)
    })?;
    attach(session, recipe)
}

/// Attaches `adapter` to `session`, which holds the model of `checkpoint`, with the numbers
/// the checkpoint holds for it.
pub(crate) fn attach_trained(
    session: &mut dyn Session,
    adapter: &LoraSpec,
    checkpoint: &Recorded<'_>,
) -> Result<(), Failure> {
    let mut numbers = checkpoint::tensors(checkpoint.open()?, checkpoint.limits, |name| {
        name.starts_with(ADAPTER_PREFIX)
    })?;
    engine_call("loading the adapter", || {
        session.adapt_with(adapter, &mut numbers)
    })
}

/// Whether the tensor `name` of a checkpoint belongs to the model itself: neither to an
/// adapter on it nor to what a block keeps between steps.
pub(crate) fn is_model(name: &str) -> bool {
    !name.starts_with(STATE_PREFIX) && !name.starts_with(ADAPTER_PREFIX)
}

/// The matrices of the model `plan` of `graph` that `adapter` is added to, in the order of
/// the model. Whether the adapter fits them is for the engine to say.
pub(crate) fn matrices(plan: &GraphPlan, graph: &Graph, adapter: &LoraSpec) -> Vec<AdapterMatrix> {
    let blocks: BTreeMap<&NodeId, &BlockId> = graph
        .nodes
        .iter()
        .map(|node| (&node.id, &node.block))
        .collect();
    let length = |axis: usize| u64::try_from(axis).unwrap_or(u64::MAX);
    let mut chosen = Vec::new();
    for node in &plan.nodes {
        let Some(block) = blocks.get(&node.id) else {
            continue;
        };
        for declared in &node.params {
            let parameter = parameter_name(&node.id, &declared.name);
            let adapted = adapter
                .targets
                .iter()
                .any(|target| target.chooses(&parameter, block));
            if let [rows, cols] = declared.shape.as_slice()
                && adapted
            {
                chosen.push(AdapterMatrix {
                    parameter,
                    rows: length(*rows),
                    cols: length(*cols),
                });
            }
        }
    }
    chosen
}
