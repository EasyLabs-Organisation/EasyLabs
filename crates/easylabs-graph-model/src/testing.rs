//! Helpers for tests and measurements (feature `testing`): synthetic graphs of any size,
//! random edits, and counters of copies out of the document.

use crate::{
    BlockPorts, CanvasPoint, Edit, EditLabel, GraphDoc, GraphLayout, InputPort, PortCatalog,
    WireEnd,
};
use easylabs_api::Generator;
use easylabs_ir::{BlockId, Graph, GraphLimits, Node, NodeId, ParamValue, PortRef};
use std::collections::{BTreeMap, BTreeSet};

/// The block of the first node of a synthetic graph: one input from the data, one output.
pub const SOURCE_BLOCK: &str = "synthetic.source";
/// The block of every other node of a synthetic graph: `fan_in` wired inputs, one output.
pub const MIX_BLOCK: &str = "synthetic.mix";
/// A block with one wired input and two outputs, for random edits.
pub const SPLIT_BLOCK: &str = "synthetic.split";

/// A synthetic graph with the catalog of its blocks and a layout in a grid.
#[derive(Debug, Clone)]
pub struct SyntheticGraph {
    /// The graph: node `node_0` of [`SOURCE_BLOCK`], then `node_1`, … of [`MIX_BLOCK`].
    pub graph: Graph,
    /// The ports of [`SOURCE_BLOCK`], [`MIX_BLOCK`] and [`SPLIT_BLOCK`].
    pub catalog: PortCatalog,
    /// A place for every node, in a square grid in list order.
    pub layout: GraphLayout,
}

/// A graph with `nodes` nodes that is the same for the same arguments.
///
/// Node `i > 0` wires each of its `fan_in` inputs to one of the up to 16 nodes before it,
/// chosen by `seed`, so wires are mostly short, as in a real model. The graph output reads
/// the last node. Every node has the parameter `scale`.
pub fn synthetic_graph(nodes: usize, fan_in: usize, seed: u64) -> SyntheticGraph {
    let mut generator = Generator::new(seed);
    let inputs: Vec<String> = (0..fan_in).map(|input| format!("in{input}")).collect();
    let mut graph = Graph {
        schema_version: easylabs_ir::SCHEMA_VERSION,
        name: "synthetic".to_owned(),
        nodes: Vec::with_capacity(nodes),
        outputs: Vec::new(),
    };
    for index in 0..nodes {
        let mut node = Node {
            id: synthetic_id(index),
            block: BlockId::new(if index == 0 { SOURCE_BLOCK } else { MIX_BLOCK }),
            inputs: BTreeMap::new(),
            params: BTreeMap::from([("scale".to_owned(), ParamValue::Int(index as i64))]),
        };
        if index > 0 {
            for input in &inputs {
                let back = pick(&mut generator, index.min(16)) + 1;
                let source = PortRef {
                    node: synthetic_id(index - back),
                    port: "out".to_owned(),
                };
                node.inputs.insert(input.clone(), source);
            }
        }
        graph.nodes.push(node);
    }
    if let Some(last) = graph.nodes.last() {
        graph.outputs.push(PortRef {
            node: last.id.clone(),
            port: "out".to_owned(),
        });
    }
    let columns = (nodes as f64).sqrt().ceil().max(1.0) as usize;
    let row_height = 80.0 + 24.0 * fan_in.max(1) as f32;
    let mut layout = GraphLayout::empty();
    for (index, node) in graph.nodes.iter().enumerate() {
        let place = [
            (index % columns) as f32 * 240.0,
            (index / columns) as f32 * row_height,
        ];
        layout.positions.insert(node.id.clone(), place);
    }
    SyntheticGraph {
        graph,
        catalog: synthetic_catalog(&inputs),
        layout,
    }
}

/// How the nodes of a [`shaped_graph`] are wired.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GraphShape {
    /// One long chain: every node reads the one before it.
    Chain,
    /// [`WIDE_LANES`] chains side by side: every node reads the node [`WIDE_LANES`] places
    /// before it, so every layer is [`WIDE_LANES`] nodes tall.
    Wide,
    /// Densely wired: every node reads four of the up to 16 nodes before it, as
    /// [`synthetic_graph`] with a fan-in of 4.
    Dense,
}

/// The number of parallel chains of [`GraphShape::Wide`].
pub const WIDE_LANES: usize = 32;

impl GraphShape {
    /// Every shape, in the order the measurements list them.
    pub const ALL: [GraphShape; 3] = [Self::Chain, Self::Wide, Self::Dense];

    /// A short name for reports.
    pub fn name(self) -> &'static str {
        match self {
            Self::Chain => "chain",
            Self::Wide => "wide",
            Self::Dense => "dense",
        }
    }
}

/// A graph with `nodes` nodes wired as `shape`, the same for the same arguments; places in
/// a square grid as with [`synthetic_graph`]. Measurements place it with
/// [`auto_layout`](crate::auto_layout) to get realistic wires.
pub fn shaped_graph(shape: GraphShape, nodes: usize, seed: u64) -> SyntheticGraph {
    match shape {
        GraphShape::Dense => synthetic_graph(nodes, 4, seed),
        GraphShape::Chain | GraphShape::Wide => {
            let mut built = synthetic_graph(nodes, 1, seed);
            let lanes = if shape == GraphShape::Chain {
                1
            } else {
                WIDE_LANES
            };
            for (index, node) in built.graph.nodes.iter_mut().enumerate() {
                node.inputs.clear();
                if index >= lanes {
                    node.inputs.insert(
                        "in0".to_owned(),
                        PortRef {
                            node: synthetic_id(index - lanes),
                            port: "out".to_owned(),
                        },
                    );
                } else {
                    node.block = BlockId::new(SOURCE_BLOCK);
                }
            }
            built
        }
    }
}

fn synthetic_id(index: usize) -> NodeId {
    NodeId::new(format!("node_{index}"))
}

fn synthetic_catalog(inputs: &[String]) -> PortCatalog {
    let wired = |name: &str| InputPort {
        name: name.to_owned(),
        from_batch: false,
    };
    let mut catalog = PortCatalog::new();
    catalog.insert(
        BlockId::new(SOURCE_BLOCK),
        BlockPorts {
            title: "Source".to_owned(),
            inputs: vec![InputPort {
                name: "x".to_owned(),
                from_batch: true,
            }],
            outputs: vec!["out".to_owned()],
            known: true,
        },
    );
    catalog.insert(
        BlockId::new(MIX_BLOCK),
        BlockPorts {
            title: "Mix".to_owned(),
            inputs: inputs.iter().map(|name| wired(name)).collect(),
            outputs: vec!["out".to_owned()],
            known: true,
        },
    );
    catalog.insert(
        BlockId::new(SPLIT_BLOCK),
        BlockPorts {
            title: "Split".to_owned(),
            inputs: vec![wired("in0")],
            outputs: vec!["out".to_owned(), "aux".to_owned()],
            known: true,
        },
    );
    catalog
}

/// A number in `0..count`; `count` must not be 0.
fn pick(generator: &mut Generator, count: usize) -> usize {
    (generator.next_u64() % count.max(1) as u64) as usize
}

/// One random edit that fits `doc`, with its label, or `None` if the drawn kind of edit
/// does not fit (for example "disconnect" in a graph without wires). Covers every kind of
/// [`Edit`]: add, remove (one to three nodes), connect (also graph outputs), disconnect,
/// move, set and remove parameters, rename, replace block, add and remove graph outputs.
///
/// Wires may form cycles: the document allows a broken graph, and undo must restore it
/// as well.
pub fn random_edit(
    doc: &GraphDoc,
    catalog: &PortCatalog,
    generator: &mut Generator,
    limits: &GraphLimits,
) -> Option<(Edit, EditLabel)> {
    let nodes = &doc.graph().nodes;
    let random_node = |generator: &mut Generator| -> Option<&Node> {
        (!nodes.is_empty()).then(|| &nodes[pick(generator, nodes.len())])
    };
    let random_point = |generator: &mut Generator| {
        CanvasPoint::new(
            generator.uniform(-2000.0, 2000.0),
            generator.uniform(-2000.0, 2000.0),
        )
    };
    let random_output = |generator: &mut Generator, node: &Node| -> Option<PortRef> {
        let ports = catalog.ports_of(node, doc.graph());
        (!ports.outputs.is_empty()).then(|| PortRef {
            node: node.id.clone(),
            port: ports.outputs[pick(generator, ports.outputs.len())].clone(),
        })
    };
    match generator.next_u64() % 11 {
        0 => {
            let blocks: Vec<&BlockId> = catalog.blocks().map(|(id, _)| id).collect();
            let block = (*blocks.get(pick(generator, blocks.len()))?).clone();
            let at = random_point(generator);
            let edit = doc.plan_add_node(&block, at, limits).ok()?;
            Some((edit, EditLabel::AddNode { block }))
        }
        1 => {
            let count = pick(generator, 3) + 1;
            let set: BTreeSet<NodeId> = (0..count)
                .filter_map(|_| random_node(generator).map(|node| node.id.clone()))
                .collect();
            if set.is_empty() {
                return None;
            }
            let count = set.len();
            Some((
                doc.plan_remove(&set).ok()?,
                EditLabel::RemoveNodes { count },
            ))
        }
        2 => {
            let source = random_node(generator)?;
            let target = random_node(generator)?;
            if source.id == target.id {
                return None;
            }
            let from = random_output(generator, source)?;
            let ports = catalog.ports_of(target, doc.graph());
            let wired: Vec<&InputPort> = ports
                .inputs
                .iter()
                .filter(|port| !port.from_batch)
                .collect();
            let input = wired.get(pick(generator, wired.len()))?.name.clone();
            let to = WireEnd::Input {
                node: target.id.clone(),
                input,
            };
            Some((doc.plan_connect(from, to).ok()?, EditLabel::Connect))
        }
        3 => {
            let wires = doc.wires();
            let wire = wires.get(pick(generator, wires.len()))?;
            Some((doc.plan_disconnect(&wire.id.0).ok()?, EditLabel::Disconnect))
        }
        4 => {
            let count = pick(generator, 3) + 1;
            let mut targets: BTreeMap<NodeId, CanvasPoint> = BTreeMap::new();
            for _ in 0..count {
                let node = random_node(generator)?;
                targets.insert(node.id.clone(), random_point(generator));
            }
            let targets: Vec<(NodeId, CanvasPoint)> = targets.into_iter().collect();
            let count = targets.len();
            Some((
                doc.plan_move(&targets).ok()?,
                EditLabel::MoveNodes { count },
            ))
        }
        5 => {
            let node = random_node(generator)?;
            let name = ["scale", "mode", "flag"][pick(generator, 3)];
            let value = match pick(generator, 5) {
                0 => None,
                1 => Some(ParamValue::Int(generator.next_u64() as i64 % 1000)),
                2 => Some(ParamValue::Float(f64::from(generator.unit()))),
                3 => Some(ParamValue::Bool(generator.next_u64().is_multiple_of(2))),
                _ => Some(ParamValue::Text(format!("t{}", generator.next_u64() % 100))),
            };
            let edit = doc.plan_set_param(&node.id, name, value).ok()?;
            Some((
                edit,
                EditLabel::SetParam {
                    name: name.to_owned(),
                },
            ))
        }
        6 => {
            let node = random_node(generator)?;
            let to = NodeId::new(format!("renamed_{}", generator.next_u64() % 1_000_000));
            Some((
                doc.plan_rename(&node.id, &to, limits).ok()?,
                EditLabel::RenameNode,
            ))
        }
        7 => {
            let node = random_node(generator)?;
            let blocks: Vec<&BlockId> = catalog.blocks().map(|(id, _)| id).collect();
            let block = (*blocks.get(pick(generator, blocks.len()))?).clone();
            let params = BTreeMap::from([(
                "scale".to_owned(),
                ParamValue::Float(f64::from(generator.unit())),
            )]);
            let edit = doc
                .plan_replace_block(&node.id, block, params, catalog)
                .ok()?;
            Some((edit, EditLabel::ReplaceBlock))
        }
        8 => {
            let node = random_node(generator)?;
            let from = random_output(generator, node)?;
            Some((
                doc.plan_add_output(from, limits).ok()?,
                EditLabel::AddOutput,
            ))
        }
        9 => {
            let count = doc.graph().outputs.len();
            if count == 0 {
                return None;
            }
            let edit = doc.plan_remove_output(pick(generator, count)).ok()?;
            Some((edit, EditLabel::RemoveOutput))
        }
        _ => {
            let node = random_node(generator)?;
            let from = random_output(generator, node)?;
            let position = pick(generator, doc.graph().outputs.len() + 1);
            let to = WireEnd::GraphOutput { position };
            Some((doc.plan_connect(from, to).ok()?, EditLabel::Connect))
        }
    }
}

/// How many whole graphs the code of this crate has copied on this thread so far (for
/// example by cloning a [`GraphDoc`]).
pub fn graph_copies() -> u64 {
    crate::copy_count::graphs()
}

/// How many nodes the code of this crate has copied out of a document on this thread so
/// far (for example into an [`Edit::RemoveNode`]).
pub fn node_copies() -> u64 {
    crate::copy_count::nodes()
}
