//! What differs between two recipes and between two graphs.

use easylabs_ir::{BlockId, BlockUse, Graph, Node, NodeId, ParamValue, PortRef, Recipe};
use std::collections::{BTreeMap, BTreeSet};

/// One field that differs between two things, with its value on each side.
///
/// `field` is the name in the file: `steps`, `loss.id`, `optimizer.params.lr`. A side that
/// is `None` does not have the field. Whole numbers are [`ParamValue::Int`] and paths,
/// names and the device are [`ParamValue::Text`], so one function writes them all; a
/// number too large for an `i64` (a seed) is text of its digits.
#[derive(Debug, Clone, PartialEq)]
pub struct FieldDiff {
    /// The name of the field.
    pub field: String,
    /// The value on the left side.
    pub before: Option<ParamValue>,
    /// The value on the right side.
    pub after: Option<ParamValue>,
}

/// One input of a node that reads from another place than before.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InputChange {
    /// The name of the input.
    pub input: String,
    /// Where it read from; `None` if it was not wired.
    pub before: Option<PortRef>,
    /// Where it reads from; `None` if it is not wired.
    pub after: Option<PortRef>,
}

/// One difference between two graphs.
#[derive(Debug, Clone, PartialEq)]
pub enum NodeDiff {
    /// The node is only in the right graph.
    Added(NodeId),
    /// The node is only in the left graph.
    Removed(NodeId),
    /// The node runs another block.
    BlockChanged {
        /// The node.
        node: NodeId,
        /// The block on the left.
        before: BlockId,
        /// The block on the right.
        after: BlockId,
    },
    /// Parameters of the node differ, by name.
    ParamsChanged {
        /// The node.
        node: NodeId,
        /// The parameters that differ.
        changes: Vec<FieldDiff>,
    },
    /// Inputs of the node read from other places, by name of the input.
    Rewired {
        /// The node.
        node: NodeId,
        /// The inputs that differ.
        changes: Vec<InputChange>,
    },
    /// The values the graph gives out differ. Not about a node, so it is listed last.
    OutputsChanged {
        /// The outputs on the left.
        before: Vec<PortRef>,
        /// The outputs on the right.
        after: Vec<PortRef>,
    },
}

fn text(value: &str) -> ParamValue {
    ParamValue::Text(value.to_owned())
}

fn count(value: u64) -> ParamValue {
    i64::try_from(value).map_or_else(|_| ParamValue::Text(value.to_string()), ParamValue::Int)
}

/// The parameters that differ between two sets, by name, with `prefix` before each name.
fn params_changes(
    prefix: &str,
    before: &BTreeMap<String, ParamValue>,
    after: &BTreeMap<String, ParamValue>,
) -> Vec<FieldDiff> {
    let names: BTreeSet<&String> = before.keys().chain(after.keys()).collect();
    names
        .into_iter()
        .filter(|name| before.get(*name) != after.get(*name))
        .map(|name| FieldDiff {
            field: format!("{prefix}{name}"),
            before: before.get(name).cloned(),
            after: after.get(name).cloned(),
        })
        .collect()
}

fn block_changes(name: &str, before: &BlockUse, after: &BlockUse, into: &mut Vec<FieldDiff>) {
    if before.id != after.id {
        into.push(FieldDiff {
            field: format!("{name}.id"),
            before: Some(text(before.id.as_str())),
            after: Some(text(after.id.as_str())),
        });
    }
    into.extend(params_changes(
        &format!("{name}.params."),
        &before.params,
        &after.params,
    ));
}

/// Adds the field to `into` if the two values differ.
fn compare(into: &mut Vec<FieldDiff>, field: &str, before: ParamValue, after: ParamValue) {
    if before != after {
        into.push(FieldDiff {
            field: field.to_owned(),
            before: Some(before),
            after: Some(after),
        });
    }
}

/// The fields that differ between two recipes, in the order of the recipe file: graph, data,
/// the three blocks with their parameters, then steps, batch, seed, device and checkpoint
/// interval, and last the weights it starts from, the adapter and the training on preference
/// pairs, each as a whole, shown as the JSON the recipe file holds for it (`None` where a
/// recipe has none).
pub fn recipe_diff(before: &Recipe, after: &Recipe) -> Vec<FieldDiff> {
    let mut diffs = Vec::new();
    let version = |recipe: &Recipe| count(u64::from(recipe.schema_version));
    compare(
        &mut diffs,
        "schema_version",
        version(before),
        version(after),
    );
    compare(&mut diffs, "graph", text(&before.graph), text(&after.graph));
    compare(&mut diffs, "data", text(&before.data), text(&after.data));
    for (name, left, right) in [
        ("loss", &before.loss, &after.loss),
        ("optimizer", &before.optimizer, &after.optimizer),
        ("schedule", &before.schedule, &after.schedule),
    ] {
        block_changes(name, left, right, &mut diffs);
    }
    let device = |recipe: &Recipe| text(&format!("{:?}", recipe.device).to_lowercase());
    let batch = |recipe: &Recipe| count(u64::from(recipe.batch));
    compare(&mut diffs, "steps", count(before.steps), count(after.steps));
    compare(&mut diffs, "batch", batch(before), batch(after));
    compare(&mut diffs, "seed", count(before.seed), count(after.seed));
    compare(&mut diffs, "device", device(before), device(after));
    compare(
        &mut diffs,
        "checkpoint_every",
        count(before.checkpoint_every),
        count(after.checkpoint_every),
    );
    optional(&mut diffs, "start", &before.start, &after.start);
    optional(&mut diffs, "adapter", &before.adapter, &after.adapter);
    optional(
        &mut diffs,
        "preference",
        &before.preference,
        &after.preference,
    );
    diffs
}

/// Adds the optional part `field` to `into` if the two recipes differ in it, each side as the
/// JSON the recipe file holds for it.
fn optional<T: PartialEq + serde::Serialize>(
    into: &mut Vec<FieldDiff>,
    field: &str,
    before: &Option<T>,
    after: &Option<T>,
) {
    if before != after {
        let shown = |part: &Option<T>| {
            part.as_ref()
                .map(|part| text(&serde_json::to_string(part).unwrap_or_default()))
        };
        into.push(FieldDiff {
            field: field.to_owned(),
            before: shown(before),
            after: shown(after),
        });
    }
}

fn input_changes(before: &Node, after: &Node) -> Vec<InputChange> {
    let names: BTreeSet<&String> = before.inputs.keys().chain(after.inputs.keys()).collect();
    names
        .into_iter()
        .filter(|name| before.inputs.get(*name) != after.inputs.get(*name))
        .map(|name| InputChange {
            input: name.clone(),
            before: before.inputs.get(name).cloned(),
            after: after.inputs.get(name).cloned(),
        })
        .collect()
}

/// The differences between two graphs, nodes matched by their name. Listed by node, and for
/// one node in the order added, removed, other block, parameters, wiring; a change of the
/// outputs of the graph comes last. The order of the node list alone is no difference.
pub fn graph_diff(before: &Graph, after: &Graph) -> Vec<NodeDiff> {
    let left: BTreeMap<&NodeId, &Node> = before.nodes.iter().map(|node| (&node.id, node)).collect();
    let right: BTreeMap<&NodeId, &Node> = after.nodes.iter().map(|node| (&node.id, node)).collect();
    let ids: BTreeSet<&NodeId> = left.keys().chain(right.keys()).copied().collect();
    let mut diffs = Vec::new();
    for id in ids {
        match (left.get(id), right.get(id)) {
            (None, Some(_)) => diffs.push(NodeDiff::Added(id.clone())),
            (Some(_), None) => diffs.push(NodeDiff::Removed(id.clone())),
            (Some(old), Some(new)) => {
                if old.block != new.block {
                    diffs.push(NodeDiff::BlockChanged {
                        node: id.clone(),
                        before: old.block.clone(),
                        after: new.block.clone(),
                    });
                }
                let changes = params_changes("", &old.params, &new.params);
                if !changes.is_empty() {
                    diffs.push(NodeDiff::ParamsChanged {
                        node: id.clone(),
                        changes,
                    });
                }
                let changes = input_changes(old, new);
                if !changes.is_empty() {
                    diffs.push(NodeDiff::Rewired {
                        node: id.clone(),
                        changes,
                    });
                }
            }
            (None, None) => {}
        }
    }
    if before.outputs != after.outputs {
        diffs.push(NodeDiff::OutputsChanged {
            before: before.outputs.clone(),
            after: after.outputs.clone(),
        });
    }
    diffs
}
