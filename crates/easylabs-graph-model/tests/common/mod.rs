//! Shared fixtures: a small catalog of blocks, limits and a three-node graph.
#![allow(dead_code)]

pub mod editor;
pub mod space;

use easylabs_api::{BlockKind, BlockSpec, InputSpec, OutputSpec, ParamKind, ParamSpec};
use easylabs_graph_model::{CanvasPoint, GraphDoc, GraphLayout, PortCatalog};
use easylabs_ir::{BlockId, Graph, GraphLimits, Node, NodeId, ParamValue, PortRef};
use std::collections::BTreeMap;

pub fn limits() -> GraphLimits {
    GraphLimits {
        max_nodes: 64,
        max_inputs_per_node: 16,
        max_params_per_node: 16,
        max_outputs: 8,
        max_identifier_bytes: 64,
        max_text_bytes: 1024,
    }
}

pub fn specs() -> Vec<BlockSpec> {
    vec![
        BlockSpec {
            inputs: vec![InputSpec::fed("ids", "Token ids from the data.")],
            outputs: vec![OutputSpec::new("out", "The ids.")],
            ..BlockSpec::native("std.input_ids", BlockKind::Layer, "Input ids", "Reads ids.")
        },
        BlockSpec {
            params: vec![ParamSpec::required("dim", ParamKind::Int, "Width.")],
            inputs: vec![InputSpec::wired("x", "Ids.")],
            outputs: vec![OutputSpec::new("out", "Vectors.")],
            ..BlockSpec::native("std.embedding", BlockKind::Layer, "Embedding", "Looks up.")
        },
        BlockSpec {
            params: vec![ParamSpec::required("dim", ParamKind::Int, "Width.")],
            inputs: vec![InputSpec::wired("x", "Input.")],
            outputs: vec![OutputSpec::new("out", "Output.")],
            ..BlockSpec::native("std.linear", BlockKind::Layer, "Linear", "Multiplies.")
        },
        BlockSpec {
            inputs: vec![
                InputSpec::wired("a", "First."),
                InputSpec::wired("b", "Second."),
            ],
            outputs: vec![OutputSpec::new("out", "Sum.")],
            ..BlockSpec::native("std.add", BlockKind::Layer, "Add", "Adds.")
        },
        BlockSpec {
            inputs: vec![InputSpec::wired("x", "Input.")],
            outputs: vec![OutputSpec::new("out", "Output.")],
            ..BlockSpec::native("std.relu", BlockKind::Layer, "ReLU", "Clips.")
        },
    ]
}

pub fn catalog() -> PortCatalog {
    PortCatalog::from_specs(&specs())
}

pub fn port(node: &str, port: &str) -> PortRef {
    PortRef {
        node: NodeId::new(node),
        port: port.to_owned(),
    }
}

pub fn node(
    id: &str,
    block: &str,
    inputs: &[(&str, PortRef)],
    params: &[(&str, ParamValue)],
) -> Node {
    Node {
        id: NodeId::new(id),
        block: BlockId::new(block),
        inputs: inputs
            .iter()
            .map(|(name, source)| ((*name).to_owned(), source.clone()))
            .collect(),
        params: params
            .iter()
            .map(|(name, value)| ((*name).to_owned(), value.clone()))
            .collect(),
    }
}

/// A graph written as lines of `node: what it reads`, through its inputs `a`, `b` and so on.
/// `outputs` are what the model gives out. `node.port` is another output than `out`.
pub fn wired(lines: &[impl AsRef<str>], outputs: &[&str]) -> Graph {
    let source = |text: &str| match text.split_once('.') {
        Some((from, name)) => port(from, name),
        None => port(text, "out"),
    };
    let nodes = lines.iter().map(|line| {
        let (id, read) = line.as_ref().split_once(':').expect("a node and a colon");
        let names = ["a", "b", "c", "d"];
        let read = names.into_iter().zip(read.split_whitespace().map(source));
        node(id, "lab.any", &read.collect::<Vec<_>>(), &[])
    });
    Graph {
        schema_version: 1,
        name: "wired".to_owned(),
        nodes: nodes.collect(),
        outputs: outputs.iter().map(|text| source(text)).collect(),
    }
}

/// `input_ids_1 -> embedding_1 -> linear_1`, graph output `linear_1.out`.
pub fn sample_graph() -> Graph {
    Graph {
        schema_version: 1,
        name: "sample".to_owned(),
        nodes: vec![
            node("input_ids_1", "std.input_ids", &[], &[]),
            node(
                "embedding_1",
                "std.embedding",
                &[("x", port("input_ids_1", "out"))],
                &[("dim", ParamValue::Int(32))],
            ),
            node(
                "linear_1",
                "std.linear",
                &[("x", port("embedding_1", "out"))],
                &[("dim", ParamValue::Int(8))],
            ),
        ],
        outputs: vec![port("linear_1", "out")],
    }
}

pub fn layout_for(graph: &Graph) -> GraphLayout {
    let mut layout = GraphLayout::empty();
    for (index, node) in graph.nodes.iter().enumerate() {
        layout
            .positions
            .insert(node.id.clone(), [index as f32 * 200.0, 40.0]);
    }
    layout
}

pub fn doc_of(graph: Graph) -> GraphDoc {
    let layout = layout_for(&graph);
    let (doc, report) = GraphDoc::new(graph, layout).expect("a valid document");
    assert!(report.dropped.is_empty() && report.unplaced.is_empty());
    doc
}

pub fn sample_doc() -> GraphDoc {
    doc_of(sample_graph())
}

/// Everything that undo has to restore exactly.
#[derive(Debug, PartialEq)]
pub struct Snapshot {
    pub graph: Graph,
    pub fingerprint: String,
    pub layout: GraphLayout,
}

pub fn snapshot(doc: &GraphDoc) -> Snapshot {
    Snapshot {
        graph: doc.graph().clone(),
        fingerprint: doc.graph().fingerprint().expect("finite parameters"),
        layout: doc.layout().clone(),
    }
}

pub fn point(x: f32, y: f32) -> CanvasPoint {
    CanvasPoint::new(x, y)
}

pub fn params(entries: &[(&str, ParamValue)]) -> BTreeMap<String, ParamValue> {
    entries
        .iter()
        .map(|(name, value)| ((*name).to_owned(), value.clone()))
        .collect()
}
