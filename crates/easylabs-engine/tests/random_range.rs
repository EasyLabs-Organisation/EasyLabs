//! Random numbers and starting values are finite: a draw that leaves the range of 32-bit
//! numbers is refused and leaves the generator as it was, and a trainable tensor whose
//! starting values would not be finite is refused when the session is made.

mod common;

use common::{Setup, mlp, node_after, tensor_ops::engine_ops};
use easylabs_api::{
    Block, BlockError, BlockFactory, BlockKind, BlockSpec, CheckCase, Distribution, ExampleInput,
    Forward, Init, InputSpec, Layer, Ops, OutputSpec, ParamDecl, ParamGroup, PortTypes, Tensors,
    port_type,
};
use easylabs_ir::{DType, DeviceChoice, Dim, PortRef, TensorType};
use std::collections::BTreeMap;

/// Normal distributions with finite mean and deviation of which about every third draw or
/// more passes the largest 32-bit number: 64 draws hold such a draw.
fn overflowing() -> Vec<(f32, f32)> {
    vec![
        (f32::MAX, f32::MAX),
        (0.0, f32::MAX),
        (-f32::MAX, f32::MAX),
        (f32::MAX, 1e38),
        (-f32::MAX, 1e38),
        (0.0, 3e38),
    ]
}

#[test]
fn a_draw_that_is_not_finite_is_refused_and_leaves_the_generator_as_it_was() {
    let shape = [64];
    for (mean, deviation) in overflowing() {
        let mut ops = engine_ops(5);
        let wild = Distribution::Normal { mean, deviation };
        let error = ops.random(wild, &shape).unwrap_err();
        assert_eq!(error.code(), "EL-API-006", "{mean} {deviation}: {error}");
        assert!(error.to_string().contains("finite"), "{error}");
        // The next draw is the one a fresh generator gives first.
        let tame = Distribution::Normal {
            mean: 0.0,
            deviation: 1.0,
        };
        let after = ops.random(tame, &shape).unwrap();
        let mut fresh = engine_ops(5);
        let first = fresh.random(tame, &shape).unwrap();
        assert_eq!(ops.read(after).unwrap(), fresh.read(first).unwrap());
    }
    // Large but finite draws are taken as they are.
    let mut ops = engine_ops(5);
    let wide = Distribution::Normal {
        mean: 0.0,
        deviation: 1e36,
    };
    let drawn = ops.random(wide, &shape).unwrap();
    assert!(
        ops.read(drawn)
            .unwrap()
            .iter()
            .all(|value| value.is_finite())
    );
}

/// A layer whose one trainable tensor starts as `init` says.
struct Started {
    init: Init,
}

impl Layer for Started {
    fn infer(&self, inputs: &PortTypes) -> Result<PortTypes, BlockError> {
        Ok(PortTypes::from([(
            "out".to_owned(),
            port_type(inputs, "x")?.clone(),
        )]))
    }

    fn declare_params(&self, _inputs: &PortTypes) -> Result<Vec<ParamDecl>, BlockError> {
        Ok(vec![ParamDecl {
            name: "scale".to_owned(),
            shape: vec![64],
            init: self.init,
            group: ParamGroup::Gain,
        }])
    }

    fn forward(&mut self, _ops: &mut dyn Ops, call: &Forward<'_>) -> Result<Tensors, BlockError> {
        Ok(Tensors::one("out", call.inputs.get("x")?))
    }
}

/// A block of the layer above, under the id `id`.
fn started(id: &'static str, init: Init) -> Block {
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
            inputs: vec![InputSpec::wired("x", "Any features.")],
            outputs: vec![OutputSpec::new("out", "The features as they came.")],
            ..BlockSpec::native(id, BlockKind::Layer, "Started", "Holds one tensor.")
        },
        example: CheckCase {
            inputs: BTreeMap::from([("x".to_owned(), features)]),
            ..CheckCase::default()
        },
        factory: BlockFactory::layer(move |_| Ok(Box::new(Started { init }))),
    }
}

/// The reference graph with a node of `id` between the embedding and the first linear
/// layer.
fn with_node(id: &'static str, init: Init) -> Setup {
    let mut graph = mlp();
    graph.nodes.push(node_after("odd", id, "emb", &[]));
    for node in &mut graph.nodes {
        if node.id.as_str() == "l1" {
            node.inputs.insert(
                "x".to_owned(),
                PortRef {
                    node: "odd".into(),
                    port: "out".to_owned(),
                },
            );
        }
    }
    let mut setup = Setup::new(graph);
    setup.registry.register(started(id, init)).unwrap();
    setup
}

#[test]
fn starting_values_that_are_not_finite_are_refused_when_the_session_is_made() {
    let refused = [
        Init::Normal {
            deviation: f32::MAX,
        },
        Init::Normal { deviation: 3e38 },
        Init::Normal {
            deviation: f32::INFINITY,
        },
        Init::Normal {
            deviation: f32::NAN,
        },
        Init::Uniform {
            bound: f32::INFINITY,
        },
        Init::Uniform { bound: f32::NAN },
        Init::Constant(f32::INFINITY),
        Init::Constant(f32::NEG_INFINITY),
        Init::Constant(f32::NAN),
        Init::Uniform { bound: 0.0 },
        Init::Uniform { bound: -1.0 },
        Init::Normal { deviation: -1.0 },
    ];
    for init in refused {
        let setup = with_node("test.started", init);
        let Err(error) = setup.compile(DeviceChoice::Cpu) else {
            panic!("{init:?} was taken");
        };
        let message = error.to_string();
        assert!(message.contains("odd/scale"), "{init:?}: {message}");
        assert!(message.contains("finite"), "{init:?}: {message}");
    }
    // Finite starting values, however large, are taken.
    for init in [
        Init::Constant(f32::MAX),
        Init::Uniform { bound: f32::MAX },
        Init::Normal { deviation: 1e36 },
    ] {
        with_node("test.started", init)
            .compile(DeviceChoice::Cpu)
            .unwrap_or_else(|error| panic!("{init:?}: {error}"));
    }
}
