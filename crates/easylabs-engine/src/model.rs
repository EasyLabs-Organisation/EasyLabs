//! A planned graph and the walk through its nodes.

use crate::ops::Control;
use easylabs_api::{
    BlockError, EngineError, Feed, Forward, GraphPlan, Ops, PlannedNode, TensorHandle, Tensors,
    shape,
};
use easylabs_ir::{NodeId, PortRef};
use std::collections::BTreeMap;

/// The length every named axis has in the current step, for example `batch`.
pub(crate) type Sizes = BTreeMap<String, usize>;

/// One trainable tensor of a model: where it belongs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Slot {
    /// The position of the node in the order of execution.
    pub node: usize,
    /// The name of the tensor within its layer.
    pub local: String,
}

/// A graph that passed every check, ready to be walked.
pub(crate) struct Model {
    nodes: Vec<PlannedNode>,
    /// The position of every node in the order of execution.
    positions: BTreeMap<NodeId, usize>,
    outputs: Vec<PortRef>,
    /// The trainable tensors of all nodes, in the order of the nodes and, within a node, in
    /// the order the layer declared them.
    slots: Vec<Slot>,
}

/// The name of the block a node computes as: it selects the node's kept state and its
/// stream of random numbers, and depends on the id of the node only.
pub(crate) fn node_scope(node: &NodeId) -> String {
    format!("node.{node}")
}

/// The error of a block that failed while a node computed.
fn in_node(node: &NodeId, source: BlockError) -> EngineError {
    EngineError::Block {
        place: format!("node \"{node}\""),
        source,
    }
}

impl Model {
    /// The model of a planned graph.
    pub fn new(plan: GraphPlan) -> Self {
        let slots = plan
            .nodes
            .iter()
            .enumerate()
            .flat_map(|(node, planned)| {
                planned.params.iter().map(move |param| Slot {
                    node,
                    local: param.name.clone(),
                })
            })
            .collect();
        let positions = plan
            .nodes
            .iter()
            .enumerate()
            .map(|(position, node)| (node.id.clone(), position))
            .collect();
        Self {
            nodes: plan.nodes,
            positions,
            outputs: plan.outputs,
            slots,
        }
    }

    /// The nodes in the order of execution.
    pub fn nodes(&self) -> &[PlannedNode] {
        &self.nodes
    }

    /// The outputs of the graph, in the order of the graph file.
    pub fn outputs(&self) -> &[PortRef] {
        &self.outputs
    }

    /// Where each trainable tensor belongs, in the order [`Model::forward`] takes them.
    pub fn slots(&self) -> &[Slot] {
        &self.slots
    }

    /// Computes every node and returns the outputs of the graph, in the order of the graph
    /// file.
    ///
    /// `fields` holds the tensors of the batch by field name, `parameters` one tensor per
    /// entry of [`Model::slots`]. Every output of a node is held to the type the node
    /// announced when the graph was checked; `sizes` carries the named lengths.
    pub fn forward(
        &mut self,
        ops: &mut dyn Ops,
        control: &Control,
        fields: &BTreeMap<String, TensorHandle>,
        parameters: &[TensorHandle],
        training: bool,
        sizes: &mut Sizes,
    ) -> Result<Vec<TensorHandle>, EngineError> {
        let positions = &self.positions;
        let mut computed: Vec<Tensors> = Vec::with_capacity(self.nodes.len());
        let find = |computed: &[Tensors], source: &PortRef| {
            positions
                .get(&source.node)
                .and_then(|position| computed.get(*position))
                .and_then(|outputs| outputs.find(&source.port))
        };
        let mut given = self.slots.iter().zip(parameters).peekable();
        for (position, node) in self.nodes.iter_mut().enumerate() {
            let mut inputs = Tensors::new();
            for (name, feed) in &node.feeds {
                let tensor = match feed {
                    Feed::Batch(field) => fields.get(field).copied(),
                    Feed::Node(source) => find(&computed, source),
                };
                let tensor = tensor.ok_or_else(|| {
                    in_node(&node.id, BlockError::MissingTensor { name: name.clone() })
                })?;
                inputs.insert(name, tensor);
            }
            let mut params = Tensors::new();
            while let Some((slot, tensor)) = given.next_if(|(slot, _)| slot.node == position) {
                params.insert(&slot.local, *tensor);
            }
            control.enter(&node_scope(&node.id));
            let call = Forward {
                inputs: &inputs,
                params: &params,
                training,
            };
            let outputs = node
                .layer
                .forward(ops, &call)
                .map_err(|source| in_node(&node.id, source))?;
            check_outputs(ops, node, &outputs, sizes)?;
            computed.push(outputs);
        }
        self.outputs
            .iter()
            .map(|output| {
                find(&computed, output).ok_or_else(|| EngineError::Backend {
                    reason: format!(
                        "the output \"{}\" of node \"{}\" was not computed",
                        output.port, output.node
                    ),
                })
            })
            .collect()
    }
}

/// Holds what a layer returned to what it announced when the graph was checked.
fn check_outputs(
    ops: &dyn Ops,
    node: &PlannedNode,
    outputs: &Tensors,
    sizes: &mut Sizes,
) -> Result<(), EngineError> {
    let broken = |reason: String| in_node(&node.id, BlockError::Invalid { reason });
    let returned: Vec<&str> = outputs.iter().map(|(name, _)| name).collect();
    let announced: Vec<&str> = node.output_types.keys().map(String::as_str).collect();
    if returned != announced {
        return Err(broken(format!(
            "the layer announced the outputs {announced:?}, but returned {returned:?}"
        )));
    }
    for ((name, tensor), expected) in outputs.iter().zip(node.output_types.values()) {
        let dtype = ops
            .dtype(tensor)
            .map_err(|source| in_node(&node.id, source.into()))?;
        let found = ops
            .shape(tensor)
            .map_err(|source| in_node(&node.id, source.into()))?;
        shape::bind(expected, dtype, &found, sizes).map_err(|fault| {
            broken(format!(
                "the layer announced the output \"{name}\" as {expected}, but returned {dtype} \
                 values of shape {found:?}: {fault}"
            ))
        })?;
    }
    Ok(())
}
