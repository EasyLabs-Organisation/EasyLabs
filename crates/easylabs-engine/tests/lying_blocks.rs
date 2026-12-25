//! Blocks that break their own announcements while they compute: a layer that returns
//! another shape, a loss that is not one number, an optimizer that returns another shape.
//! Each is caught with its node or its place in the recipe, and the session stays at step
//! 0.

mod common;

use common::{Setup, block_use, mlp, node_after};
use easylabs_ir::{Graph, PortRef};

fn out_of(node: &str) -> PortRef {
    PortRef {
        node: node.into(),
        port: "out".to_owned(),
    }
}

/// Blocks that break their own announcements while they compute.
mod liars {
    use easylabs_api::{
        Block, BlockError, BlockFactory, BlockKind, BlockSpec, CheckCase, Forward, InputSpec,
        Layer, Loss, Ops, Optimizer, OutputSpec, ParamDecl, ParamStep, PortTypes, StepInfo,
        TensorHandle, Tensors, port_type,
    };
    use easylabs_ir::TensorType;

    /// Announces the shape of its input and returns it without its last sequence.
    struct ShortLayer;

    impl Layer for ShortLayer {
        fn infer(&self, inputs: &PortTypes) -> Result<PortTypes, BlockError> {
            Ok(PortTypes::from([(
                "out".to_owned(),
                port_type(inputs, "x")?.clone(),
            )]))
        }

        fn declare_params(&self, _inputs: &PortTypes) -> Result<Vec<ParamDecl>, BlockError> {
            Ok(Vec::new())
        }

        fn forward(
            &mut self,
            ops: &mut dyn Ops,
            call: &Forward<'_>,
        ) -> Result<Tensors, BlockError> {
            let input = call.inputs.get("x")?;
            let sequences = ops.shape(input)?[0];
            Ok(Tensors::one("out", ops.slice(input, 0, 0, sequences - 1)?))
        }
    }

    /// Returns one number per sequence where a loss is one number.
    struct ManyLosses;

    impl Loss for ManyLosses {
        fn accepts(&self, _: &TensorType, _: &TensorType) -> Result<(), BlockError> {
            Ok(())
        }

        fn loss(
            &mut self,
            ops: &mut dyn Ops,
            prediction: TensorHandle,
            _target: TensorHandle,
        ) -> Result<TensorHandle, BlockError> {
            let per_position = ops.mean_axis(prediction, 2)?;
            Ok(ops.mean_axis(per_position, 1)?)
        }
    }

    /// Returns the sum of a tensor where its new values are due.
    struct Collapsing;

    impl Optimizer for Collapsing {
        fn step(
            &mut self,
            ops: &mut dyn Ops,
            param: &ParamStep<'_>,
            _info: &StepInfo,
        ) -> Result<TensorHandle, BlockError> {
            Ok(ops.sum(param.value)?)
        }
    }

    /// The three blocks, for a registry. Their examples are never run.
    pub fn blocks() -> Vec<Block> {
        let layer = Block {
            spec: BlockSpec {
                inputs: vec![InputSpec::wired("x", "Any features.")],
                outputs: vec![OutputSpec::new("out", "Not what was announced.")],
                ..BlockSpec::native("test.short", BlockKind::Layer, "Short", "Drops a sequence.")
            },
            example: CheckCase::default(),
            factory: BlockFactory::layer(|_| Ok(Box::new(ShortLayer))),
        };
        let loss = Block {
            spec: BlockSpec::native("test.many", BlockKind::Loss, "Many", "Too many numbers."),
            example: CheckCase::default(),
            factory: BlockFactory::loss(|_| Ok(Box::new(ManyLosses))),
        };
        let optimizer = Block {
            spec: BlockSpec::native(
                "test.collapsing",
                BlockKind::Optimizer,
                "Collapsing",
                "Returns one number per tensor.",
            ),
            example: CheckCase::default(),
            factory: BlockFactory::optimizer(|_| Ok(Box::new(Collapsing))),
        };
        vec![layer, loss, optimizer]
    }
}

/// The code and the message of the error that ends the first training step of `setup`.
/// The session has to stand at step 0 afterwards.
fn first_step_error(setup: &Setup) -> (&'static str, String) {
    let mut session = setup.cpu();
    let error = session
        .train_step(&common::Task::new(setup.seed).next_batch())
        .unwrap_err();
    assert_eq!(session.steps_done(), 0);
    (error.code(), error.to_string())
}

fn with_liars(graph: Graph) -> Setup {
    let mut setup = Setup::new(graph);
    for block in liars::blocks() {
        setup.registry.register(block).unwrap();
    }
    setup
}

#[test]
fn a_layer_that_returns_something_else_than_it_announced_names_its_node() {
    let mut graph = mlp();
    graph.nodes.push(node_after("cut", "test.short", "l2", &[]));
    for node in &mut graph.nodes {
        if node.id.as_str() == "out" {
            node.inputs.insert("x".to_owned(), out_of("cut"));
        }
    }
    let (code, message) = first_step_error(&with_liars(graph));
    assert_eq!(code, "EL-API-403");
    assert!(message.starts_with("node \"cut\": "), "{message}");
    assert!(
        message.contains("announced the output \"out\" as f32[batch, seq, 32]"),
        "{message}"
    );
    assert!(message.contains("shape [7, 16, 32]"), "{message}");
    assert!(
        message.contains("\"batch\" is 8 in one place and 7 in another"),
        "{message}"
    );
}

#[test]
fn a_loss_that_is_not_one_number_is_refused_with_its_place() {
    let mut setup = with_liars(mlp());
    setup.loss = block_use("test.many", &[]);
    let (code, message) = first_step_error(&setup);
    assert_eq!(code, "EL-API-403");
    assert!(message.starts_with("the loss of the recipe: "), "{message}");
    assert!(message.contains("shape [8, 1, 1]"), "{message}");
}

#[test]
fn an_optimizer_that_returns_another_shape_is_refused_with_its_place() {
    let mut setup = with_liars(mlp());
    setup.optimizer = block_use("test.collapsing", &[]);
    let (code, message) = first_step_error(&setup);
    assert_eq!(code, "EL-API-403");
    assert!(
        message.starts_with("the optimizer of the recipe: "),
        "{message}"
    );
    assert!(message.contains("\"emb/weight\""), "{message}");
    assert!(message.contains("shape [32, 32]"), "{message}");
}
