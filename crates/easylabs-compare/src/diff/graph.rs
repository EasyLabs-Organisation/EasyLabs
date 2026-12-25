//! The difference between two model graphs.

use super::values::{IdChange, ParamChange, diff_params};
use crate::{CompareError, CompareLimits, text::preview};
use easylabs_ir::{Graph, Node, PortRef};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// A node that is in one graph and not in the other.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NodeSummary {
    /// The id of the node.
    pub id: String,
    /// The block the node runs.
    pub block: String,
}

/// A node that is in both graphs and runs another block or has other parameters. Its
/// connections are told apart, in [`GraphDiff::connections`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NodeChange {
    /// The id of the node.
    pub id: String,
    /// The ids of the old and the new block, if the node runs another block.
    pub block: Option<IdChange>,
    /// The parameters that changed, in the order of their names.
    pub params: Vec<ParamChange>,
}

/// How what feeds an input changed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum PortChange {
    /// The input was not wired and is now.
    Added {
        /// What feeds the input now.
        source: PortRef,
    },
    /// The input was wired and is not any more.
    Removed {
        /// What fed the input before.
        source: PortRef,
    },
    /// The input is fed by another output.
    Changed {
        /// What fed the input before.
        old: PortRef,
        /// What feeds the input now.
        new: PortRef,
    },
}

/// One input of one node whose connection changed. The inputs of added and removed nodes
/// are in the list too, so the list is the whole difference in wiring.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConnectionChange {
    /// The node the input belongs to.
    pub node: String,
    /// The name of the input.
    pub input: String,
    /// What happened to its connection.
    pub change: PortChange,
}

/// How often a block is used in the graph, before and after.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BlockCountChange {
    /// The id of the block.
    pub block: String,
    /// The number of nodes that run it before.
    pub old: usize,
    /// The number of nodes that run it after.
    pub new: usize,
}

/// The outputs of the graph, before and after.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OutputsChange {
    /// The outputs before, in order.
    pub old: Vec<PortRef>,
    /// The outputs after, in order.
    pub new: Vec<PortRef>,
}

/// The difference between two model graphs.
///
/// Everything is told in the order of the ids, so the result does not depend on how the
/// node lists are ordered.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GraphDiff {
    /// The name of the graph, if it changed. The name is for people and has no effect.
    pub name: Option<IdChange>,
    /// Nodes only the new graph has.
    pub nodes_added: Vec<NodeSummary>,
    /// Nodes only the old graph has.
    pub nodes_removed: Vec<NodeSummary>,
    /// Nodes both graphs have, with another block or other parameters.
    pub nodes_changed: Vec<NodeChange>,
    /// Inputs whose connection changed, in the order of node id and input name.
    pub connections: Vec<ConnectionChange>,
    /// Blocks that are used a different number of times, in the order of their ids.
    pub blocks: Vec<BlockCountChange>,
    /// The outputs of the graph, if they changed.
    pub outputs: Option<OutputsChange>,
    /// Whether the nodes both graphs have are listed in another order. The order does not
    /// change what the graph computes, but it changes its fingerprint.
    pub nodes_reordered: bool,
}

impl GraphDiff {
    /// Whether the two graphs are the same, down to the order of their node lists.
    pub fn is_empty(&self) -> bool {
        self.name.is_none()
            && self.nodes_added.is_empty()
            && self.nodes_removed.is_empty()
            && self.nodes_changed.is_empty()
            && self.connections.is_empty()
            && self.blocks.is_empty()
            && self.outputs.is_none()
            && !self.nodes_reordered
    }
}

/// Checks the size of a graph and that no id is used twice. Both the diff and the record of
/// a run rely on it.
pub(crate) fn check_graph(graph: &Graph, limits: &CompareLimits) -> Result<(), CompareError> {
    if graph.nodes.len() > limits.max_graph_nodes {
        return Err(CompareError::GraphTooLarge {
            found: graph.nodes.len(),
            maximum: limits.max_graph_nodes,
        });
    }
    let mut seen = BTreeSet::new();
    for node in &graph.nodes {
        if !seen.insert(node.id.as_str()) {
            return Err(CompareError::DuplicateNode {
                node: preview(node.id.as_str()),
            });
        }
    }
    Ok(())
}

/// Compares two model graphs: nodes, parameters, connections, blocks and outputs.
///
/// Fails if a graph is larger than [`CompareLimits::max_graph_nodes`] or names a node twice.
pub fn diff_graphs(
    old: &Graph,
    new: &Graph,
    limits: &CompareLimits,
) -> Result<GraphDiff, CompareError> {
    check_graph(old, limits)?;
    check_graph(new, limits)?;
    let old_nodes = by_id(old);
    let new_nodes = by_id(new);
    let summary = |node: &Node| NodeSummary {
        id: node.id.as_str().to_owned(),
        block: node.block.as_str().to_owned(),
    };
    let nodes_added = new_nodes
        .iter()
        .filter(|(id, _)| !old_nodes.contains_key(*id))
        .map(|(_, node)| summary(node))
        .collect();
    let nodes_removed = old_nodes
        .iter()
        .filter(|(id, _)| !new_nodes.contains_key(*id))
        .map(|(_, node)| summary(node))
        .collect();
    let nodes_changed = old_nodes
        .iter()
        .filter_map(|(id, before)| new_nodes.get(id).map(|after| (id, *before, *after)))
        .filter_map(|(id, before, after)| node_change(id, before, after))
        .collect();
    Ok(GraphDiff {
        name: (old.name != new.name).then(|| IdChange {
            old: old.name.clone(),
            new: new.name.clone(),
        }),
        nodes_added,
        nodes_removed,
        nodes_changed,
        connections: connections(&wiring(old), &wiring(new)),
        blocks: block_counts(old, new),
        outputs: (old.outputs != new.outputs).then(|| OutputsChange {
            old: old.outputs.clone(),
            new: new.outputs.clone(),
        }),
        nodes_reordered: common_order(old, &new_nodes) != common_order(new, &old_nodes),
    })
}

fn by_id(graph: &Graph) -> BTreeMap<&str, &Node> {
    graph
        .nodes
        .iter()
        .map(|node| (node.id.as_str(), node))
        .collect()
}

fn node_change(id: &str, old: &Node, new: &Node) -> Option<NodeChange> {
    let block = (old.block != new.block).then(|| IdChange {
        old: old.block.as_str().to_owned(),
        new: new.block.as_str().to_owned(),
    });
    let params = diff_params(&old.params, &new.params);
    (block.is_some() || !params.is_empty()).then(|| NodeChange {
        id: id.to_owned(),
        block,
        params,
    })
}

type Wiring<'a> = BTreeMap<(&'a str, &'a str), &'a PortRef>;

fn wiring(graph: &Graph) -> Wiring<'_> {
    graph
        .nodes
        .iter()
        .flat_map(|node| {
            node.inputs
                .iter()
                .map(|(input, source)| ((node.id.as_str(), input.as_str()), source))
        })
        .collect()
}

fn connections(old: &Wiring<'_>, new: &Wiring<'_>) -> Vec<ConnectionChange> {
    let keys: BTreeSet<_> = old.keys().chain(new.keys()).copied().collect();
    keys.into_iter()
        .filter_map(|key| {
            let change = match (old.get(&key), new.get(&key)) {
                (Some(old), Some(new)) if old != new => PortChange::Changed {
                    old: (*old).clone(),
                    new: (*new).clone(),
                },
                (Some(old), None) => PortChange::Removed {
                    source: (*old).clone(),
                },
                (None, Some(new)) => PortChange::Added {
                    source: (*new).clone(),
                },
                _ => return None,
            };
            Some(ConnectionChange {
                node: key.0.to_owned(),
                input: key.1.to_owned(),
                change,
            })
        })
        .collect()
}

fn count_blocks(graph: &Graph) -> BTreeMap<&str, usize> {
    let mut counts = BTreeMap::new();
    for node in &graph.nodes {
        *counts.entry(node.block.as_str()).or_default() += 1;
    }
    counts
}

fn block_counts(old: &Graph, new: &Graph) -> Vec<BlockCountChange> {
    let (before, after) = (count_blocks(old), count_blocks(new));
    let blocks: BTreeSet<&str> = before.keys().chain(after.keys()).copied().collect();
    blocks
        .into_iter()
        .filter_map(|block| {
            let old = before.get(block).copied().unwrap_or(0);
            let new = after.get(block).copied().unwrap_or(0);
            (old != new).then(|| BlockCountChange {
                block: block.to_owned(),
                old,
                new,
            })
        })
        .collect()
}

/// The ids of the nodes of `graph` that `other` has too, in the order of the node list.
fn common_order<'a>(graph: &'a Graph, other: &BTreeMap<&str, &Node>) -> Vec<&'a str> {
    graph
        .nodes
        .iter()
        .map(|node| node.id.as_str())
        .filter(|id| other.contains_key(*id))
        .collect()
}
