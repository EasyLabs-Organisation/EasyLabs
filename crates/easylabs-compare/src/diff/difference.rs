//! The differences of two runs as one flat list, and as one sentence.

use super::{
    BlockRole, PortChange, RunDiff, SourceDiff, ValueChange, environment::EnvironmentDiff,
};
use crate::{
    ReportOptions,
    text::{clean, join_and, param_text, short_hash},
};
use serde::{Deserialize, Serialize};

/// Where in a run a difference lies, for grouping in a view.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DiffArea {
    /// Steps, batch size, seed, device choice, checkpoint interval, start weights, adapter.
    Training,
    /// The loss, that of the recipe or that of preference pairs.
    Loss,
    /// The optimizer, including the learning rate.
    Optimizer,
    /// The learning rate schedule.
    Schedule,
    /// The model graph.
    Graph,
    /// The data.
    Data,
    /// The engine, the device and the safety profile.
    Environment,
    /// The sources of blocks.
    BlockSources,
}

/// How a thing differs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DifferenceKind {
    /// It has another value.
    Changed,
    /// It is only in the new run.
    Added,
    /// It is only in the old run.
    Removed,
    /// It is the same, listed in another order.
    Reordered,
}

/// One difference, worded for people. The texts are shortened and cleaned of control
/// characters; the structured diffs hold the exact values.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Difference {
    /// Where the difference lies.
    pub area: DiffArea,
    /// What differs, as a noun phrase: `the learning rate`, `the node "emb"`.
    pub label: String,
    /// How it differs.
    pub kind: DifferenceKind,
    /// The value before, if there was one.
    pub old: Option<String>,
    /// The value after, if there is one.
    pub new: Option<String>,
}

impl Difference {
    /// The difference as a phrase: `the learning rate (0.001 against 0.003)`.
    pub fn text(&self) -> String {
        let old = self.old.as_deref().unwrap_or_default();
        let new = self.new.as_deref().unwrap_or_default();
        match self.kind {
            DifferenceKind::Changed => format!("{} ({old} against {new})", self.label),
            DifferenceKind::Added => format!("{} (added: {new})", self.label),
            DifferenceKind::Removed => format!("{} (removed: {old})", self.label),
            DifferenceKind::Reordered => format!("{} (reordered)", self.label),
        }
    }
}

struct Lister<'a> {
    options: &'a ReportOptions,
    found: Vec<Difference>,
}

impl Lister<'_> {
    fn text(&self, text: &str) -> String {
        clean(text, self.options.max_text_chars)
    }

    fn quoted(&self, text: &str) -> String {
        format!("\"{}\"", self.text(text))
    }

    fn push(
        &mut self,
        area: DiffArea,
        label: String,
        kind: DifferenceKind,
        old: Option<String>,
        new: Option<String>,
    ) {
        self.found.push(Difference {
            area,
            label,
            kind,
            old,
            new,
        });
    }

    fn change(&mut self, area: DiffArea, label: String, old: &str, new: &str) {
        let (old, new) = (self.text(old), self.text(new));
        self.push(area, label, DifferenceKind::Changed, Some(old), Some(new));
    }

    fn value(&mut self, area: DiffArea, label: String, change: &ValueChange) {
        let (kind, old, new) = match change {
            ValueChange::Added { new } => (DifferenceKind::Added, None, Some(param_text(new))),
            ValueChange::Removed { old } => (DifferenceKind::Removed, Some(param_text(old)), None),
            ValueChange::Changed { old, new } => (
                DifferenceKind::Changed,
                Some(param_text(old)),
                Some(param_text(new)),
            ),
        };
        let (old, new) = (
            old.map(|text| self.text(&text)),
            new.map(|text| self.text(&text)),
        );
        self.push(area, label, kind, old, new);
    }

    fn recipe(&mut self, diff: &RunDiff) {
        for change in &diff.recipe.settings {
            let (area, label) = match change.name.as_str() {
                "graph" => (DiffArea::Graph, "the graph file"),
                "data" => (DiffArea::Data, "the data file"),
                "steps" => (DiffArea::Training, "the number of steps"),
                "batch" => (DiffArea::Training, "the batch size"),
                "seed" => (DiffArea::Training, "the seed"),
                "device" => (DiffArea::Training, "the device"),
                "start" => (DiffArea::Training, "the start weights"),
                "adapter" => (DiffArea::Training, "the adapter (LoRA)"),
                "preference" => (DiffArea::Loss, "the training on preference pairs (DPO)"),
                _ => (DiffArea::Training, "the checkpoint interval"),
            };
            self.change(area, label.to_owned(), &change.old, &change.new);
        }
        for block in &diff.recipe.blocks {
            let (area, noun) = match block.role {
                BlockRole::Loss => (DiffArea::Loss, "loss"),
                BlockRole::Optimizer => (DiffArea::Optimizer, "optimizer"),
                BlockRole::Schedule => (DiffArea::Schedule, "schedule"),
            };
            if let Some(ids) = &block.block {
                self.change(area, format!("the {noun}"), &ids.old, &ids.new);
            }
            for param in &block.params {
                let is_rate = self.options.learning_rate_names.contains(&param.name);
                let label = match (block.role, is_rate) {
                    (BlockRole::Optimizer, true) => "the learning rate".to_owned(),
                    (BlockRole::Schedule, true) => "the learning rate of the schedule".to_owned(),
                    _ => format!("the {noun} parameter {}", self.quoted(&param.name)),
                };
                self.value(area, label, &param.change);
            }
        }
    }

    fn graph(&mut self, diff: &RunDiff) {
        let graph = &diff.graph;
        if let Some(name) = &graph.name {
            self.change(
                DiffArea::Graph,
                "the name of the graph".into(),
                &name.old,
                &name.new,
            );
        }
        for node in &graph.nodes_added {
            let label = format!("the block {}", self.quoted(&node.id));
            let block = Some(self.text(&node.block));
            self.push(DiffArea::Graph, label, DifferenceKind::Added, None, block);
        }
        for node in &graph.nodes_removed {
            let label = format!("the block {}", self.quoted(&node.id));
            let block = Some(self.text(&node.block));
            self.push(DiffArea::Graph, label, DifferenceKind::Removed, block, None);
        }
        for node in &graph.nodes_changed {
            let id = self.quoted(&node.id);
            if let Some(ids) = &node.block {
                self.change(
                    DiffArea::Graph,
                    format!("the kind of block {id}"),
                    &ids.old,
                    &ids.new,
                );
            }
            for param in &node.params {
                let label = format!("the parameter {} of block {id}", self.quoted(&param.name));
                self.value(DiffArea::Graph, label, &param.change);
            }
        }
        for connection in &graph.connections {
            let label = format!(
                "the input {} of block {}",
                self.quoted(&connection.input),
                self.quoted(&connection.node)
            );
            let port = |port: &easylabs_ir::PortRef| format!("{}:{}", port.node, port.port);
            match &connection.change {
                PortChange::Changed { old, new } => {
                    self.change(DiffArea::Graph, label, &port(old), &port(new));
                }
                PortChange::Added { source } => {
                    let new = Some(self.text(&port(source)));
                    self.push(DiffArea::Graph, label, DifferenceKind::Added, None, new);
                }
                PortChange::Removed { source } => {
                    let old = Some(self.text(&port(source)));
                    self.push(DiffArea::Graph, label, DifferenceKind::Removed, old, None);
                }
            }
        }
        if let Some(outputs) = &graph.outputs {
            let list = |ports: &[easylabs_ir::PortRef]| {
                ports
                    .iter()
                    .map(|port| format!("{}:{}", port.node, port.port))
                    .collect::<Vec<_>>()
                    .join(", ")
            };
            self.change(
                DiffArea::Graph,
                "the outputs of the graph".into(),
                &list(&outputs.old),
                &list(&outputs.new),
            );
        }
        if graph.nodes_reordered {
            self.push(
                DiffArea::Graph,
                "the order of the blocks in the graph file".into(),
                DifferenceKind::Reordered,
                None,
                None,
            );
        }
    }

    fn environment(&mut self, environment: &EnvironmentDiff) {
        for change in &environment.settings {
            let (area, label) = match change.name.as_str() {
                "engine.name" => (DiffArea::Environment, "the engine"),
                "engine.version" => (DiffArea::Environment, "the engine version"),
                "device" => (DiffArea::Environment, "the name of the device"),
                "profile" => (DiffArea::Environment, "the safety profile"),
                "start_sha256" => (DiffArea::Training, "the fingerprint of the start weights"),
                _ => (DiffArea::Data, "the fingerprint of the data"),
            };
            if change.name.ends_with("_sha256") {
                let (old, new) = (short_hash(&change.old), short_hash(&change.new));
                self.change(area, label.to_owned(), &old, &new);
            } else {
                self.change(area, label.to_owned(), &change.old, &change.new);
            }
        }
        for source in &environment.block_sources {
            let label = format!("the source of block {}", self.quoted(&source.block));
            let area = DiffArea::BlockSources;
            match &source.change {
                SourceDiff::Changed {
                    old_sha256,
                    new_sha256,
                    ..
                } => self.change(
                    area,
                    label,
                    &short_hash(old_sha256),
                    &short_hash(new_sha256),
                ),
                SourceDiff::Added { sha256, .. } => {
                    self.push(
                        area,
                        label,
                        DifferenceKind::Added,
                        None,
                        Some(short_hash(sha256)),
                    );
                }
                SourceDiff::Removed { sha256, .. } => {
                    self.push(
                        area,
                        label,
                        DifferenceKind::Removed,
                        Some(short_hash(sha256)),
                        None,
                    );
                }
            }
        }
    }
}

impl RunDiff {
    /// The differences as one flat list, in a fixed order: recipe settings, recipe blocks,
    /// graph, environment, block sources.
    ///
    /// How often a block is used is not listed: it follows from the added and removed nodes
    /// and the nodes with another block, which are. [`GraphDiff::blocks`](super::GraphDiff)
    /// has it for views that want it.
    pub fn differences(&self, options: &ReportOptions) -> Vec<Difference> {
        let mut lister = Lister {
            options,
            found: Vec::new(),
        };
        lister.recipe(self);
        lister.graph(self);
        lister.environment(&self.environment);
        lister.found
    }

    /// The differences as one English sentence, for example `These two runs differ only in
    /// the learning rate (0.001 against 0.003).` At most
    /// [`ReportOptions::max_listed_differences`] are listed; the rest is counted.
    pub fn describe(&self, options: &ReportOptions) -> String {
        self.describe_as("These two runs", options)
    }

    /// [`RunDiff::describe`] with `subject` in place of "These two runs", for a difference
    /// that stands for more than two runs.
    pub(crate) fn describe_as(&self, subject: &str, options: &ReportOptions) -> String {
        let all = self.differences(options);
        if all.is_empty() {
            return format!("{subject} have the same recipe, graph, data and environment.");
        }
        let mut parts: Vec<String> = all
            .iter()
            .take(options.max_listed_differences)
            .map(Difference::text)
            .collect();
        if all.len() > options.max_listed_differences {
            parts.push(format!(
                "{} more",
                all.len() - options.max_listed_differences
            ));
        }
        let only = if all.len() == 1 { "only " } else { "" };
        format!("{subject} differ {only}in {}.", join_and(&parts))
    }
}
