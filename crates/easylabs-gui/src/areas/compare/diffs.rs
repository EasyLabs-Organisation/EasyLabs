//! What the chosen runs were made from, side by side: the settings of their recipes, the
//! graph and data they pin, the sources of their blocks and their environment, and how the
//! graph of each run differs from the graph of the first one.
//!
//! The sources of blocks are compared by the checksum their manifest pins: the area can say
//! that a source changed, not which lines did.

use super::data::LoadedRun;
use easylabs_compare::{CompareError, CompareLimits, GraphDiff, diff_graphs};
use easylabs_ir::{
    BlockId, BlockUse, DeviceChoice, LoraSpec, LoraTarget, ParamValue, SafetyProfile, StartRecord,
    StartWeights,
};
use easylabs_workbench::RunId;
use std::collections::BTreeSet;

/// A part of what a run was made from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Section {
    /// Steps, batch size, seed, device, checkpoints, start weights, adapter.
    Training,
    /// The loss.
    Loss,
    /// The optimizer.
    Optimizer,
    /// The schedule of the learning rate.
    Schedule,
    /// The model graph.
    Graph,
    /// The data.
    Data,
    /// The sources of blocks.
    Blocks,
    /// Engine, device and safety profile.
    Environment,
}

impl Section {
    /// Every section, in the order they are shown.
    pub const ALL: [Section; 8] = [
        Self::Training,
        Self::Loss,
        Self::Optimizer,
        Self::Schedule,
        Self::Graph,
        Self::Data,
        Self::Blocks,
        Self::Environment,
    ];

    /// The key of its title in the texts.
    pub fn key(self) -> &'static str {
        match self {
            Self::Training => "compare.diff.section.training",
            Self::Loss => "compare.diff.section.loss",
            Self::Optimizer => "compare.diff.section.optimizer",
            Self::Schedule => "compare.diff.section.schedule",
            Self::Graph => "compare.diff.section.graph",
            Self::Data => "compare.diff.section.data",
            Self::Blocks => "compare.diff.section.blocks",
            Self::Environment => "compare.diff.section.environment",
        }
    }
}

/// What a row shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Label {
    /// A setting named by a key of the texts.
    Key(&'static str),
    /// A parameter of a block, by its name (from a file).
    Param(String),
    /// The source of a block.
    Block(BlockId),
}

/// One value of a row.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    /// The run has no such value.
    Absent,
    /// Text from a file.
    Text(String),
    /// A block of a recipe.
    Block(BlockId),
    /// The matrices an adapter trains.
    Targets(Vec<LoraTarget>),
    /// A count.
    Whole(u64),
    /// A whole number of a parameter.
    Int(i64),
    /// A number of a parameter.
    Float(f64),
    /// A switch.
    Bool(bool),
    /// A checksum.
    Hash(String),
    /// A word of the texts, by its key.
    Word(&'static str),
}

/// One row of the table: one setting, with the value of each run.
#[derive(Debug, Clone, PartialEq)]
pub struct DiffRow {
    /// Where it belongs.
    pub section: Section,
    /// What it is.
    pub label: Label,
    /// The value of each run, in the order the runs were chosen.
    pub values: Vec<Value>,
    /// Whether every run has the same value.
    pub equal: bool,
}

fn row(section: Section, label: Label, values: Vec<Value>) -> DiffRow {
    let equal = values.windows(2).all(|pair| pair[0] == pair[1]);
    DiffRow {
        section,
        label,
        values,
        equal,
    }
}

fn param(value: &ParamValue) -> Value {
    match value {
        ParamValue::Int(number) => Value::Int(*number),
        ParamValue::Float(number) => Value::Float(*number),
        ParamValue::Bool(switch) => Value::Bool(*switch),
        ParamValue::Text(text) => Value::Text(text.clone()),
    }
}

fn device(choice: DeviceChoice) -> Value {
    Value::Word(match choice {
        DeviceChoice::Cpu => "compare.diff.device_cpu",
        DeviceChoice::Gpu => "compare.diff.device_gpu",
    })
}

fn profile(profile: SafetyProfile) -> Value {
    Value::Word(match profile {
        SafetyProfile::Learning => "profile.learning",
        SafetyProfile::Standard => "profile.standard",
        SafetyProfile::Free => "profile.free",
    })
}

/// The rows of one block use: the block, then each parameter any run gives.
fn block_rows(
    section: Section,
    runs: &[&LoadedRun],
    choose: fn(&LoadedRun) -> &BlockUse,
) -> Vec<DiffRow> {
    let mut found = vec![row(
        section,
        Label::Key("compare.diff.row.block"),
        runs.iter()
            .map(|run| Value::Block(choose(run).id.clone()))
            .collect(),
    )];
    let names: BTreeSet<&String> = runs
        .iter()
        .flat_map(|run| choose(run).params.keys())
        .collect();
    for name in names {
        let values = runs
            .iter()
            .map(|run| choose(run).params.get(name).map_or(Value::Absent, param))
            .collect();
        found.push(row(section, Label::Param(name.clone()), values));
    }
    found
}

/// The rows about the weights the runs began with, if any run began with some.
fn start_rows(runs: &[&LoadedRun]) -> Vec<DiffRow> {
    if runs.iter().all(|run| run.recipe.start.is_none()) {
        return Vec::new();
    }
    let recorded = |value: fn(&StartRecord) -> Value| -> Vec<Value> {
        runs.iter()
            .map(|run| run.manifest.start.as_ref().map_or(Value::Absent, value))
            .collect()
    };
    let from = runs
        .iter()
        .map(|run| match &run.recipe.start {
            None => Value::Word("compare.diff.start_random"),
            Some(StartWeights::Run { run, .. }) => Value::Text(run.clone()),
            Some(StartWeights::Model { name }) => Value::Text(name.clone()),
        })
        .collect();
    vec![
        row(
            Section::Training,
            Label::Key("compare.diff.row.start"),
            from,
        ),
        row(
            Section::Training,
            Label::Key("compare.diff.row.start_step"),
            recorded(|start| match &start.source {
                StartWeights::Run {
                    step: Some(step), ..
                } => Value::Whole(*step),
                _ => Value::Absent,
            }),
        ),
        row(
            Section::Training,
            Label::Key("compare.diff.row.start_fingerprint"),
            recorded(|start| Value::Hash(start.sha256.clone())),
        ),
    ]
}

/// The rows about the adapters of the runs, if any run trained one.
fn adapter_rows(runs: &[&LoadedRun]) -> Vec<DiffRow> {
    if runs.iter().all(|run| run.recipe.adapter.is_none()) {
        return Vec::new();
    }
    let adapters = |value: fn(&LoraSpec) -> Value| -> Vec<Value> {
        runs.iter()
            .map(|run| run.recipe.adapter.as_ref().map_or(Value::Absent, value))
            .collect()
    };
    vec![
        row(
            Section::Training,
            Label::Key("compare.diff.row.adapter_rank"),
            adapters(|adapter| Value::Whole(u64::from(adapter.rank))),
        ),
        row(
            Section::Training,
            Label::Key("compare.diff.row.adapter_alpha"),
            adapters(|adapter| Value::Float(adapter.alpha)),
        ),
        row(
            Section::Training,
            Label::Key("compare.diff.row.adapter_targets"),
            adapters(|adapter| Value::Targets(adapter.targets.clone())),
        ),
    ]
}

/// The rows of the table for `runs`, section by section.
pub fn rows(runs: &[&LoadedRun]) -> Vec<DiffRow> {
    let each = |value: &dyn Fn(&LoadedRun) -> Value| -> Vec<Value> {
        runs.iter().map(|run| value(run)).collect()
    };
    let key = Label::Key;
    let mut found = vec![
        row(
            Section::Training,
            key("compare.diff.row.steps"),
            each(&|run| Value::Whole(run.recipe.steps)),
        ),
        row(
            Section::Training,
            key("compare.diff.row.batch"),
            each(&|run| Value::Whole(u64::from(run.recipe.batch))),
        ),
        row(
            Section::Training,
            key("compare.diff.row.seed"),
            each(&|run| Value::Text(run.recipe.seed.to_string())),
        ),
        row(
            Section::Training,
            key("compare.diff.row.device"),
            each(&|run| device(run.recipe.device)),
        ),
        row(
            Section::Training,
            key("compare.diff.row.checkpoint_every"),
            each(&|run| Value::Whole(run.recipe.checkpoint_every)),
        ),
    ];
    found.extend(start_rows(runs));
    found.extend(adapter_rows(runs));
    found.extend(block_rows(Section::Loss, runs, |run| &run.recipe.loss));
    if runs.iter().any(|run| run.recipe.preference.is_some()) {
        found.push(row(
            Section::Loss,
            key("compare.diff.row.preference_beta"),
            each(&|run| {
                let preference = run.recipe.preference.as_ref();
                preference.map_or(Value::Absent, |preference| Value::Float(preference.beta))
            }),
        ));
    }
    found.extend(block_rows(Section::Optimizer, runs, |run| {
        &run.recipe.optimizer
    }));
    found.extend(block_rows(Section::Schedule, runs, |run| {
        &run.recipe.schedule
    }));
    found.push(row(
        Section::Graph,
        key("compare.diff.row.graph_file"),
        each(&|run| Value::Text(run.recipe.graph.clone())),
    ));
    found.push(row(
        Section::Graph,
        key("compare.diff.row.fingerprint"),
        each(&|run| Value::Hash(run.manifest.graph_sha256.clone())),
    ));
    found.push(row(
        Section::Data,
        key("compare.diff.row.data_file"),
        each(&|run| Value::Text(run.recipe.data.clone())),
    ));
    found.push(row(
        Section::Data,
        key("compare.diff.row.fingerprint"),
        each(&|run| Value::Hash(run.manifest.dataset_sha256.clone())),
    ));
    let blocks: BTreeSet<&BlockId> = runs
        .iter()
        .flat_map(|run| run.manifest.blocks.iter().map(|block| &block.id))
        .collect();
    for block in blocks {
        let values = each(&|run| {
            run.manifest
                .blocks
                .iter()
                .find(|source| source.id == *block)
                .map_or(Value::Absent, |source| Value::Hash(source.sha256.clone()))
        });
        found.push(row(Section::Blocks, Label::Block(block.clone()), values));
    }
    found.push(row(
        Section::Environment,
        key("compare.diff.row.engine"),
        each(&|run| {
            Value::Text(format!(
                "{} {}",
                run.manifest.engine.name, run.manifest.engine.version
            ))
        }),
    ));
    found.push(row(
        Section::Environment,
        key("compare.diff.row.device_name"),
        each(&|run| Value::Text(run.manifest.device.clone())),
    ));
    found.push(row(
        Section::Environment,
        key("compare.diff.row.profile"),
        each(&|run| profile(run.manifest.profile)),
    ));
    found
}

/// How the graph of a run differs from the graph of the first chosen run.
#[derive(Debug, Clone, PartialEq)]
pub enum GraphChanges {
    /// This is the first run, the one the others are compared with.
    Reference,
    /// Both graphs are there, and this is what differs (maybe nothing).
    Diff(Box<GraphDiff>),
    /// A graph is not available: only the fingerprints the manifests pin are compared.
    NoGraph {
        /// Whether the fingerprints are equal, so that the graphs are the same.
        same_fingerprint: bool,
    },
    /// The graphs could not be compared.
    Failed(CompareError),
}

/// Every block that `rows` and `graphs` name, each once.
pub fn named_blocks(rows: &[DiffRow], graphs: &[(RunId, GraphChanges)]) -> BTreeSet<BlockId> {
    let mut found = BTreeSet::new();
    for row in rows {
        if let Label::Block(id) = &row.label {
            found.insert(id.clone());
        }
        for value in &row.values {
            match value {
                Value::Block(id) => {
                    found.insert(id.clone());
                }
                Value::Targets(targets) => {
                    found.extend(targets.iter().filter_map(|target| target.block.clone()));
                }
                _ => {}
            }
        }
    }
    for (_, changes) in graphs {
        let GraphChanges::Diff(diff) = changes else {
            continue;
        };
        let nodes = diff.nodes_added.iter().chain(&diff.nodes_removed);
        found.extend(nodes.map(|node| BlockId::new(node.block.as_str())));
        let replaced = diff
            .nodes_changed
            .iter()
            .filter_map(|node| node.block.as_ref());
        for block in replaced {
            found.extend([&block.old, &block.new].map(|id| BlockId::new(id.as_str())));
        }
    }
    found
}

/// How the graph of each of `runs` differs from the graph of the first.
pub fn graph_changes(runs: &[&LoadedRun], limits: &CompareLimits) -> Vec<(RunId, GraphChanges)> {
    let Some(first) = runs.first() else {
        return Vec::new();
    };
    let mut found = vec![(first.id.clone(), GraphChanges::Reference)];
    for run in &runs[1..] {
        let changes = match (first.graph.graph(), run.graph.graph()) {
            (Some(old), Some(new)) => match diff_graphs(old, new, limits) {
                Ok(diff) => GraphChanges::Diff(Box::new(diff)),
                Err(error) => GraphChanges::Failed(error),
            },
            _ => GraphChanges::NoGraph {
                same_fingerprint: first.manifest.graph_sha256 == run.manifest.graph_sha256,
            },
        };
        found.push((run.id.clone(), changes));
    }
    found
}
