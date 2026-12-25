//! Models that read numbers instead of token ids: a layer for tests that hands the batch
//! field `features` to the graph, and graphs and batches built on it.

use super::{Setup, block_use, node_after, values};
use easylabs_api::{
    Batch, Block, BlockError, BlockFactory, BlockKind, BlockSpec, CheckCase, ExampleInput, Forward,
    Generator, HostTensor, HostValues, InputSpec, Layer, Ops, OutputSpec, ParamDecl, PortTypes,
    Session, TARGET, Tensors, port_type,
};
use easylabs_ir::{DType, Dim, Graph, Node, ParamValue, PortRef, TensorType};
use std::collections::BTreeMap;

/// The id of the block.
pub const ID: &str = "test.features";
/// The batch field the block reads.
pub const FIELD: &str = "features";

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

/// The block, for a registry.
pub fn block() -> Block {
    let features = ExampleInput {
        tensor_type: TensorType {
            dtype: DType::F32,
            shape: vec![Dim::Fixed(2), Dim::Fixed(3)],
        },
        low: -1.0,
        high: 1.0,
    };
    Block {
        spec: BlockSpec {
            inputs: vec![InputSpec::fed(FIELD, "The numbers of the batch.")],
            outputs: vec![OutputSpec::new("out", "The same numbers.")],
            ..BlockSpec::native(
                ID,
                BlockKind::Layer,
                "Features",
                "Hands numbers of the batch to the graph.",
            )
        },
        example: CheckCase {
            inputs: BTreeMap::from([(FIELD.to_owned(), features)]),
            ..CheckCase::default()
        },
        factory: BlockFactory::layer(|_| Ok(Box::new(Features))),
    }
}

/// The type of the features of a batch: `[batch, width]`.
pub fn feature_type(width: usize) -> TensorType {
    TensorType {
        dtype: DType::F32,
        shape: vec![Dim::Symbol("batch".to_owned()), Dim::Fixed(width)],
    }
}

/// The type of the classes of a batch: `[batch]`.
pub fn class_type() -> TensorType {
    TensorType {
        dtype: DType::I64,
        shape: vec![Dim::Symbol("batch".to_owned())],
    }
}

/// A node of [`graph`]: its id, its block and its parameters.
pub type NodeSpec<'a> = (&'a str, &'a str, &'a [(&'a str, ParamValue)]);

/// A graph that reads features and computes the nodes `layers`, each after the one before;
/// the last one gives the scores of the classes.
pub fn graph(layers: &[NodeSpec<'_>]) -> Graph {
    let mut nodes = vec![Node {
        id: "x".into(),
        block: ID.into(),
        inputs: BTreeMap::new(),
        params: values(&[]),
    }];
    let mut from = "x".to_owned();
    for (id, block, params) in layers {
        nodes.push(node_after(id, block, &from, params));
        from = (*id).to_owned();
    }
    Graph {
        schema_version: 1,
        name: "features".to_owned(),
        nodes,
        outputs: vec![PortRef {
            node: from.as_str().into(),
            port: "out".to_owned(),
        }],
    }
}

/// The setup of a session for a graph of [`graph`] with `inputs` features: the block is
/// registered and the batch holds features and classes.
pub fn setup(graph: Graph, inputs: usize) -> Setup {
    let mut setup = Setup::new(graph);
    setup.registry.register(block()).unwrap();
    setup.batch = PortTypes::from([
        (FIELD.to_owned(), feature_type(inputs)),
        (TARGET.to_owned(), class_type()),
    ]);
    setup.loss = block_use("std.cross_entropy", &[]);
    setup
}

/// A batch of `rows` examples with `features` row by row and, if given, their classes.
pub fn batch(rows: usize, features: &[f32], classes: Option<&[i64]>) -> Batch {
    let width = features.len() / rows;
    let mut batch = Batch::from([(
        FIELD.to_owned(),
        HostTensor::f32(vec![rows, width], features.to_vec()).unwrap(),
    )]);
    if let Some(classes) = classes {
        batch.insert(
            TARGET.to_owned(),
            HostTensor::i64(vec![rows], classes.to_vec()).unwrap(),
        );
    }
    batch
}

/// `count` numbers drawn evenly from `[-1, 1)` from the generator `name` of `seed`.
pub fn uniform(seed: u64, name: &str, count: usize) -> Vec<f32> {
    let mut generator = Generator::for_name(seed, name);
    (0..count).map(|_| generator.uniform(-1.0, 1.0)).collect()
}

/// The scores a session gives for `rows` examples.
pub fn scores(session: &mut dyn Session, rows: usize, features: &[f32]) -> Vec<f32> {
    let report = session.eval(&batch(rows, features, None)).unwrap();
    match report.outputs[0].values() {
        HostValues::F32(values) => values.clone(),
        HostValues::I64(_) => panic!("scores are floating point numbers"),
    }
}
