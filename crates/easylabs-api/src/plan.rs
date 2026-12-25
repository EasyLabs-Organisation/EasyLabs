//! From a graph file to a plan an engine can run: every check that needs the registry but
//! no tensor.

use crate::{
    Block, BlockKind, InputSource, Layer, ParamDecl, PlanError, PortTypes, Registry, UseError,
};
use easylabs_ir::{Graph, Limits, Node, NodeId, PortRef, TensorType, check_identifier, order};
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
};

/// Where an input of a planned node gets its tensor from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Feed {
    /// From this output of an earlier node.
    Node(PortRef),
    /// From the batch field with this name.
    Batch(String),
}

/// One node of a graph, ready to run.
pub struct PlannedNode {
    /// The id of the node.
    pub id: NodeId,
    /// The layer, built with the node's parameters.
    pub layer: Box<dyn Layer>,
    /// Where each input gets its tensor from, by input name.
    pub feeds: BTreeMap<String, Feed>,
    /// The type of each input, by input name.
    pub input_types: PortTypes,
    /// The type of each output, by port name.
    pub output_types: PortTypes,
    /// The trainable tensors of the node, under their names within the layer.
    /// [`parameter_name`] gives their names within the model.
    pub params: Vec<ParamDecl>,
}

impl fmt::Debug for PlannedNode {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("PlannedNode")
            .field("id", &self.id)
            .field("feeds", &self.feeds)
            .field("input_types", &self.input_types)
            .field("output_types", &self.output_types)
            .field("params", &self.params)
            .finish_non_exhaustive()
    }
}

/// A graph whose every node is known, wired and typed.
#[derive(Debug)]
pub struct GraphPlan {
    /// The nodes in the order of [`order`]: every node comes after the nodes it reads.
    pub nodes: Vec<PlannedNode>,
    /// The values the graph gives out, in the order of the graph file.
    pub outputs: Vec<PortRef>,
    /// The type of each of those values.
    pub output_types: Vec<TensorType>,
    /// The batch fields the graph reads.
    pub batch_fields: BTreeSet<String>,
    /// The number of trainable numbers of the whole model.
    pub parameter_count: u64,
}

/// The name of a trainable tensor within a model: `<node>/<name>`.
///
/// Neither part can contain `/`, so two tensors never share a name. Checkpoints, optimizer
/// state and seeded initial values all use this name.
pub fn parameter_name(node: &NodeId, name: &str) -> String {
    format!("{node}/{name}")
}

impl PlannedNode {
    /// The number of trainable numbers the node declares, or `None` if it does not fit in 64
    /// bits. What it reads from another node, such as a table both use, counts there alone.
    pub fn parameter_count(&self) -> Option<u64> {
        self.params.iter().try_fold(0u64, |count, param| {
            count.checked_add(param.element_count()?)
        })
    }
}

/// What is known of a graph, also of one that cannot run yet: the answer of [`survey_graph`].
#[derive(Debug, Default)]
pub struct GraphSurvey {
    /// The nodes whose types could be worked out, in the order of [`order`]: every one of a
    /// sound graph. A node with a problem is missing, and so is what reads it.
    pub nodes: Vec<PlannedNode>,
    /// The type of each value the graph gives out, in the order of the graph file, where it
    /// could be worked out.
    pub output_types: Vec<Option<TensorType>>,
    /// The number of trainable numbers of those nodes together; the largest number there is if
    /// they cannot be counted in 64 bits.
    pub parameter_count: u64,
    /// Everything that is wrong with the graph. [`plan_graph`] refuses it with the first of
    /// them, and accepts a graph without any.
    pub problems: Vec<PlanError>,
}

/// Checks `graph` against the blocks of `registry` and prepares it for running.
///
/// `batch` states the type of every field the data provides. On top of the structure
/// check of [`order`], this refuses, each with the id of the node:
///
/// - a block that is not registered or is not a layer;
/// - a wired input the block does not have, an input left unwired, and a wired input that
///   the block reads from the batch;
/// - a parameter the block does not have, a missing parameter, a value of the wrong kind,
///   and values the block cannot be built with;
/// - an input or graph output that reads a port its source does not have;
/// - a batch field that is missing;
/// - inputs whose types or shapes the block refuses;
/// - a model with more trainable numbers than `limits` allow, and one whose number of
///   trainable numbers does not fit in 64 bits ([`PlanError::ParameterCountOverflow`]),
///   under every profile.
///
/// No tensor is made and nothing is computed. [`survey_graph`] says everything that is wrong,
/// this only the first of it.
pub fn plan_graph(
    graph: &Graph,
    registry: &Registry,
    limits: &Limits,
    batch: &PortTypes,
) -> Result<GraphPlan, PlanError> {
    let found = walk(graph, registry, limits, batch, Reach::FirstProblem);
    if let Some(problem) = found.problems.into_iter().next() {
        return Err(problem);
    }
    let feeds = found.nodes.iter().flat_map(|node| node.feeds.values());
    let batch_fields = feeds
        .filter_map(|feed| match feed {
            Feed::Batch(field) => Some(field.clone()),
            Feed::Node(_) => None,
        })
        .collect();
    Ok(GraphPlan {
        nodes: found.nodes,
        outputs: graph.outputs.clone(),
        output_types: found.output_types.into_iter().flatten().collect(),
        batch_fields,
        parameter_count: found.parameter_count,
    })
}

/// Looks at the whole of `graph` as [`plan_graph`] looks at it, and goes on where that stops:
/// at every node, as far as what it reads is known. A node behind a problem has none of its
/// own unless something is wrong with it whatever it reads.
///
/// The size of the model is held to `limits` once every node of it is known.
pub fn survey_graph(
    graph: &Graph,
    registry: &Registry,
    limits: &Limits,
    batch: &PortTypes,
) -> GraphSurvey {
    walk(graph, registry, limits, batch, Reach::WholeGraph)
}

/// How far a graph is looked at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Reach {
    /// Up to the first node with a problem.
    FirstProblem,
    /// To its end, whatever is wrong on the way.
    WholeGraph,
}

/// Looks at the nodes of `graph` one after the other, each after what it reads.
fn walk(
    graph: &Graph,
    registry: &Registry,
    limits: &Limits,
    batch: &PortTypes,
    reach: Reach,
) -> GraphSurvey {
    let mut found = GraphSurvey::default();
    let sequence = match order(graph, &limits.graph) {
        Ok(sequence) => sequence,
        Err(error) => {
            found.problems.push(error.into());
            return found;
        }
    };
    let by_id: BTreeMap<&NodeId, &Node> = graph.nodes.iter().map(|node| (&node.id, node)).collect();
    let mut types: BTreeMap<&NodeId, PortTypes> = BTreeMap::new();
    // None once the trainable numbers cannot be counted any more.
    let mut count = Some(0u64);
    for node in sequence.iter().filter_map(|id| by_id.get(id).copied()) {
        match plan_node(node, registry, batch, &types) {
            Ok(Some(planned)) => {
                if let Some(before) = count {
                    let own = planned.parameter_count();
                    count = own.and_then(|own| before.checked_add(own));
                    if count.is_none() {
                        found.problems.push(PlanError::ParameterCountOverflow {
                            node: node.id.clone(),
                        });
                    }
                }
                types.insert(&node.id, planned.output_types.clone());
                found.nodes.push(planned);
            }
            // It waits for a node before it, and that one has the problem.
            Ok(None) => {}
            Err(problems) => found.problems.extend(problems),
        }
        if reach == Reach::FirstProblem && !found.problems.is_empty() {
            return found;
        }
    }
    found.parameter_count = count.unwrap_or(u64::MAX);
    let maximum = limits.training.max_parameters;
    if found.problems.is_empty() && found.parameter_count > maximum {
        found.problems.push(PlanError::TooManyParameters {
            found: found.parameter_count,
            maximum,
        });
    }
    for (position, output) in graph.outputs.iter().enumerate() {
        let known = types
            .get(&output.node)
            .and_then(|ports| ports.get(&output.port));
        // What the block of a node lists is known without the types of the node.
        let node = by_id.get(&output.node);
        let block = node.and_then(|node| registry.get(&node.block));
        if known.is_none() && block.is_some_and(|block| !block.spec.has_output(&output.port)) {
            found.problems.push(PlanError::UnknownOutput {
                position,
                node: output.node.clone(),
                port: output.port.clone(),
            });
        }
        found.output_types.push(known.cloned());
    }
    found
}

/// Prepares `node` with the types of the nodes before it, or says everything that is wrong with
/// it. `None` if nothing is, and the types of something it reads are not known.
fn plan_node(
    node: &Node,
    registry: &Registry,
    batch: &PortTypes,
    types: &BTreeMap<&NodeId, PortTypes>,
) -> Result<Option<PlannedNode>, Vec<PlanError>> {
    let refused = |source: UseError| vec![in_block(node, source)];
    let block = registry.require(&node.block).map_err(refused)?;
    if block.spec.kind != BlockKind::Layer {
        return Err(refused(UseError::WrongKind {
            block: block.spec.id.clone(),
            expected: BlockKind::Layer,
            found: block.spec.kind,
        }));
    }
    let (feeds, mut problems) = wire(node, block);
    let layer = match block.build_layer(&node.params) {
        Ok(layer) if problems.is_empty() => layer,
        built => {
            if let Err(first) = built {
                problems.extend(param_problems(node, block, first));
            }
            return Err(problems);
        }
    };
    let Some(input_types) = input_types(node, &feeds, types, batch)? else {
        return Ok(None);
    };
    let alone = |problem: PlanError| vec![problem];
    let output_types = infer(node, block, layer.as_ref(), &input_types).map_err(alone)?;
    let params = declare(node, block, layer.as_ref(), &input_types).map_err(alone)?;
    Ok(Some(PlannedNode {
        id: node.id.clone(),
        layer,
        feeds,
        input_types,
        output_types,
        params,
    }))
}

fn in_block(node: &Node, source: UseError) -> PlanError {
    PlanError::Block {
        node: node.id.clone(),
        source,
    }
}

/// Everything wrong with the parameters of `node`, at the first of which building its block
/// stopped with `first`.
fn param_problems(node: &Node, block: &Block, first: UseError) -> Vec<PlanError> {
    let mut faults = block.spec.param_faults(&node.params);
    if faults.is_empty() {
        faults.push(first);
    }
    let problem = |source| in_block(node, source);
    faults.into_iter().map(problem).collect()
}

/// Matches the inputs the node wires against the inputs the block has: where each that fits
/// gets its tensor from, and what is wrong with the others.
fn wire(node: &Node, block: &Block) -> (BTreeMap<String, Feed>, Vec<PlanError>) {
    let spec = &block.spec;
    let unknown = node.inputs.keys().filter(|name| spec.input(name).is_none());
    let mut problems: Vec<PlanError> = unknown
        .map(|unknown| PlanError::UnknownInput {
            node: node.id.clone(),
            block: spec.id.to_string(),
            input: unknown.clone(),
        })
        .collect();
    let mut feeds = BTreeMap::new();
    for input in &spec.inputs {
        match (input.source, node.inputs.get(&input.name)) {
            (InputSource::Node, Some(source)) => {
                feeds.insert(input.name.clone(), Feed::Node(source.clone()));
            }
            (InputSource::Node, None) => problems.push(PlanError::MissingInput {
                node: node.id.clone(),
                block: spec.id.to_string(),
                input: input.name.clone(),
            }),
            (InputSource::Batch, None) => {
                feeds.insert(input.name.clone(), Feed::Batch(input.name.clone()));
            }
            (InputSource::Batch, Some(_)) => problems.push(PlanError::BatchInputWired {
                node: node.id.clone(),
                input: input.name.clone(),
            }),
        }
    }
    (feeds, problems)
}

/// Looks up the type of every input: from the outputs of earlier nodes or from the batch.
/// `None` if nothing is wrong with them, and the types of a node one of them reads are not
/// known.
fn input_types(
    node: &Node,
    feeds: &BTreeMap<String, Feed>,
    types: &BTreeMap<&NodeId, PortTypes>,
    batch: &PortTypes,
) -> Result<Option<PortTypes>, Vec<PlanError>> {
    let mut found = PortTypes::new();
    let mut problems = Vec::new();
    for (input, feed) in feeds {
        let tensor_type = match feed {
            Feed::Batch(field) => batch
                .get(field)
                .ok_or_else(|| PlanError::MissingBatchField {
                    node: node.id.clone(),
                    input: input.clone(),
                }),
            Feed::Node(source) => {
                let Some(ports) = types.get(&source.node) else {
                    continue;
                };
                ports
                    .get(&source.port)
                    .ok_or_else(|| PlanError::UnknownPort {
                        node: node.id.clone(),
                        input: input.clone(),
                        from: source.node.clone(),
                        port: source.port.clone(),
                    })
            }
        };
        match tensor_type {
            Ok(tensor_type) => {
                found.insert(input.clone(), tensor_type.clone());
            }
            Err(problem) => problems.push(problem),
        }
    }
    if problems.is_empty() {
        Ok((found.len() == feeds.len()).then_some(found))
    } else {
        Err(problems)
    }
}

/// Asks the layer for its output types and holds it to the outputs its block lists.
fn infer(
    node: &Node,
    block: &Block,
    layer: &dyn Layer,
    input_types: &PortTypes,
) -> Result<PortTypes, PlanError> {
    let output_types = layer
        .infer(input_types)
        .map_err(|source| PlanError::Shape {
            node: node.id.clone(),
            source,
        })?;
    let listed: BTreeSet<&str> = block
        .spec
        .outputs
        .iter()
        .map(|output| output.name.as_str())
        .collect();
    let inferred: BTreeSet<&str> = output_types.keys().map(String::as_str).collect();
    if listed != inferred {
        return Err(contract(
            node,
            block,
            format!("it lists the outputs {listed:?}, but its shape check returns {inferred:?}"),
        ));
    }
    Ok(output_types)
}

/// Asks the layer for its trainable tensors and checks their names.
fn declare(
    node: &Node,
    block: &Block,
    layer: &dyn Layer,
    input_types: &PortTypes,
) -> Result<Vec<ParamDecl>, PlanError> {
    let params = layer
        .declare_params(input_types)
        .map_err(|source| PlanError::Shape {
            node: node.id.clone(),
            source,
        })?;
    let mut names = BTreeSet::new();
    for param in &params {
        if let Err(fault) = check_identifier(&param.name, usize::MAX) {
            let reason = format!(
                "the trainable tensor \"{}\" has a name that is not an identifier: {fault}",
                param.name
            );
            return Err(contract(node, block, reason));
        }
        if !names.insert(param.name.as_str()) {
            let reason = format!("it declares the trainable tensor \"{}\" twice", param.name);
            return Err(contract(node, block, reason));
        }
    }
    Ok(params)
}

fn contract(node: &Node, block: &Block, reason: String) -> PlanError {
    PlanError::Contract {
        node: node.id.clone(),
        block: block.spec.id.to_string(),
        reason,
    }
}
