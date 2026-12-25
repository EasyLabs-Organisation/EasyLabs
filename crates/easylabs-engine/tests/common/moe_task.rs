//! A task for a mixture of experts and the graphs that learn it.
//!
//! Every example is of one of [`KINDS`] kinds. Its features are the kind as a one-hot code
//! followed by [`KINDS`] numbers drawn evenly from -1 to 1; the answer is whether the
//! number that belongs to the kind is above zero. So each kind needs another number to be
//! decided, and a single linear layer, whose slopes are the same for every kind, cannot
//! choose the number by the kind.

use super::{Setup, block_use, named};
use easylabs_api::{
    Batch, Block, BlockError, BlockFactory, BlockKind, BlockSpec, CheckCase, ExampleInput, Forward,
    Generator, HostTensor, InputSpec, Layer, Ops, OutputSpec, ParamDecl, PortTypes, TARGET,
    Tensors, port_type,
};
use easylabs_ir::{DType, Dim, Graph, ParamValue, TensorType};
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// The number of kinds of examples.
pub const KINDS: usize = 3;
/// The number of features of an example: the one-hot kind and one number per kind.
pub const FEATURES: usize = 2 * KINDS;
/// The batch field the features are read from.
pub const FIELD: &str = "features";
/// The id of the block that reads the features from the batch.
pub const SOURCE: &str = "test.features";

/// Hands the features of the batch to the graph.
struct Features;

impl Layer for Features {
    fn infer(&self, inputs: &PortTypes) -> Result<PortTypes, BlockError> {
        Ok(PortTypes::from([(
            "out".to_owned(),
            port_type(inputs, FIELD)?.clone(),
        )]))
    }

    fn declare_params(&self, _inputs: &PortTypes) -> Result<Vec<ParamDecl>, BlockError> {
        Ok(Vec::new())
    }

    fn forward(&mut self, _ops: &mut dyn Ops, call: &Forward<'_>) -> Result<Tensors, BlockError> {
        Ok(Tensors::one("out", call.inputs.get(FIELD)?))
    }
}

/// The type of the features of a batch: `[batch, FEATURES]`.
pub fn features_type() -> TensorType {
    TensorType {
        dtype: DType::F32,
        shape: vec![named("batch"), Dim::Fixed(FEATURES)],
    }
}

/// The block that reads the features, for a registry.
pub fn source_block() -> Block {
    Block {
        spec: BlockSpec {
            inputs: vec![InputSpec::fed(FIELD, "The features of the batch.")],
            outputs: vec![OutputSpec::new("out", "The features, unchanged.")],
            ..BlockSpec::native(SOURCE, BlockKind::Layer, "Features", "Reads features.")
        },
        example: CheckCase {
            inputs: BTreeMap::from([(
                FIELD.to_owned(),
                ExampleInput {
                    tensor_type: TensorType {
                        dtype: DType::F32,
                        shape: vec![Dim::Fixed(2), Dim::Fixed(FEATURES)],
                    },
                    low: -1.0,
                    high: 1.0,
                },
            )]),
            ..CheckCase::default()
        },
        factory: BlockFactory::layer(|_| Ok(Box::new(Features))),
    }
}

/// One example of the task.
#[derive(Clone, Debug)]
pub struct Example {
    pub kind: usize,
    pub features: [f32; FEATURES],
    pub label: i64,
}

/// `count` examples, the kinds taking turns, drawn from the generator `name` of `seed`.
pub fn examples(seed: u64, name: &str, count: usize) -> Vec<Example> {
    let mut generator = Generator::for_name(seed, name);
    (0..count)
        .map(|place| {
            let kind = place % KINDS;
            let mut features = [0.0; FEATURES];
            features[kind] = 1.0;
            for number in &mut features[KINDS..] {
                *number = generator.uniform(-1.0, 1.0);
            }
            let label = i64::from(features[KINDS + kind] > 0.0);
            Example {
                kind,
                features,
                label,
            }
        })
        .collect()
}

/// The examples as a batch: the features and the answers as targets.
pub fn batch(examples: &[Example]) -> Batch {
    let features: Vec<f32> = examples
        .iter()
        .flat_map(|example| example.features)
        .collect();
    let labels: Vec<i64> = examples.iter().map(|example| example.label).collect();
    Batch::from([
        (
            FIELD.to_owned(),
            HostTensor::f32(vec![examples.len(), FEATURES], features).unwrap(),
        ),
        (
            TARGET.to_owned(),
            HostTensor::i64(vec![examples.len()], labels).unwrap(),
        ),
    ])
}

fn wire(node: &str) -> Value {
    json!({ "node": node, "port": "out" })
}

fn graph(name: &str, nodes: Vec<Value>, outputs: Vec<Value>) -> Graph {
    let file = json!({ "schema_version": 1, "name": name, "nodes": nodes, "outputs": outputs });
    Graph::from_json(&serde_json::to_vec(&file).unwrap()).unwrap()
}

/// A mixture of `experts` linear experts with a router that keeps `top_k` of them. The
/// first output is the scores of the two answers, the second the weights of the router.
pub fn mixture(experts: usize, top_k: usize, renormalize: bool) -> Graph {
    let mut nodes = vec![
        json!({ "id": "in", "block": SOURCE }),
        json!({ "id": "router", "block": "std.moe_router", "inputs": { "x": wire("in") },
                "params": { "experts": experts, "top_k": top_k, "renormalize": renormalize } }),
    ];
    for expert in 1..=experts {
        nodes.push(
            json!({ "id": format!("expert{expert}"), "block": "std.linear",
                           "inputs": { "x": wire("in") }, "params": { "width": 2 } }),
        );
        nodes.push(
            json!({ "id": format!("scale{expert}"), "block": "std.moe_scale",
                           "inputs": { "x": wire(&format!("expert{expert}")),
                                       "weights": wire("router") },
                           "params": { "expert": expert } }),
        );
    }
    let mut last = "scale1".to_owned();
    for expert in 2..=experts {
        let sum = format!("sum{expert}");
        nodes.push(json!({ "id": sum, "block": "std.add",
                           "inputs": { "a": wire(&last), "b": wire(&format!("scale{expert}")) } }));
        last = sum;
    }
    graph("mixture", nodes, vec![wire(&last), wire("router")])
}

/// One linear expert alone, of the size of each expert of [`mixture`].
pub fn single_expert() -> Graph {
    graph(
        "single-expert",
        vec![
            json!({ "id": "in", "block": SOURCE }),
            json!({ "id": "expert", "block": "std.linear", "inputs": { "x": wire("in") },
                    "params": { "width": 2 } }),
        ],
        vec![wire("expert")],
    )
}

/// A dense model: a hidden layer of `hidden` features with GELU, then the scores.
pub fn dense(hidden: usize) -> Graph {
    graph(
        "dense",
        vec![
            json!({ "id": "in", "block": SOURCE }),
            json!({ "id": "wide", "block": "std.linear", "inputs": { "x": wire("in") },
                    "params": { "width": hidden } }),
            json!({ "id": "bend", "block": "std.gelu", "inputs": { "x": wire("wide") } }),
            json!({ "id": "out", "block": "std.linear", "inputs": { "x": wire("bend") },
                    "params": { "width": 2 } }),
        ],
        vec![wire("out")],
    )
}

/// The setup for `graph` on the task: AdamW with a constant learning rate of `rate`,
/// `steps` steps and the seed `seed`.
pub fn setup(graph: Graph, seed: u64, steps: u64, rate: f64) -> Setup {
    let mut setup = Setup::new(graph);
    setup.registry.register(source_block()).unwrap();
    setup.batch = PortTypes::from([
        (FIELD.to_owned(), features_type()),
        (
            TARGET.to_owned(),
            TensorType {
                dtype: DType::I64,
                shape: vec![named("batch")],
            },
        ),
    ]);
    setup.optimizer = block_use("std.adamw", &[]);
    setup.schedule = block_use("std.constant", &[("lr", ParamValue::Float(rate))]);
    setup.total_steps = steps;
    setup.seed = seed;
    setup
}
