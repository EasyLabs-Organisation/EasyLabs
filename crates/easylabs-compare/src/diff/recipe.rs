//! The difference between two recipes.

use super::values::{IdChange, ParamChange, SettingChange, diff_params, setting};
use easylabs_ir::{
    BlockUse, DeviceChoice, LoraSpec, LoraTarget, PreferenceSpec, Recipe, StartWeights,
};
use serde::{Deserialize, Serialize};

/// What a block of a recipe is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BlockRole {
    /// The loss.
    Loss,
    /// The optimizer.
    Optimizer,
    /// The learning rate schedule.
    Schedule,
}

/// How one of the three blocks of a recipe changed: the block itself, its parameters, or
/// both.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BlockUseChange {
    /// What the block is for.
    pub role: BlockRole,
    /// The ids of the old and the new block, if another block was chosen.
    pub block: Option<IdChange>,
    /// The parameters that changed, in the order of their names.
    pub params: Vec<ParamChange>,
}

/// The difference between two recipes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RecipeDiff {
    /// The settings that changed, in a fixed order: `graph`, `data`, `steps`, `batch`,
    /// `seed`, `device`, `checkpoint_every`, `start`, `adapter`, `preference`. The last three
    /// say `none` where a recipe has none.
    pub settings: Vec<SettingChange>,
    /// The blocks that changed, in the order loss, optimizer, schedule.
    pub blocks: Vec<BlockUseChange>,
}

impl RecipeDiff {
    /// Whether the two recipes say the same.
    pub fn is_empty(&self) -> bool {
        self.settings.is_empty() && self.blocks.is_empty()
    }
}

/// What to leave out of a comparison of two runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DiffOptions {
    /// Leave the seed out. For runs that are repeats of each other on purpose, a different
    /// seed is the point and no difference worth showing.
    pub ignore_seed: bool,
}

/// Compares two recipes: the settings, and the three blocks with their parameters.
pub fn diff_recipes(old: &Recipe, new: &Recipe, options: &DiffOptions) -> RecipeDiff {
    // Every field is named, so that a new one does not compile until someone decided whether
    // it makes two recipes differ.
    let Recipe {
        // The version of the format, not of what the recipe says.
        schema_version: _,
        graph,
        data,
        loss,
        optimizer,
        schedule,
        steps,
        batch,
        seed,
        device,
        checkpoint_every,
        start,
        adapter,
        preference,
    } = old;
    let device_name = |choice: DeviceChoice| match choice {
        DeviceChoice::Cpu => "cpu",
        DeviceChoice::Gpu => "gpu",
    };
    let seed = if options.ignore_seed {
        None
    } else {
        setting("seed", seed.to_string(), new.seed.to_string())
    };
    let settings = [
        setting("graph", graph.clone(), new.graph.clone()),
        setting("data", data.clone(), new.data.clone()),
        setting("steps", steps.to_string(), new.steps.to_string()),
        setting("batch", batch.to_string(), new.batch.to_string()),
        seed,
        setting(
            "device",
            device_name(*device).into(),
            device_name(new.device).into(),
        ),
        setting(
            "checkpoint_every",
            checkpoint_every.to_string(),
            new.checkpoint_every.to_string(),
        ),
        choice("start", start.as_ref(), new.start.as_ref(), start_text),
        choice(
            "adapter",
            adapter.as_ref(),
            new.adapter.as_ref(),
            adapter_text,
        ),
        choice(
            "preference",
            preference.as_ref(),
            new.preference.as_ref(),
            preference_text,
        ),
    ]
    .into_iter()
    .flatten()
    .collect();
    let blocks = [
        (BlockRole::Loss, loss, &new.loss),
        (BlockRole::Optimizer, optimizer, &new.optimizer),
        (BlockRole::Schedule, schedule, &new.schedule),
    ]
    .into_iter()
    .filter_map(|(role, old, new)| diff_block_use(role, old, new))
    .collect();
    RecipeDiff { settings, blocks }
}

/// A part of a recipe that may be missing. The values themselves are compared, so two that
/// happen to read alike still count as different.
fn choice<T: PartialEq>(
    name: &str,
    old: Option<&T>,
    new: Option<&T>,
    text: fn(&T) -> String,
) -> Option<SettingChange> {
    let shown = |value: Option<&T>| value.map_or_else(|| "none".to_owned(), text);
    (old != new).then(|| SettingChange {
        name: name.to_owned(),
        old: shown(old),
        new: shown(new),
    })
}

fn start_text(start: &StartWeights) -> String {
    match start {
        StartWeights::Run {
            run,
            step: Some(step),
        } => format!("run {run}, step {step}"),
        StartWeights::Run { run, step: None } => format!("run {run}, last checkpoint"),
        StartWeights::Model { name } => format!("model {name}"),
    }
}

fn adapter_text(adapter: &LoraSpec) -> String {
    let LoraSpec {
        rank,
        alpha,
        targets,
    } = adapter;
    let targets: Vec<String> = targets
        .iter()
        .map(|LoraTarget { tensor, block }| match block {
            Some(block) => format!("{tensor} in {}", block.as_str()),
            None => tensor.clone(),
        })
        .collect();
    format!("rank {rank}, alpha {alpha:?}, {}", targets.join(", "))
}

fn preference_text(PreferenceSpec { beta }: &PreferenceSpec) -> String {
    format!("beta {beta:?}")
}

fn diff_block_use(role: BlockRole, old: &BlockUse, new: &BlockUse) -> Option<BlockUseChange> {
    let block = (old.id != new.id).then(|| IdChange {
        old: old.id.as_str().to_owned(),
        new: new.id.as_str().to_owned(),
    });
    let params = diff_params(&old.params, &new.params);
    (block.is_some() || !params.is_empty()).then_some(BlockUseChange {
        role,
        block,
        params,
    })
}
