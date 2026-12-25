//! Blocks as lists of ports: what the editor draws for a node.

use easylabs_api::{BlockSpec, InputSource};
use easylabs_ir::{BlockId, Graph, Node};
use std::{
    borrow::Cow,
    collections::{BTreeMap, HashSet},
    hash::{DefaultHasher, Hash, Hasher},
};

/// One input of a block as the editor shows it.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct InputPort {
    /// The name of the input.
    pub name: String,
    /// Whether the input is fed from the batch field of the same name. Such an input is not
    /// wired; the editor draws it as a square with the label "from the data: <field>".
    pub from_batch: bool,
}

/// The ports of a block, in the order the editor draws them.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct BlockPorts {
    /// The title of the block.
    pub title: String,
    /// The inputs, top to bottom.
    pub inputs: Vec<InputPort>,
    /// The names of the outputs, top to bottom.
    pub outputs: Vec<String>,
    /// Whether the ports come from the description of the block. `false` for a block that
    /// is not in the catalog: its ports are guessed from the graph, so that a broken graph
    /// stays visible.
    pub known: bool,
}

impl BlockPorts {
    /// The ports of a block as its description lists them.
    pub fn from_spec(spec: &BlockSpec) -> Self {
        Self {
            title: spec.title.clone(),
            inputs: spec
                .inputs
                .iter()
                .map(|input| InputPort {
                    name: input.name.clone(),
                    from_batch: input.source == InputSource::Batch,
                })
                .collect(),
            outputs: spec
                .outputs
                .iter()
                .map(|output| output.name.clone())
                .collect(),
            known: true,
        }
    }

    /// The ports of a node whose block is unknown: the inputs it wires and the outputs that
    /// other nodes or the graph outputs read from it. The title is the block id.
    pub fn inferred(node: &Node, graph: &Graph) -> Self {
        let mut outputs: Vec<String> = graph
            .nodes
            .iter()
            .flat_map(|other| other.inputs.values())
            .chain(&graph.outputs)
            .filter(|source| source.node == node.id)
            .map(|source| source.port.clone())
            .collect();
        outputs.sort();
        outputs.dedup();
        Self {
            title: node.block.to_string(),
            inputs: node
                .inputs
                .keys()
                .map(|name| InputPort {
                    name: name.clone(),
                    from_batch: false,
                })
                .collect(),
            outputs,
            known: false,
        }
    }

    /// The input with this name.
    pub fn input(&self, name: &str) -> Option<&InputPort> {
        self.inputs.iter().find(|input| input.name == name)
    }

    /// Whether there is an output with this name.
    pub fn has_output(&self, name: &str) -> bool {
        self.outputs.iter().any(|output| output == name)
    }
}

/// The ports of every block the editor knows, by block id.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PortCatalog {
    blocks: BTreeMap<BlockId, BlockPorts>,
}

impl PortCatalog {
    /// A catalog without blocks.
    pub fn new() -> Self {
        Self::default()
    }

    /// The catalog of the layer blocks among `specs`. Blocks of other kinds have no ports
    /// and are not nodes of a model graph, so they are left out.
    pub fn from_specs<'a>(specs: impl IntoIterator<Item = &'a BlockSpec>) -> Self {
        let blocks = specs
            .into_iter()
            .filter(|spec| spec.kind == easylabs_api::BlockKind::Layer)
            .map(|spec| (spec.id.clone(), BlockPorts::from_spec(spec)))
            .collect();
        Self { blocks }
    }

    /// Adds or replaces the ports of one block.
    pub fn insert(&mut self, block: BlockId, ports: BlockPorts) {
        self.blocks.insert(block, ports);
    }

    /// Calls `block` by `title`, if it is known: the nodes of the graph then have the title
    /// the block has in the language of the editor.
    pub fn set_title(&mut self, block: &BlockId, title: String) {
        if let Some(ports) = self.blocks.get_mut(block) {
            ports.title = title;
        }
    }

    /// The ports of a block, if it is known.
    pub fn get(&self, block: &BlockId) -> Option<&BlockPorts> {
        self.blocks.get(block)
    }

    /// The title of `node`: that of its block, or the id of a block that is not known.
    pub fn title_of<'a>(&'a self, node: &'a Node) -> &'a str {
        let ports = self.blocks.get(&node.block);
        ports.map_or(node.block.as_str(), |ports| ports.title.as_str())
    }

    /// The titles several nodes of `graph` have. Such a title alone does not say which of them
    /// is meant; with the id of the node behind it, it does.
    pub fn shared_titles<'a>(&'a self, graph: &'a Graph) -> HashSet<&'a str> {
        let mut seen = HashSet::new();
        let titles = graph.nodes.iter().map(|node| self.title_of(node));
        titles.filter(|title| !seen.insert(*title)).collect()
    }

    /// A number that another catalog has only if its blocks have the same ports and titles.
    /// What was drawn, measured or described from a catalog holds as long as this number.
    pub fn stamp(&self) -> u64 {
        let mut hasher = DefaultHasher::new();
        self.blocks.hash(&mut hasher);
        hasher.finish()
    }

    /// Every block with its ports, by id.
    pub fn blocks(&self) -> impl Iterator<Item = (&BlockId, &BlockPorts)> {
        self.blocks.iter()
    }

    /// The number of blocks.
    pub fn len(&self) -> usize {
        self.blocks.len()
    }

    /// Whether the catalog holds no block.
    pub fn is_empty(&self) -> bool {
        self.blocks.is_empty()
    }

    /// The ports the editor draws for `node`.
    ///
    /// For a known block these are its ports, followed by every input the node wires that
    /// the block does not have (so that the wire stays visible and its problem has a
    /// place). For an unknown block they are [`BlockPorts::inferred`].
    pub fn ports_of<'a>(&'a self, node: &Node, graph: &Graph) -> Cow<'a, BlockPorts> {
        let Some(ports) = self.blocks.get(&node.block) else {
            return Cow::Owned(BlockPorts::inferred(node, graph));
        };
        let extra: Vec<&String> = node
            .inputs
            .keys()
            .filter(|name| ports.input(name).is_none())
            .collect();
        if extra.is_empty() {
            return Cow::Borrowed(ports);
        }
        let mut ports = ports.clone();
        ports.inputs.extend(extra.into_iter().map(|name| InputPort {
            name: name.clone(),
            from_batch: false,
        }));
        Cow::Owned(ports)
    }
}
