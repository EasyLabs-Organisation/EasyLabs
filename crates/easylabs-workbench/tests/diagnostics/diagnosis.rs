//! The result of a check: annotations for the editor and a list of problems in a good order.

use crate::common::{node, render};
use easylabs_api::{BlockError, PlanError, UseError};
use easylabs_graph_model::{Arg as GraphArg, DocStamp, PortAddr};
use easylabs_i18n::Language;
use easylabs_ir::{DType, Dim, GraphError, NodeId, PortRef, TensorType};
use easylabs_workbench::{CoreFailure, Diagnosis, GraphCheck, Place};
use std::collections::BTreeMap;

/// A stamp of revision `revision` of some document.
fn at(revision: u64) -> DocStamp {
    DocStamp {
        revision,
        ..DocStamp::default()
    }
}

fn missing_input(node_id: &str, input: &str) -> CoreFailure {
    PlanError::MissingInput {
        node: node(node_id),
        block: "std.linear".to_owned(),
        input: input.to_owned(),
    }
    .into()
}

fn check(problems: Vec<CoreFailure>) -> GraphCheck {
    GraphCheck {
        problems,
        ..GraphCheck::default()
    }
}

fn codes(problems: &[easylabs_workbench::Problem]) -> Vec<String> {
    problems.iter().map(|p| p.failure.code.clone()).collect()
}

#[test]
fn a_clean_check_has_no_problems_and_keeps_the_shapes() {
    let mut types = BTreeMap::new();
    let port = PortRef {
        node: node("ids"),
        port: "out".to_owned(),
    };
    let shape = TensorType {
        dtype: DType::F32,
        shape: vec![Dim::Symbol("batch".to_owned()), Dim::Fixed(64)],
    };
    types.insert(port.clone(), shape.clone());
    let clean = GraphCheck {
        port_types: types,
        parameter_count: Some(10),
        ..GraphCheck::default()
    };
    let (annotations, problems) = Diagnosis::from_check(&clean, at(7));
    assert!(problems.is_empty());
    assert_eq!(annotations.stamp, at(7));
    assert_ne!(annotations.stamp, at(8));
    assert_eq!(annotations.shape_of(&port), Some(&shape));
    assert_eq!(annotations.problem_count(), 0);
}

#[test]
fn problems_come_in_the_order_they_are_best_solved() {
    let ring: CoreFailure = GraphError::Cycle {
        nodes: vec![node("x"), node("y")],
    }
    .into();
    let too_many: CoreFailure = PlanError::TooManyParameters {
        found: 9,
        maximum: 3,
    }
    .into();
    let unknown_block: CoreFailure = PlanError::Block {
        node: node("a"),
        source: UseError::UnknownBlock {
            block: "std.nope".into(),
        },
    }
    .into();
    let shape: CoreFailure = PlanError::Shape {
        node: node("c"),
        source: BlockError::Invalid {
            reason: "no".to_owned(),
        },
    }
    .into();
    let unreadable: CoreFailure = GraphError::Format {
        detail: "x".to_owned(),
    }
    .into();
    let (_, problems) = Diagnosis::from_check(
        &check(vec![
            too_many,
            shape,
            missing_input("b", "x"),
            unknown_block,
            ring,
            unreadable,
        ]),
        at(1),
    );
    assert_eq!(
        codes(&problems),
        [
            "EL-IR-101",  // the file
            "EL-IR-112",  // the structure
            "EL-API-211", // the block
            "EL-API-232", // the wiring
            "EL-API-237", // the shape
            "EL-API-239", // the limit
        ]
    );
    for (index, problem) in problems.iter().enumerate() {
        assert_eq!(problem.index, index);
    }
}

#[test]
fn within_a_kind_the_order_of_the_graph_decides_when_it_is_given() {
    let problems = vec![
        missing_input("c", "x"),
        missing_input("a", "x"),
        missing_input("b", "x"),
    ];
    let (_, as_given) = Diagnosis::from_check(&check(problems.clone()), at(1));
    let nodes_of = |list: &[easylabs_workbench::Problem]| -> Vec<NodeId> {
        list.iter()
            .filter_map(|problem| problem.place.node().cloned())
            .collect()
    };
    assert_eq!(nodes_of(&as_given), [node("c"), node("a"), node("b")]);
    let order = [node("a"), node("b"), node("c")];
    let (_, ordered) = Diagnosis::from_check_in(&check(problems), at(1), &order);
    assert_eq!(nodes_of(&ordered), [node("a"), node("b"), node("c")]);
}

#[test]
fn each_problem_is_filed_at_its_node_port_or_the_graph() {
    let ring: CoreFailure = GraphError::Cycle {
        nodes: vec![node("x"), node("y")],
    }
    .into();
    let too_many: CoreFailure = PlanError::TooManyParameters {
        found: 9,
        maximum: 3,
    }
    .into();
    let bad_param: CoreFailure = PlanError::Block {
        node: node("lin"),
        source: UseError::MissingParam {
            block: "std.linear".into(),
            param: "dim".to_owned(),
        },
    }
    .into();
    let (annotations, problems) = Diagnosis::from_check(
        &check(vec![ring, missing_input("b", "x"), too_many, bad_param]),
        at(3),
    );
    assert_eq!(problems.len(), 4);
    assert_eq!(annotations.problem_count(), 4);

    let ring_index = problems[0].index;
    assert_eq!(
        annotations.problems_of_node(&node("x"))[0].index,
        ring_index
    );
    assert_eq!(
        annotations.problems_of_node(&node("y"))[0].index,
        ring_index
    );

    let port = PortAddr::Input {
        node: node("b"),
        input: "x".to_owned(),
    };
    let at_port = annotations.problems_of_port(&port);
    assert_eq!(at_port.len(), 1);
    assert_eq!(at_port[0].code, "EL-API-232");

    assert_eq!(annotations.problems_of_node(&node("lin")).len(), 1);
    assert_eq!(annotations.graph_problems.len(), 1);
    assert_eq!(annotations.graph_problems[0].code, "EL-API-239");
    assert!(problems.iter().any(|p| p.place == Place::Graph));
}

#[test]
fn the_editor_gets_the_what_of_the_message_with_its_values() {
    let (annotations, problems) =
        Diagnosis::from_check(&check(vec![missing_input("b", "x")]), at(1));
    let port = PortAddr::Input {
        node: node("b"),
        input: "x".to_owned(),
    };
    let reference = &annotations.problems_of_port(&port)[0];
    assert_eq!(reference.what.key, "error.EL-API-232.what");
    assert_eq!(
        reference.what.arg("node"),
        Some(&GraphArg::Text("b".to_owned()))
    );
    assert_eq!(reference.index, problems[0].index);
}

#[test]
fn the_summary_counts_the_problems_and_the_note_locks_training() {
    let (_, none) = Diagnosis::from_check(&check(Vec::new()), at(1));
    let (_, two) = Diagnosis::from_check(
        &check(vec![missing_input("a", "x"), missing_input("b", "x")]),
        at(1),
    );
    let (_, one) = Diagnosis::from_check(&check(vec![missing_input("a", "x")]), at(1));
    assert_eq!(
        render(&Diagnosis::summary(&none), Language::En),
        "No problems found."
    );
    assert_eq!(render(&Diagnosis::summary(&one), Language::En), "1 problem");
    assert_eq!(
        render(&Diagnosis::summary(&two), Language::En),
        "2 problems"
    );
    assert_eq!(
        render(&Diagnosis::summary(&two), Language::De),
        "2 Probleme"
    );
    assert!(Diagnosis::training_note(&none).is_none());
    let note = Diagnosis::training_note(&two).expect("a note");
    assert!(render(&note, Language::De).contains("gesperrt"));
}

#[test]
fn every_problem_carries_a_whole_presentation() {
    let (_, problems) = Diagnosis::from_check(&check(vec![missing_input("a", "x")]), at(1));
    let problem = &problems[0];
    assert_eq!(problem.presentation.code, "EL-API-232");
    assert_eq!(problem.places.len(), 1);
    let label = render(&problem.place.label(), Language::De);
    assert!(label.contains("Eingang") && label.contains('a'), "{label}");
}
