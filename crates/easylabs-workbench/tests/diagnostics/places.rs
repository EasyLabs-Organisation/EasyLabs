//! A failure is shown where it sits.

use crate::common::{node, typed_failures};
use easylabs_api::{BlockError, EngineError, PlanError, UseError};
use easylabs_graph_model::PortAddr;
use easylabs_ir::{DeviceChoice, FileKind, FormatError, GraphError};
use easylabs_workbench::{CoreFailure, Place, place_of, places_of};

fn input(node_id: &str, input: &str) -> Place {
    Place::Port(PortAddr::Input {
        node: node(node_id),
        input: input.to_owned(),
    })
}

fn param(node_id: &str, param: &str) -> Place {
    Place::Param {
        node: node(node_id),
        param: param.to_owned(),
    }
}

fn plan(error: PlanError) -> CoreFailure {
    error.into()
}

#[test]
fn a_missing_input_sits_at_the_input() {
    let failure = plan(PlanError::MissingInput {
        node: node("linear_1"),
        block: "std.linear".to_owned(),
        input: "x".to_owned(),
    });
    assert_eq!(places_of(&failure), vec![input("linear_1", "x")]);
    assert_eq!(place_of(&failure), input("linear_1", "x"));
}

#[test]
fn a_cycle_sits_at_every_node_of_the_ring() {
    let failure: CoreFailure = GraphError::Cycle {
        nodes: vec![node("a"), node("b"), node("c")],
    }
    .into();
    assert_eq!(
        places_of(&failure),
        vec![
            Place::Node(node("a")),
            Place::Node(node("b")),
            Place::Node(node("c"))
        ]
    );
    assert_eq!(place_of(&failure), Place::Node(node("a")));
    let wrapped = plan(PlanError::Graph(GraphError::Cycle {
        nodes: vec![node("x"), node("y")],
    }));
    assert_eq!(places_of(&wrapped).len(), 2);
}

#[test]
fn too_many_parameters_belong_to_the_graph() {
    let failure = plan(PlanError::TooManyParameters {
        found: 9,
        maximum: 3,
    });
    assert_eq!(place_of(&failure), Place::Graph);
}

#[test]
fn a_parameter_error_sits_at_the_parameter() {
    for error in [
        UseError::UnknownParam {
            block: "std.linear".into(),
            param: "width".to_owned(),
        },
        UseError::MissingParam {
            block: "std.linear".into(),
            param: "width".to_owned(),
        },
        UseError::ParamType {
            block: "std.linear".into(),
            param: "width".to_owned(),
            expected: easylabs_api::ParamKind::Int,
            found: "text",
        },
    ] {
        let failure = plan(PlanError::Block {
            node: node("linear_1"),
            source: error,
        });
        assert_eq!(place_of(&failure), param("linear_1", "width"));
    }
    let unknown = plan(PlanError::Block {
        node: node("linear_1"),
        source: UseError::UnknownBlock {
            block: "std.nope".into(),
        },
    });
    assert_eq!(place_of(&unknown), Place::Node(node("linear_1")));
}

#[test]
fn a_shape_error_sits_at_the_input_it_names_else_at_the_node() {
    let at_input = plan(PlanError::Shape {
        node: node("add_2"),
        source: BlockError::Input {
            input: "b".to_owned(),
            reason: "has the wrong shape".to_owned(),
        },
    });
    assert_eq!(place_of(&at_input), input("add_2", "b"));
    let at_param = plan(PlanError::Shape {
        node: node("add_2"),
        source: BlockError::Param {
            param: "dim".to_owned(),
            reason: "is 0".to_owned(),
        },
    });
    assert_eq!(place_of(&at_param), param("add_2", "dim"));
    let at_node = plan(PlanError::Shape {
        node: node("add_2"),
        source: BlockError::Invalid {
            reason: "no".to_owned(),
        },
    });
    assert_eq!(place_of(&at_node), Place::Node(node("add_2")));
}

#[test]
fn a_graph_output_sits_at_its_place_in_the_list() {
    let failure = plan(PlanError::UnknownOutput {
        position: 1,
        node: node("linear_1"),
        port: "result".to_owned(),
    });
    assert_eq!(place_of(&failure), Place::GraphOutput(1));
    let dangling: CoreFailure = GraphError::DanglingOutput {
        position: 0,
        target: "ghost".to_owned(),
    }
    .into();
    assert_eq!(place_of(&dangling), Place::GraphOutput(0));
}

#[test]
fn errors_of_a_run_sit_at_the_run_the_data_or_the_recipe() {
    let device: CoreFailure = EngineError::DeviceUnavailable {
        requested: DeviceChoice::Gpu,
        reason: "none".to_owned(),
    }
    .into();
    assert_eq!(place_of(&device), Place::Job);
    let loss: CoreFailure = EngineError::NonFiniteLoss {
        step: 3,
        loss: f32::INFINITY,
    }
    .into();
    assert_eq!(place_of(&loss), Place::Job);
    let batch: CoreFailure = EngineError::Batch {
        field: "target".to_owned(),
        reason: "is missing".to_owned(),
    }
    .into();
    assert_eq!(place_of(&batch), Place::Dataset);
    let recipe: CoreFailure = EngineError::Recipe {
        role: "optimizer",
        source: UseError::UnknownBlock {
            block: "std.sgdd".into(),
        },
    }
    .into();
    assert_eq!(place_of(&recipe), Place::Recipe("optimizer".to_owned()));
}

#[test]
fn a_block_that_failed_while_computing_is_found_by_the_place_the_engine_states() {
    let at_node: CoreFailure = EngineError::Block {
        place: "node \"attention_2\"".to_owned(),
        source: BlockError::Invalid {
            reason: "no".to_owned(),
        },
    }
    .into();
    assert_eq!(place_of(&at_node), Place::Node(node("attention_2")));
    let in_recipe: CoreFailure = EngineError::Block {
        place: "the loss of the recipe".to_owned(),
        source: BlockError::Invalid {
            reason: "no".to_owned(),
        },
    }
    .into();
    assert_eq!(
        place_of(&in_recipe),
        Place::Recipe("the loss of the recipe".to_owned())
    );
}

#[test]
fn a_plan_error_inside_the_engine_error_keeps_its_place() {
    let failure: CoreFailure = EngineError::Plan(PlanError::MissingBatchField {
        node: node("loss_1"),
        input: "target".to_owned(),
    })
    .into();
    assert_eq!(place_of(&failure), input("loss_1", "target"));
}

#[test]
fn errors_of_files_sit_at_their_file() {
    let recipe: CoreFailure = FormatError::Invalid {
        file: FileKind::Recipe,
        field: "steps".to_owned(),
        reason: "is 0".to_owned(),
    }
    .into();
    assert_eq!(place_of(&recipe), Place::Recipe("steps".to_owned()));
    let dataset: CoreFailure = FormatError::Toml {
        file: FileKind::Dataset,
        detail: "x".to_owned(),
    }
    .into();
    assert_eq!(place_of(&dataset), Place::Dataset);
    let project: CoreFailure = FormatError::Toml {
        file: FileKind::Project,
        detail: "x".to_owned(),
    }
    .into();
    assert_eq!(place_of(&project), Place::File(FileKind::Project));
    let unread: CoreFailure = GraphError::Format {
        detail: "x".to_owned(),
    }
    .into();
    assert_eq!(place_of(&unread), Place::Graph);
}

#[test]
fn where_the_core_gives_no_typed_error_the_node_the_worker_names_is_used() {
    let at_node = CoreFailure::worker("EL-API-403", "x", Some(node("linear_1")));
    assert_eq!(place_of(&at_node), Place::Node(node("linear_1")));
    let nowhere = CoreFailure::worker("EL-API-403", "x", None);
    assert_eq!(place_of(&nowhere), Place::Job);
}

#[test]
fn an_error_known_by_its_code_alone_is_placed_by_the_code() {
    for (code, place) in [
        ("EL-COMP-309", Place::Components),
        ("EL-WB-010", Place::Settings),
        ("EL-WB-105", Place::Job),
        ("EL-GRAPH-004", Place::Graph),
        ("EL-API-232", Place::Graph),
        ("EL-API-404", Place::Job),
        ("EL-ENGINE-029", Place::Job),
        ("EL-NOPE-999", Place::General),
    ] {
        assert_eq!(place_of(&CoreFailure::other(code, "x")), place, "{code}");
    }
}

#[test]
fn every_failure_has_at_least_one_place_and_the_first_is_the_place() {
    for failure in typed_failures() {
        let places = places_of(&failure);
        assert!(!places.is_empty(), "{}", failure.code);
        assert_eq!(place_of(&failure), places[0], "{}", failure.code);
    }
}
