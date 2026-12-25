//! The recipe of a training run: what is trained, on what, and how.

use crate::{
    BlockId, FileKind, FormatError, JsonFile, Limits, LoraSpec, ParamValue, PreferenceSpec,
    StartWeights, checks::Checker,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// The use of one block outside a graph, for example as the loss of a recipe.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BlockUse {
    /// The block in the registry.
    pub id: BlockId,
    /// The parameters of the block, by name. May be left out of a file when empty.
    #[serde(default)]
    pub params: BTreeMap<String, ParamValue>,
}

/// The kind of device a run asks for. Which devices a machine has is known to the engine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DeviceChoice {
    /// The processor. Always available; runs repeat bit for bit.
    Cpu,
    /// A graphics card. A run fails with a clear message if there is none.
    Gpu,
}

/// The recipe of a training run.
///
/// Paths are relative to the project folder and written with `/`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Recipe {
    /// The version of the format the file was written in.
    pub schema_version: u32,
    /// The path of the graph file of the model.
    pub graph: String,
    /// The path of the dataset manifest.
    pub data: String,
    /// The loss.
    pub loss: BlockUse,
    /// The optimizer.
    pub optimizer: BlockUse,
    /// The learning rate schedule.
    pub schedule: BlockUse,
    /// The number of training steps, at least 1.
    pub steps: u64,
    /// The number of examples per step, at least 1.
    pub batch: u32,
    /// The seed of every random number of the run.
    pub seed: u64,
    /// The kind of device to run on.
    pub device: DeviceChoice,
    /// After how many steps a checkpoint is written, at least 1. The end of a run always
    /// writes one, so a value above `steps` means "only at the end".
    pub checkpoint_every: u64,
    /// The weights the run starts from. Without it the run starts from random numbers. An
    /// adapter and training on preference pairs need one. Left out of a file when there is
    /// none, so that recipes without one read and write as before.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start: Option<StartWeights>,
    /// A low-rank adapter (LoRA): if given, the model loaded for the run stays frozen and
    /// only the adapter trains. Left out of a file when there is none, so that recipes
    /// without one read and write as before.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub adapter: Option<LoraSpec>,
    /// Training on preference pairs (DPO): if given, the run learns from pairs of a chosen
    /// and a rejected answer instead of from the loss of the recipe. Left out of a file when
    /// there is none, so that recipes without one read and write as before.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preference: Option<PreferenceSpec>,
}

impl JsonFile for Recipe {
    const KIND: FileKind = FileKind::Recipe;
}

impl Recipe {
    /// Checks the values of the recipe against `limits`: step count and batch size, paths
    /// that stay inside the project folder, the names and values of the three blocks, and
    /// that an adapter or training on preference pairs comes with weights to start from.
    ///
    /// Whether the blocks exist and accept their parameters is known to the registry.
    pub fn check(&self, limits: &Limits) -> Result<(), FormatError> {
        let checker = Checker::new(Self::KIND);
        let at_least_one = |field: &str, found: u64| {
            if found == 0 {
                Err(checker.invalid(field, "it is 0, at least 1 is needed"))
            } else {
                Ok(())
            }
        };
        at_least_one("steps", self.steps)?;
        checker.at_most("steps", self.steps, limits.training.max_steps)?;
        at_least_one("batch", u64::from(self.batch))?;
        checker.at_most("batch", self.batch, limits.training.max_batch)?;
        // With preference pairs the batch counts pairs, and every pair is two rows of token
        // ids: its chosen and its rejected answer.
        let rows = u64::from(self.batch).saturating_mul(2);
        if self.preference.is_some() && rows > u64::from(limits.training.max_batch) {
            return Err(checker.invalid(
                "batch",
                format!(
                    "{} preference pairs are {rows} rows of token ids, two per pair, over the \
                     limit of {} rows; at most {} pairs fit",
                    self.batch,
                    limits.training.max_batch,
                    limits.training.max_batch / 2
                ),
            ));
        }
        at_least_one("checkpoint_every", self.checkpoint_every)?;
        checker.relative_path("graph", &self.graph, limits.graph.max_text_bytes)?;
        checker.relative_path("data", &self.data, limits.graph.max_text_bytes)?;
        checker.block_use("loss", &self.loss, &limits.graph)?;
        checker.block_use("optimizer", &self.optimizer, &limits.graph)?;
        checker.block_use("schedule", &self.schedule, &limits.graph)?;
        if let Some(adapter) = &self.adapter {
            adapter.check(Self::KIND, "adapter", &limits.graph)?;
        }
        if let Some(preference) = &self.preference {
            preference.check(Self::KIND, "preference")?;
        }
        match &self.start {
            Some(start) => start.check(Self::KIND, "start", &limits.graph),
            None if self.adapter.is_some() => Err(checker.invalid(
                "start",
                "it is missing; an adapter changes a model that exists, so the recipe has to \
                 name the run or the model it starts from",
            )),
            None if self.preference.is_some() => Err(checker.invalid(
                "start",
                "it is missing; training on preference pairs changes a model that exists, so \
                 the recipe has to name the run or the model it starts from",
            )),
            None => Ok(()),
        }
    }
}
