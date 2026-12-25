//! The recipe a window starts with when no recipe file can be read, and where a recipe
//! keeps its learning rate.
//!
//! The learning rate is a parameter of the schedule. The optimizer is handed the rate of
//! each step and knows none of its own; a recipe that states one there is refused by the
//! engine. Everything that shows or changes the rate of a recipe goes through this module,
//! so that no window can put it into the wrong block.

use crate::{Acceptance, BlockInfo};
use easylabs_api::{BlockKind, ParamSpec};
use easylabs_ir::{BlockId, BlockUse, DeviceChoice, Limits, ParamValue, Recipe, SCHEMA_VERSION};
use std::collections::BTreeMap;

/// The parameter of a schedule that holds the learning rate.
const LEARNING_RATE: &str = "lr";

/// The values of a recipe made up when no recipe file can be read.
const DEFAULT_STEPS: u64 = 100;
const DEFAULT_BATCH: u32 = 8;
const DEFAULT_SEED: u64 = 1;
const DEFAULT_CHECKPOINT_EVERY: u64 = 10;
const DEFAULT_LEARNING_RATE: f64 = 0.01;

/// What is known of the learning rate of a schedule.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum LearningRate {
    /// The recipe states this one.
    Stated(f64),
    /// The recipe states none, and the schedule then uses this one.
    Default(f64),
    /// The schedule needs one, and the recipe states none that is a number.
    Missing,
    /// The schedule has no learning rate to set, or nothing is known of it.
    Unknown,
}

impl LearningRate {
    /// The rate a run of the recipe starts from, if there is one.
    pub fn value(self) -> Option<f64> {
        match self {
            Self::Stated(rate) | Self::Default(rate) => Some(rate),
            Self::Missing | Self::Unknown => None,
        }
    }
}

fn number(value: &ParamValue) -> Option<f64> {
    match value {
        ParamValue::Float(value) => Some(*value),
        ParamValue::Int(value) => Some(*value as f64),
        _ => None,
    }
}

/// The learning rate `block` takes as a parameter, if it does.
fn rate_param(block: &BlockInfo) -> Option<&ParamSpec> {
    let mut params = block.spec.params.iter();
    params.find(|param| param.name == LEARNING_RATE)
}

/// The learning rate of `schedule`, as the recipe states it or as its block in `blocks`
/// describes it.
pub fn learning_rate(schedule: &BlockUse, blocks: &[BlockInfo]) -> LearningRate {
    let stated = schedule.params.get(LEARNING_RATE);
    if let Some(rate) = stated.and_then(number) {
        return LearningRate::Stated(rate);
    }
    let block = blocks.iter().find(|block| block.spec.id == schedule.id);
    match (stated, block.and_then(rate_param)) {
        (None, Some(param)) => match param.default.as_ref().and_then(number) {
            Some(rate) => LearningRate::Default(rate),
            None => LearningRate::Missing,
        },
        (Some(_), _) => LearningRate::Missing,
        (None, None) => LearningRate::Unknown,
    }
}

/// `schedule` with the learning rate `rate`; its other parameters stay.
pub fn with_learning_rate(schedule: &BlockUse, rate: f64) -> BlockUse {
    let mut changed = schedule.clone();
    changed
        .params
        .insert(LEARNING_RATE.to_owned(), ParamValue::Float(rate));
    changed
}

/// The block of `kind` to start with: the block `standard` if the project has it, else the
/// first one that passed its checks, takes the data of a run and needs nothing stated but a
/// learning rate, else `standard` by name.
fn pick(blocks: &[BlockInfo], kind: BlockKind, standard: &str) -> BlockUse {
    let passed = || {
        blocks.iter().filter(move |block| {
            block.spec.kind == kind
                && matches!(block.acceptance, Acceptance::Passed { .. })
                && !block.refuses_tokens
        })
    };
    let standard = BlockId::new(standard);
    let id = passed()
        .find(|block| block.spec.id == standard)
        .or_else(|| {
            passed().find(|block| {
                block.spec.params.iter().all(|param| {
                    param.default.is_some()
                        || (kind == BlockKind::Schedule && param.name == LEARNING_RATE)
                })
            })
        })
        .map_or(standard, |block| block.spec.id.clone());
    BlockUse {
        id,
        params: BTreeMap::new(),
    }
}

/// A recipe to start from when no recipe file can be read: the first of the `graphs` of the
/// project, blocks that are among `blocks`, and small, safe numbers inside `limits`. Its
/// dataset is left empty: only the person knows it.
pub fn starting_recipe(graphs: &[String], limits: &Limits, blocks: &[BlockInfo]) -> Recipe {
    let mut schedule = pick(blocks, BlockKind::Schedule, "std.constant");
    let listed = blocks.iter().find(|block| block.spec.id == schedule.id);
    // A schedule the project does not list yet is the standard one, which needs a rate.
    if listed.is_none() || learning_rate(&schedule, blocks) == LearningRate::Missing {
        schedule = with_learning_rate(&schedule, DEFAULT_LEARNING_RATE);
    }
    Recipe {
        schema_version: SCHEMA_VERSION,
        graph: graphs
            .first()
            .cloned()
            .unwrap_or_else(|| "graphs/main.json".to_owned()),
        data: String::new(),
        loss: pick(blocks, BlockKind::Loss, "std.cross_entropy"),
        optimizer: pick(blocks, BlockKind::Optimizer, "std.adamw"),
        schedule,
        steps: DEFAULT_STEPS.min(limits.training.max_steps.max(1)),
        batch: DEFAULT_BATCH.min(limits.training.max_batch.max(1)),
        seed: DEFAULT_SEED,
        device: DeviceChoice::Cpu,
        checkpoint_every: DEFAULT_CHECKPOINT_EVERY,
        start: None,
        adapter: None,
        preference: None,
    }
}
