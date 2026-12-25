//! The checks of a graph that look at one node at a time: sizes and names.

use crate::{
    Graph, GraphError, GraphLimits, LimitKind, NameKind, Node, ParamValue, check_identifier,
    graph_error::preview,
};

/// Checks the sizes of the graph and of every node, and every name except the ids that
/// inputs and outputs point to.
pub(crate) fn check_sizes_and_names(graph: &Graph, limits: &GraphLimits) -> Result<(), GraphError> {
    let within = |what, found: usize, maximum: usize| {
        if found > maximum {
            Err(GraphError::TooLarge {
                what,
                found,
                maximum,
            })
        } else {
            Ok(())
        }
    };
    within(LimitKind::Nodes, graph.nodes.len(), limits.max_nodes)?;
    within(LimitKind::Outputs, graph.outputs.len(), limits.max_outputs)?;
    within(
        LimitKind::TextBytes,
        graph.name.len(),
        limits.max_text_bytes,
    )?;
    if graph.name.chars().any(char::is_control) {
        return Err(GraphError::InvalidText { what: "graph name" });
    }
    for (position, node) in graph.nodes.iter().enumerate() {
        check_identifier(node.id.as_str(), limits.max_identifier_bytes).map_err(|reason| {
            GraphError::InvalidNodeId {
                position,
                id: preview(node.id.as_str()),
                reason,
            }
        })?;
        check_node(node, limits)?;
    }
    Ok(())
}

/// Checks one node whose id is already known to be an identifier.
fn check_node(node: &Node, limits: &GraphLimits) -> Result<(), GraphError> {
    let within = |what, found: usize, maximum: usize| {
        if found > maximum {
            Err(GraphError::NodeTooLarge {
                node: node.id.clone(),
                what,
                found,
                maximum,
            })
        } else {
            Ok(())
        }
    };
    within(
        LimitKind::InputsPerNode,
        node.inputs.len(),
        limits.max_inputs_per_node,
    )?;
    within(
        LimitKind::ParamsPerNode,
        node.params.len(),
        limits.max_params_per_node,
    )?;
    check_name(node, NameKind::Block, node.block.as_str(), limits)?;
    for (input, source) in &node.inputs {
        check_name(node, NameKind::Input, input, limits)?;
        check_name(node, NameKind::SourcePort, &source.port, limits)?;
    }
    for (param, value) in &node.params {
        check_name(node, NameKind::Parameter, param, limits)?;
        if let ParamValue::Text(text) = value {
            within(LimitKind::TextBytes, text.len(), limits.max_text_bytes)?;
        }
    }
    node.check_params_finite()
}

/// Checks that `name`, found in or pointing at `node`, is an identifier.
pub(crate) fn check_name(
    node: &Node,
    kind: NameKind,
    name: &str,
    limits: &GraphLimits,
) -> Result<(), GraphError> {
    check_identifier(name, limits.max_identifier_bytes).map_err(|reason| GraphError::InvalidName {
        node: node.id.clone(),
        kind,
        name: preview(name),
        reason,
    })
}
