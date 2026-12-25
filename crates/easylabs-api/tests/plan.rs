//! Checking a graph against a registry: every fault names its node and has a code.

mod common;

use common::{floats, learning_limits, named, registry, values, whole_numbers};
use easylabs_api::{
    BlockError, BlockKind, Feed, GraphSurvey, ParamKind, PlanError, PlannedNode, PortTypes,
    UseError, parameter_name, plan_graph, survey_graph,
};
use easylabs_ir::{BlockId, Dim, Graph, Limits, Node, NodeId, ParamValue, PortRef, SCHEMA_VERSION};

fn port(node: &str, port: &str) -> PortRef {
    PortRef {
        node: NodeId::new(node),
        port: port.to_owned(),
    }
}

fn node(id: &str, block: &str, inputs: &[(&str, PortRef)], params: &[(&str, ParamValue)]) -> Node {
    Node {
        id: NodeId::new(id),
        block: BlockId::new(block),
        inputs: inputs
            .iter()
            .map(|(name, source)| ((*name).to_owned(), source.clone()))
            .collect(),
        params: values(params),
    }
}

fn dims(vocab: i64, dim: i64) -> [(&'static str, ParamValue); 2] {
    [
        ("vocab", ParamValue::Int(vocab)),
        ("dim", ParamValue::Int(dim)),
    ]
}

/// ids -> embedding -> scale, and a residual sum of embedding and scale.
fn model() -> Graph {
    Graph {
        schema_version: SCHEMA_VERSION,
        name: "model".to_owned(),
        nodes: vec![
            node("ids", "test.ids", &[], &[]),
            node(
                "emb",
                "test.embedding",
                &[("ids", port("ids", "out"))],
                &dims(8, 4),
            ),
            node(
                "scale",
                "test.scale",
                &[("x", port("emb", "out"))],
                &[("width", ParamValue::Int(4))],
            ),
            node(
                "sum",
                "test.add",
                &[("a", port("emb", "out")), ("b", port("scale", "out"))],
                &[],
            ),
        ],
        outputs: vec![port("sum", "out")],
    }
}

fn batch() -> PortTypes {
    PortTypes::from([(
        "ids".to_owned(),
        whole_numbers(&[named("batch"), named("seq")]),
    )])
}

fn plan_error(graph: &Graph) -> PlanError {
    plan_graph(graph, &registry(), &learning_limits(), &batch()).unwrap_err()
}

/// `model` with one node changed.
fn model_with(id: &str, change: impl FnOnce(&mut Node)) -> Graph {
    let mut graph = model();
    let node = graph
        .nodes
        .iter_mut()
        .find(|node| node.id.as_str() == id)
        .unwrap();
    change(node);
    graph
}

#[test]
fn a_sound_graph_becomes_a_plan_with_types_and_trainable_tensors() {
    let plan = plan_graph(&model(), &registry(), &learning_limits(), &batch()).unwrap();

    let order: Vec<&str> = plan.nodes.iter().map(|node| node.id.as_str()).collect();
    assert_eq!(order, ["ids", "emb", "scale", "sum"]);
    assert_eq!(plan.outputs, [port("sum", "out")]);
    let hidden = floats(&[named("batch"), named("seq"), Dim::Fixed(4)]);
    assert_eq!(plan.output_types, std::slice::from_ref(&hidden));
    assert_eq!(plan.batch_fields.iter().collect::<Vec<_>>(), ["ids"]);
    assert_eq!(plan.parameter_count, 8 * 4 + 4);

    let ids = &plan.nodes[0];
    assert_eq!(ids.feeds["ids"], Feed::Batch("ids".to_owned()));
    assert!(ids.params.is_empty());

    let scale = &plan.nodes[2];
    assert_eq!(scale.feeds["x"], Feed::Node(port("emb", "out")));
    assert_eq!(scale.input_types["x"], hidden);
    assert_eq!(scale.output_types["out"], hidden);
    assert_eq!(scale.params.len(), 1);
    assert_eq!(scale.params[0].name, "factor");
    assert_eq!(scale.params[0].shape, [4]);
    assert_eq!(
        parameter_name(&scale.id, &scale.params[0].name),
        "scale/factor"
    );
}

#[test]
fn the_plan_does_not_depend_on_the_order_of_the_node_list() {
    let mut shuffled = model();
    shuffled.nodes.reverse();
    let plan = plan_graph(&shuffled, &registry(), &learning_limits(), &batch()).unwrap();
    let order: Vec<&str> = plan.nodes.iter().map(|node| node.id.as_str()).collect();
    assert_eq!(order, ["ids", "emb", "scale", "sum"]);
}

#[test]
fn an_unknown_block_names_the_node() {
    let error = plan_error(&model_with("scale", |node| {
        node.block = BlockId::new("std.missing");
    }));

    assert_eq!(
        error,
        PlanError::Block {
            node: NodeId::new("scale"),
            source: UseError::UnknownBlock {
                block: BlockId::new("std.missing")
            },
        }
    );
    assert_eq!(error.code(), "EL-API-211");
    assert_eq!(
        error.to_string(),
        "node \"scale\": the block \"std.missing\" is not known"
    );
}

#[test]
fn a_block_that_is_not_a_layer_cannot_be_a_node() {
    let error = plan_error(&model_with("sum", |node| {
        node.block = BlockId::new("test.mse");
        node.inputs.clear();
    }));
    assert_eq!(error.code(), "EL-API-212");
    assert_eq!(
        error.to_string(),
        "node \"sum\": the block \"test.mse\" is of the kind \"loss\", but the kind \"layer\" is \
         needed here"
    );
}

#[test]
fn an_input_the_block_does_not_have_names_the_node() {
    let error = plan_error(&model_with("scale", |node| {
        node.inputs.insert("y".to_owned(), port("emb", "out"));
    }));
    assert_eq!(
        error,
        PlanError::UnknownInput {
            node: NodeId::new("scale"),
            block: "test.scale".to_owned(),
            input: "y".to_owned(),
        }
    );
    assert_eq!(error.code(), "EL-API-231");
    assert_eq!(
        error.to_string(),
        "node \"scale\": the block \"test.scale\" has no input \"y\""
    );
}

#[test]
fn an_input_left_unwired_names_the_node() {
    let error = plan_error(&model_with("sum", |node| {
        node.inputs.remove("b");
    }));
    assert_eq!(
        error,
        PlanError::MissingInput {
            node: NodeId::new("sum"),
            block: "test.add".to_owned(),
            input: "b".to_owned(),
        }
    );
    assert_eq!(error.code(), "EL-API-232");
    assert_eq!(
        error.to_string(),
        "node \"sum\": the input \"b\" of the block \"test.add\" is not wired"
    );
}

#[test]
fn a_parameter_the_block_does_not_have_names_the_node() {
    let error = plan_error(&model_with("scale", |node| {
        node.params
            .insert("bias".to_owned(), ParamValue::Bool(true));
    }));
    assert_eq!(error.code(), "EL-API-213");
    assert_eq!(
        error.to_string(),
        "node \"scale\": the block \"test.scale\" has no parameter \"bias\""
    );
}

#[test]
fn a_missing_parameter_names_the_node() {
    let error = plan_error(&model_with("emb", |node| {
        node.params.remove("dim");
    }));
    assert_eq!(error.code(), "EL-API-214");
    assert_eq!(
        error.to_string(),
        "node \"emb\": the block \"test.embedding\" needs the parameter \"dim\""
    );
}

#[test]
fn a_parameter_of_the_wrong_kind_names_the_node() {
    let error = plan_error(&model_with("emb", |node| {
        node.params
            .insert("dim".to_owned(), ParamValue::Text("wide".to_owned()));
    }));
    assert_eq!(error.code(), "EL-API-215");
    assert_eq!(
        error.to_string(),
        "node \"emb\": the parameter \"dim\" of the block \"test.embedding\" holds a value of \
         the kind \"text\", but the kind \"int\" is needed"
    );
}

#[test]
fn a_parameter_value_the_block_refuses_names_the_node() {
    let error = plan_error(&model_with("emb", |node| {
        node.params.insert("dim".to_owned(), ParamValue::Int(-4));
    }));
    assert_eq!(error.code(), "EL-API-216");
    assert_eq!(
        error.to_string(),
        "node \"emb\": the block \"test.embedding\" cannot be built: the parameter \"dim\" is \
         -4, a whole number of at least 1 is needed"
    );
}

#[test]
fn an_input_that_reads_a_port_its_source_does_not_have_names_both_nodes() {
    let error = plan_error(&model_with("scale", |node| {
        node.inputs.insert("x".to_owned(), port("emb", "hidden"));
    }));
    assert_eq!(
        error,
        PlanError::UnknownPort {
            node: NodeId::new("scale"),
            input: "x".to_owned(),
            from: NodeId::new("emb"),
            port: "hidden".to_owned(),
        }
    );
    assert_eq!(error.code(), "EL-API-234");
    assert_eq!(
        error.to_string(),
        "node \"scale\": the input \"x\" reads from the port \"hidden\" of the node \"emb\", \
         which has no such output"
    );
}

#[test]
fn a_graph_output_that_reads_a_missing_port_names_the_node() {
    let mut graph = model();
    graph.outputs.push(port("emb", "table"));
    let error = plan_error(&graph);
    assert_eq!(
        error,
        PlanError::UnknownOutput {
            position: 1,
            node: NodeId::new("emb"),
            port: "table".to_owned(),
        }
    );
    assert_eq!(error.code(), "EL-API-235");
}

#[test]
fn an_input_fed_from_the_batch_must_not_be_wired() {
    let mut graph = model();
    graph.nodes.push(node(
        "more",
        "test.ids",
        &[("ids", port("emb", "out"))],
        &[],
    ));
    let error = plan_error(&graph);
    assert_eq!(
        error,
        PlanError::BatchInputWired {
            node: NodeId::new("more"),
            input: "ids".to_owned(),
        }
    );
    assert_eq!(error.code(), "EL-API-233");
}

#[test]
fn a_batch_without_the_field_a_node_reads_names_the_node() {
    let error =
        plan_graph(&model(), &registry(), &learning_limits(), &PortTypes::new()).unwrap_err();
    assert_eq!(
        error,
        PlanError::MissingBatchField {
            node: NodeId::new("ids"),
            input: "ids".to_owned(),
        }
    );
    assert_eq!(error.code(), "EL-API-236");
    assert_eq!(
        error.to_string(),
        "node \"ids\": the batch has no field \"ids\""
    );
}

#[test]
fn wrong_shapes_name_the_node_before_anything_is_computed() {
    // The embedding gives 4 numbers per token, the scale expects 6.
    let error = plan_error(&model_with("scale", |node| {
        node.params.insert("width".to_owned(), ParamValue::Int(6));
    }));
    assert_eq!(error.code(), "EL-API-237");
    assert_eq!(
        error.to_string(),
        "node \"scale\": the input \"x\" is f32[batch, seq, 4], its last axis has to hold 6 f32 \
         values"
    );

    // Token ids wired into a block that needs floating point numbers.
    let error = plan_error(&model_with("scale", |node| {
        node.inputs.insert("x".to_owned(), port("ids", "out"));
    }));
    assert_eq!(error.code(), "EL-API-237");
    assert!(
        error
            .to_string()
            .starts_with("node \"scale\": the input \"x\" is i64[batch, seq]")
    );
}

#[test]
fn shapes_that_cannot_be_added_name_the_node() {
    let mut graph = model();
    graph.nodes.push(node("ids2", "test.ids", &[], &[]));
    graph.nodes.push(node(
        "narrow",
        "test.embedding",
        &[("ids", port("ids2", "out"))],
        &dims(8, 3),
    ));
    let graph = {
        let mut graph = graph;
        let sum = graph
            .nodes
            .iter_mut()
            .find(|node| node.id.as_str() == "sum")
            .unwrap();
        sum.inputs.insert("b".to_owned(), port("narrow", "out"));
        graph
    };
    let error = plan_error(&graph);
    assert_eq!(error.code(), "EL-API-237");
    assert_eq!(
        error.to_string(),
        "node \"sum\": the shapes [batch, seq, 4] and [batch, seq, 3] cannot be combined"
    );
}

#[test]
fn faults_of_the_structure_keep_the_code_of_the_graph_check() {
    // A cycle between scale and sum.
    let cycle = model_with("scale", |node| {
        node.inputs.insert("x".to_owned(), port("sum", "out"));
    });
    let error = plan_error(&cycle);
    assert_eq!(error.code(), "EL-IR-112");
    assert!(
        error.to_string().contains("\"scale\" -> \"sum\""),
        "{error}"
    );

    // An input that names no node.
    let dangling = model_with("scale", |node| {
        node.inputs.insert("x".to_owned(), port("ghost", "out"));
    });
    let error = plan_error(&dangling);
    assert_eq!(error.code(), "EL-IR-109");
    assert!(error.to_string().contains("node \"scale\""), "{error}");
}

#[test]
fn a_model_beyond_the_parameter_limit_is_refused() {
    let limits = Limits {
        training: easylabs_ir::TrainingLimits {
            max_parameters: 35,
            ..learning_limits().training
        },
        ..learning_limits()
    };
    let error = plan_graph(&model(), &registry(), &limits, &batch()).unwrap_err();
    assert_eq!(
        error,
        PlanError::TooManyParameters {
            found: 36,
            maximum: 35,
        }
    );
    assert_eq!(error.code(), "EL-API-239");

    let enough = Limits {
        training: easylabs_ir::TrainingLimits {
            max_parameters: 36,
            ..limits.training
        },
        ..limits
    };
    assert!(plan_graph(&model(), &registry(), &enough, &batch()).is_ok());
}

#[test]
fn a_tensor_too_large_to_count_is_refused_under_every_limit() {
    let huge = model_with("emb", |node| {
        node.params
            .insert("vocab".to_owned(), ParamValue::Int(i64::MAX));
    });
    let free =
        easylabs_ir::SafetyProfile::Free.limits(&easylabs_ir::Hardware { memory_mib: 16_384 });
    assert_eq!(free.training.max_parameters, u64::MAX);
    for limits in [learning_limits(), free] {
        let error = plan_graph(&huge, &registry(), &limits, &batch()).unwrap_err();
        assert_eq!(
            error,
            PlanError::ParameterCountOverflow {
                node: NodeId::new("emb")
            }
        );
        assert_eq!(error.code(), "EL-API-240");
    }
}

#[test]
fn a_layer_that_breaks_its_own_description_is_reported() {
    use easylabs_api::{BlockFactory, Forward, Layer, Ops, ParamDecl, Tensors, port_type};

    /// Announces an output its description does not list.
    struct Surprise;
    impl Layer for Surprise {
        fn infer(&self, inputs: &PortTypes) -> Result<PortTypes, BlockError> {
            Ok(PortTypes::from([(
                "extra".to_owned(),
                port_type(inputs, "x")?.clone(),
            )]))
        }
        fn declare_params(&self, _inputs: &PortTypes) -> Result<Vec<ParamDecl>, BlockError> {
            Ok(Vec::new())
        }
        fn forward(
            &mut self,
            _ops: &mut dyn Ops,
            call: &Forward<'_>,
        ) -> Result<Tensors, BlockError> {
            Ok(Tensors::one("extra", call.inputs.get("x")?))
        }
    }

    let mut registry = registry();
    let mut block = common::function_block("test.surprise", |_, x| Ok(x));
    block.factory = BlockFactory::layer(|_| Ok(Box::new(Surprise)));
    registry.register(block).unwrap();
    let graph = model_with("scale", |node| {
        node.block = BlockId::new("test.surprise");
        node.params.clear();
    });

    let error = plan_graph(&graph, &registry, &learning_limits(), &batch()).unwrap_err();

    assert_eq!(error.code(), "EL-API-238");
    assert_eq!(
        error.to_string(),
        "node \"scale\": the block \"test.surprise\" breaks its contract: it lists the outputs \
         {\"out\"}, but its shape check returns {\"extra\"}"
    );
}

fn survey(graph: &Graph) -> GraphSurvey {
    survey_graph(graph, &registry(), &learning_limits(), &batch())
}

/// The nodes of `survey` whose types are known, in the order they run.
fn known(survey: &GraphSurvey) -> Vec<&str> {
    survey.nodes.iter().map(|node| node.id.as_str()).collect()
}

fn codes(survey: &GraphSurvey) -> Vec<&'static str> {
    survey.problems.iter().map(PlanError::code).collect()
}

#[test]
fn a_survey_of_a_sound_graph_says_what_its_plan_says() {
    let plan = plan_graph(&model(), &registry(), &learning_limits(), &batch()).unwrap();
    let found = survey(&model());

    assert!(found.problems.is_empty(), "{:?}", found.problems);
    assert_eq!(known(&found), ["ids", "emb", "scale", "sum"]);
    for (surveyed, planned) in found.nodes.iter().zip(&plan.nodes) {
        assert_eq!(surveyed.input_types, planned.input_types);
        assert_eq!(surveyed.output_types, planned.output_types);
    }
    assert_eq!(found.output_types, [Some(plan.output_types[0].clone())]);
    let counts: Vec<Option<u64>> = found
        .nodes
        .iter()
        .map(PlannedNode::parameter_count)
        .collect();
    assert_eq!(counts, [Some(0), Some(8 * 4), Some(4), Some(0)]);
    assert_eq!(found.parameter_count, 8 * 4 + 4);
    assert_eq!(found.parameter_count, plan.parameter_count);
}

#[test]
fn a_survey_knows_what_lies_beside_a_problem_and_names_every_problem() {
    // The scale lacks its input and its width; what reads it cannot be known. Beside it one
    // scale fits and one has the wrong width.
    let mut graph = model_with("scale", |node| {
        node.inputs.clear();
        node.params.clear();
    });
    for (id, width) in [("fine", 4), ("wide", 6)] {
        let inputs = [("x", port("emb", "out"))];
        let params = [("width", ParamValue::Int(width))];
        graph.nodes.push(node(id, "test.scale", &inputs, &params));
    }
    let found = survey(&graph);

    assert_eq!(known(&found), ["ids", "emb", "fine"]);
    assert_eq!(found.parameter_count, 8 * 4 + 4);
    assert_eq!(found.output_types.len(), 1);
    assert!(found.output_types[0].is_none());
    assert_eq!(
        found.problems[..2],
        [
            PlanError::MissingInput {
                node: NodeId::new("scale"),
                block: "test.scale".to_owned(),
                input: "x".to_owned(),
            },
            PlanError::Block {
                node: NodeId::new("scale"),
                source: UseError::MissingParam {
                    block: BlockId::new("test.scale"),
                    param: "width".to_owned(),
                },
            },
        ]
    );
    assert_eq!(codes(&found), ["EL-API-232", "EL-API-214", "EL-API-237"]);
    assert_eq!(found.problems[2].node(), Some(&NodeId::new("wide")));
}

#[test]
fn a_survey_names_every_input_and_every_value_a_node_lacks() {
    let mut graph = model_with("sum", |node| node.inputs.clear());
    let embedding = graph
        .nodes
        .iter_mut()
        .find(|node| node.id.as_str() == "emb");
    embedding.unwrap().params = values(&[("depth", ParamValue::Int(3))]);
    let found = survey(&graph);

    // The scale has no problem of its own: it only waits for the embedding.
    let expected = [
        ("emb", "EL-API-213"),
        ("emb", "EL-API-214"),
        ("emb", "EL-API-214"),
        ("sum", "EL-API-232"),
        ("sum", "EL-API-232"),
    ];
    let named: Vec<(&str, &str)> = found
        .problems
        .iter()
        .map(|problem| (problem.node().unwrap().as_str(), problem.code()))
        .collect();
    assert_eq!(named, expected);
    assert_eq!(known(&found), ["ids"]);
}

#[test]
fn a_survey_names_every_output_that_reads_a_missing_port() {
    let mut graph = model_with("scale", |node| node.inputs.clear());
    graph.outputs = vec![
        port("sum", "table"),
        port("emb", "out"),
        port("sum", "out"),
        port("emb", "table"),
    ];
    let found = survey(&graph);

    // The first reads a node whose types are not known, whose block has no such output.
    let missing = |position, node: &str| PlanError::UnknownOutput {
        position,
        node: NodeId::new(node),
        port: "table".to_owned(),
    };
    assert_eq!(found.problems[1..], [missing(0, "sum"), missing(3, "emb")]);
    let row = floats(&[named("batch"), named("seq"), Dim::Fixed(4)]);
    assert_eq!(found.output_types, [None, Some(row), None, None]);
}

#[test]
fn a_plan_is_refused_with_the_first_problem_of_the_survey() {
    let set = |id: &str, name: &str, value: ParamValue| {
        model_with(id, |node| {
            node.params.insert(name.to_owned(), value);
        })
    };
    let read = |id: &str, input: &str, from: PortRef| {
        model_with(id, |node| {
            node.inputs.insert(input.to_owned(), from);
        })
    };
    let mut two_faults = set("emb", "dim", ParamValue::Int(-4));
    two_faults.outputs.push(port("emb", "table"));
    let broken = [
        model_with("scale", |node| node.block = BlockId::new("std.missing")),
        model_with("sum", |node| node.block = BlockId::new("test.mse")),
        read("scale", "y", port("emb", "out")),
        model_with("sum", |node| node.inputs.clear()),
        read("ids", "ids", port("emb", "out")),
        set("scale", "bias", ParamValue::Bool(true)),
        model_with("emb", |node| node.params.clear()),
        set("emb", "dim", ParamValue::Text("wide".to_owned())),
        two_faults,
        set("scale", "width", ParamValue::Int(6)),
        read("scale", "x", port("emb", "hidden")),
        read("scale", "x", port("sum", "out")),
        read("scale", "x", port("ghost", "out")),
        set("emb", "vocab", ParamValue::Int(i64::MAX)),
        set("emb", "vocab", ParamValue::Int(1 << 40)),
    ];
    for graph in &broken {
        let found = survey(graph);
        assert_eq!(found.problems.first(), Some(&plan_error(graph)));
    }
}

#[test]
fn the_size_of_a_model_is_judged_once_every_node_of_it_is_known() {
    let limits = Limits {
        training: easylabs_ir::TrainingLimits {
            max_parameters: 20,
            ..learning_limits().training
        },
        ..learning_limits()
    };
    let too_large = PlanError::TooManyParameters {
        found: 36,
        maximum: 20,
    };
    let found = survey_graph(&model(), &registry(), &limits, &batch());
    assert_eq!(found.problems, [too_large]);
    assert_eq!(found.nodes.len(), 4);
    // Without the scale the model is too large already, but the number would be wrong.
    let open = model_with("scale", |node| node.inputs.clear());
    let found = survey_graph(&open, &registry(), &limits, &batch());
    assert_eq!(codes(&found), ["EL-API-232"]);
}

#[test]
fn a_model_too_large_to_count_is_named_once() {
    let mut graph = model_with("emb", |node| {
        node.params
            .insert("vocab".to_owned(), ParamValue::Int(i64::MAX));
    });
    graph.nodes.push(node(
        "twin",
        "test.embedding",
        &[("ids", port("ids", "out"))],
        &dims(i64::MAX, 4),
    ));
    let found = survey(&graph);
    assert_eq!(codes(&found), ["EL-API-240"]);
    assert_eq!(found.parameter_count, u64::MAX);
    // The shapes do not need the number.
    assert_eq!(found.nodes.len(), 5);
}

#[test]
fn a_graph_of_a_broken_structure_has_that_one_problem() {
    let cycle = model_with("scale", |node| {
        node.inputs.insert("x".to_owned(), port("sum", "out"));
    });
    let found = survey(&cycle);
    assert_eq!(codes(&found), ["EL-IR-112"]);
    assert!(found.nodes.is_empty() && found.output_types.is_empty());
}

#[test]
fn an_error_of_a_plan_is_made_again_from_its_code_its_node_and_its_values() {
    let node = NodeId::new("scale");
    let block = BlockId::new("test.scale");
    let text = |text: &str| text.to_owned();
    let of_block = |source| PlanError::Block {
        node: NodeId::new("scale"),
        source,
    };
    let reason = || text("is -4, a whole number of at least 1 is needed");
    let of_param = || BlockError::Param {
        param: text("width"),
        reason: reason(),
    };
    let errors = [
        of_block(UseError::UnknownBlock {
            block: block.clone(),
        }),
        of_block(UseError::WrongKind {
            block: block.clone(),
            expected: BlockKind::Layer,
            found: BlockKind::DataStep,
        }),
        of_block(UseError::UnknownParam {
            block: block.clone(),
            param: text("bias"),
        }),
        of_block(UseError::MissingParam {
            block: block.clone(),
            param: text("width"),
        }),
        of_block(UseError::ParamType {
            block: block.clone(),
            param: text("width"),
            expected: ParamKind::Int,
            found: "text",
        }),
        of_block(UseError::Rejected {
            block: block.clone(),
            source: of_param(),
        }),
        of_block(UseError::Rejected {
            block: block.clone(),
            source: BlockError::Invalid { reason: reason() },
        }),
        PlanError::UnknownInput {
            node: node.clone(),
            block: text("test.scale"),
            input: text("y"),
        },
        PlanError::MissingInput {
            node: node.clone(),
            block: text("test.scale"),
            input: text("x"),
        },
        PlanError::BatchInputWired {
            node: node.clone(),
            input: text("ids"),
        },
        PlanError::UnknownPort {
            node: node.clone(),
            input: text("x"),
            from: NodeId::new("emb"),
            port: text("hidden"),
        },
        PlanError::UnknownOutput {
            position: 3,
            node: node.clone(),
            port: text("table"),
        },
        PlanError::MissingBatchField {
            node: node.clone(),
            input: text("ids"),
        },
        PlanError::Shape {
            node: node.clone(),
            source: BlockError::Input {
                input: text("x"),
                reason: reason(),
            },
        },
        PlanError::Shape {
            node: node.clone(),
            source: of_param(),
        },
        PlanError::Contract {
            node: node.clone(),
            block: text("test.scale"),
            reason: reason(),
        },
        PlanError::TooManyParameters {
            found: 36,
            maximum: 35,
        },
        PlanError::ParameterCountOverflow { node: node.clone() },
    ];
    for error in errors {
        let made = PlanError::from_values(error.code(), error.node(), &error.values());
        assert_eq!(made, Some(error));
    }

    // Of a refusal that names no part of the node the message is kept.
    let fault = PlanError::Shape {
        node: node.clone(),
        source: BlockError::Shape(easylabs_api::ShapeFault::Incompatible {
            left: text("[batch, 4]"),
            right: text("[batch, 3]"),
        }),
    };
    let made = PlanError::from_values(fault.code(), fault.node(), &fault.values()).unwrap();
    assert_eq!(made.to_string(), fault.to_string());
}

#[test]
fn values_that_are_not_those_of_the_error_make_none() {
    let node = NodeId::new("scale");
    let error = PlanError::MissingInput {
        node: node.clone(),
        block: "test.scale".to_owned(),
        input: "x".to_owned(),
    };
    let values = error.values();
    assert_eq!(PlanError::from_values("EL-API-232", None, &values), None);
    assert_eq!(
        PlanError::from_values("EL-IR-112", Some(&node), &values),
        None
    );
    let mut fewer = values;
    fewer.remove("input");
    assert_eq!(
        PlanError::from_values("EL-API-232", Some(&node), &fewer),
        None
    );
    let wrong = [("found", "many"), ("maximum", "35")];
    let wrong = wrong.map(|(name, value)| (name.to_owned(), value.to_owned()));
    assert_eq!(
        PlanError::from_values("EL-API-239", None, &wrong.into()),
        None
    );
}
