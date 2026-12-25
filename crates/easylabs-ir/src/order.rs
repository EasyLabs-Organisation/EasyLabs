//! The structure check of a graph and the order in which its nodes can run.

use crate::{
    Graph, GraphError, GraphLimits, NameKind, NodeId,
    graph_check::{check_name, check_sizes_and_names},
    graph_error::preview,
};
use std::collections::{BTreeMap, BTreeSet};

/// Checks the structure of `graph` and returns its nodes in an order in which they can run:
/// every node comes after all nodes it reads from.
///
/// The order depends only on the ids and the wiring, not on the arrangement of the node
/// list: of the nodes that are ready to run, the one with the smallest id comes first.
///
/// Refused are: a graph or node beyond `limits`, a name that is not an identifier, a
/// parameter that is not finite, an id used twice, an input or output that names no node, a
/// node that reads itself, and a cycle. Whether a block exists, and whether a port or
/// parameter belongs to it, is not known here; the registry checks that.
pub fn order(graph: &Graph, limits: &GraphLimits) -> Result<Vec<NodeId>, GraphError> {
    check_sizes_and_names(graph, limits)?;
    let positions = positions_by_id(graph)?;
    let sources = sources_of_every_node(graph, &positions)?;
    check_outputs(graph, limits, &positions)?;
    sort(graph, &sources)
}

/// The position of every node in the node list, by id.
fn positions_by_id(graph: &Graph) -> Result<BTreeMap<&NodeId, usize>, GraphError> {
    let mut positions = BTreeMap::new();
    for (position, node) in graph.nodes.iter().enumerate() {
        if positions.insert(&node.id, position).is_some() {
            return Err(GraphError::DuplicateNode {
                node: node.id.clone(),
            });
        }
    }
    Ok(positions)
}

/// For every node, by position, the positions of the nodes its inputs read from. A node that
/// is read through two inputs is listed twice.
fn sources_of_every_node(
    graph: &Graph,
    positions: &BTreeMap<&NodeId, usize>,
) -> Result<Vec<Vec<usize>>, GraphError> {
    let mut sources = Vec::with_capacity(graph.nodes.len());
    for node in &graph.nodes {
        let mut of_node = Vec::with_capacity(node.inputs.len());
        for (input, source) in &node.inputs {
            if source.node == node.id {
                return Err(GraphError::SelfReference {
                    node: node.id.clone(),
                    input: input.clone(),
                });
            }
            match positions.get(&source.node) {
                Some(position) => of_node.push(*position),
                None => {
                    return Err(GraphError::DanglingInput {
                        node: node.id.clone(),
                        input: input.clone(),
                        target: preview(source.node.as_str()),
                    });
                }
            }
        }
        sources.push(of_node);
    }
    Ok(sources)
}

/// Checks that every graph output names a node and a port that is an identifier.
fn check_outputs(
    graph: &Graph,
    limits: &GraphLimits,
    positions: &BTreeMap<&NodeId, usize>,
) -> Result<(), GraphError> {
    for (position, output) in graph.outputs.iter().enumerate() {
        let node = positions
            .get(&output.node)
            .and_then(|at| graph.nodes.get(*at))
            .ok_or_else(|| GraphError::DanglingOutput {
                position,
                target: preview(output.node.as_str()),
            })?;
        check_name(node, NameKind::OutputPort, &output.port, limits)?;
    }
    Ok(())
}

/// Sorts the nodes so that every node comes after its sources (Kahn's algorithm). Among the
/// nodes that are ready, the smallest id goes first.
fn sort(graph: &Graph, sources: &[Vec<usize>]) -> Result<Vec<NodeId>, GraphError> {
    let mut readers = vec![Vec::new(); sources.len()];
    for (reader, of_node) in sources.iter().enumerate() {
        for source in of_node {
            readers[*source].push(reader);
        }
    }
    // For every node, the number of its inputs whose source has not been placed yet.
    let mut waiting: Vec<usize> = sources.iter().map(Vec::len).collect();
    let mut ready: BTreeSet<(&NodeId, usize)> = graph
        .nodes
        .iter()
        .enumerate()
        .filter(|(position, _)| waiting[*position] == 0)
        .map(|(position, node)| (&node.id, position))
        .collect();
    let mut sorted = Vec::with_capacity(graph.nodes.len());
    while let Some((id, position)) = ready.pop_first() {
        sorted.push(id.clone());
        for reader in &readers[position] {
            waiting[*reader] -= 1;
            if waiting[*reader] == 0 {
                ready.insert((&graph.nodes[*reader].id, *reader));
            }
        }
    }
    if sorted.len() == graph.nodes.len() {
        Ok(sorted)
    } else {
        Err(GraphError::Cycle {
            nodes: one_cycle(graph, sources, &waiting),
        })
    }
}

/// One cycle among the nodes the sort could not place, which are those with `waiting` above
/// zero. Each of them reads from at least one other of them, so walking from reader to source
/// must come back to a node it has seen.
///
/// The walk starts at the smallest id and always follows the source with the smallest id, so
/// the same cycle is found for every arrangement of the node list.
fn one_cycle(graph: &Graph, sources: &[Vec<usize>], waiting: &[usize]) -> Vec<NodeId> {
    let id = |position: usize| &graph.nodes[position].id;
    let unplaced = |position: &usize| waiting[*position] > 0;
    let Some(start) = (0..graph.nodes.len())
        .filter(unplaced)
        .min_by_key(|at| id(*at))
    else {
        return Vec::new();
    };
    let mut walk = vec![start];
    let mut step_of = BTreeMap::from([(start, 0)]);
    let ring_start = loop {
        let current = walk[walk.len() - 1];
        let next = sources[current]
            .iter()
            .copied()
            .filter(unplaced)
            .min_by_key(|at| id(*at));
        let Some(next) = next else {
            break 0;
        };
        if let Some(step) = step_of.insert(next, walk.len()) {
            break step;
        }
        walk.push(next);
    };
    // The walk went against the data; turn it round and start at the smallest id.
    let mut cycle: Vec<&NodeId> = walk[ring_start..].iter().rev().map(|at| id(*at)).collect();
    let smallest = (0..cycle.len()).min_by_key(|at| cycle[*at]).unwrap_or(0);
    cycle.rotate_left(smallest);
    cycle.into_iter().cloned().collect()
}
