//! The path from the gateway to the screen, with `FakeCore` answering a check with several
//! problems.

#[allow(dead_code)]
#[path = "../common/fake.rs"]
mod fake;

use crate::common::{BOTH, assert_whole, node, render};
use easylabs_api::PlanError;
use easylabs_workbench::{
    Clock, Core, CoreFailure, Diagnosis, DiagnosisScheduler, FakeCore, GraphCheck, ManualClock,
    TaskContext,
};
use std::sync::Arc;

#[test]
fn a_check_with_several_problems_reaches_the_editor_with_every_problem_at_its_place() {
    let clock = Arc::new(ManualClock::new(0));
    let failures: Vec<CoreFailure> = vec![
        PlanError::MissingInput {
            node: node("linear_1"),
            block: "std.linear".to_owned(),
            input: "x".to_owned(),
        }
        .into(),
        PlanError::TooManyParameters {
            found: 90,
            maximum: 50,
        }
        .into(),
    ];
    let core = FakeCore::builder()
        .clock(Arc::clone(&clock) as Arc<dyn Clock>)
        .template(fake::template())
        .check_result(GraphCheck {
            problems: failures,
            ..GraphCheck::default()
        })
        .build();
    let project = core
        .create_project(&fake::new_project("work/tiny"), &TaskContext::detached())
        .expect("the project is created");

    let mut scheduler = DiagnosisScheduler::default();
    let graph = fake::graph();
    scheduler.on_edit(5, clock.now_ms());
    assert_eq!(scheduler.due(clock.now_ms()), None);
    clock.advance(200);
    let revision = scheduler.due(clock.now_ms()).expect("the check is due");

    let check = core
        .check_graph(&project, &graph, None, &TaskContext::detached())
        .expect("the core answers");
    assert!(scheduler.accept(revision));
    let order: Vec<_> = graph.nodes.iter().map(|n| n.id.clone()).collect();
    let (annotations, problems) = Diagnosis::from_check_in(
        &check,
        easylabs_graph_model::DocStamp {
            revision,
            ..Default::default()
        },
        &order,
    );

    assert_eq!(problems.len(), 2, "all problems arrive, not only the first");
    assert_eq!(annotations.problem_count(), 2);
    assert_eq!(annotations.problems_of_node(&node("linear_1")).len(), 0);
    assert_eq!(annotations.graph_problems.len(), 1);
    for problem in &problems {
        for language in BOTH {
            assert_whole(&render(&problem.presentation.what, language), "what");
            assert_whole(&render(&problem.presentation.fix, language), "fix");
        }
    }
}
