//! A model with a router on its whole way with the real worker: a project from the template
//! `moe-experts` trains, is stopped, continues where it was, is exported and evaluated; and
//! a mistake in the mixture is reported at the node that has it.
//!
//! The worker is the program of this build; `cargo test --workspace` builds it.

mod common;

use common::{Scratch, follow, live, new_project_from, steps};
use easylabs_core::{EvaluateOptions, ExportOptions, RunOptions};
use easylabs_ir::{Event, Graph, NodeId, ParamValue};
use easylabs_workbench::{Core, FailureDetail, JobEnd, RunState, TaskContext};

const TEMPLATE: &str = "moe-experts";
const MAIN: &str = "graphs/main.json";

/// Up to which step of the run a job computes.
fn up_to(step: u64) -> RunOptions {
    RunOptions {
        stop_after: Some(step),
        ..RunOptions::default()
    }
}

/// The loss of every step among `events`, to the bit.
fn losses(events: &[Event]) -> Vec<(u64, u64)> {
    events
        .iter()
        .filter_map(|event| match event {
            Event::Step { step, loss, .. } => Some((*step, loss.to_bits())),
            _ => None,
        })
        .collect()
}

#[test]
fn a_run_with_a_router_stops_continues_is_exported_and_evaluated() {
    let scratch = Scratch::new("router-way");
    let core = live(&scratch.path("home"));
    let project = new_project_from(&core, &scratch.path("lab"), TEMPLATE);
    let opened = core.core().open_project(&project.folder).unwrap();
    let recipe = core
        .core()
        .load_recipe(&opened, "recipes/default.json")
        .unwrap();

    let whole = core.start_run_with(&project, &recipe, up_to(8)).unwrap();
    let (whole, _) = follow(&whole.feed, |_| {});
    let ticket = core.start_run_with(&project, &recipe, up_to(5)).unwrap();
    let run = ticket.run.clone();
    let (mut events, end) = follow(&ticket.feed, |_| {});
    assert_eq!(end, JobEnd::Cancelled, "{events:?}");
    assert_eq!(steps(&events), [1, 2, 3, 4, 5]);
    let resumed = core.resume_run_with(&project, &run, up_to(8)).unwrap();
    assert_eq!(resumed.run, run);
    let (more, end) = follow(&resumed.feed, |_| {});
    assert_eq!(end, JobEnd::Cancelled, "{more:?}");
    assert_eq!(steps(&more), [6, 7, 8]);
    events.extend(more);
    assert_eq!(losses(&events), losses(&whole), "it went on where it was");
    let runs = core.runs(&project).unwrap();
    let kept = runs.iter().find(|known| known.run == run).unwrap();
    assert_eq!(kept.state, RunState::Cancelled);
    assert!(kept.has_checkpoint);

    // The export names the weights as the model does, the matrix of the router among them.
    let target = scratch.path("export");
    let report = core
        .core()
        .export_run(&opened, run.as_str(), &target, &ExportOptions::default())
        .unwrap();
    let weights = &report.description.weights;
    assert!(target.join(&weights.file).is_file());
    let router = weights
        .tensors
        .iter()
        .find(|tensor| tensor.name == "router/weight")
        .expect("the export holds the matrix of the router");
    assert_eq!(router.parameter, "router/weight");
    // The features of the model by the number of its experts.
    assert_eq!(router.shape, [16, 4]);

    let options = EvaluateOptions::split("validation");
    let report = core
        .core()
        .evaluate_run(&opened, run.as_str(), &options)
        .unwrap();
    assert_eq!(report.step, 8);
    assert!(!report.trained_on);
    assert!(report.loss.is_finite() && report.loss > 0.0, "{report:?}");
}

/// Sets the parameter `name` of the node `id` of `graph`.
fn set(graph: &mut Graph, id: &str, name: &str, value: i64) {
    let node = graph
        .nodes
        .iter_mut()
        .find(|node| node.id.as_str() == id)
        .unwrap();
    node.params.insert(name.to_owned(), ParamValue::Int(value));
}

#[test]
fn a_mistake_in_a_mixture_is_reported_at_its_node() {
    let scratch = Scratch::new("router-mistakes");
    let core = live(&scratch.path("home"));
    let project = new_project_from(&core, &scratch.path("lab"), TEMPLATE);
    let whole = core.load_graph(&project, MAIN).unwrap();
    let node_of = |graph: &Graph| {
        let check = core
            .check_graph(&project, graph, None, &TaskContext::detached())
            .unwrap();
        let [problem] = check.problems.as_slice() else {
            panic!("one problem is expected: {:?}", check.problems);
        };
        match &*problem.detail {
            FailureDetail::Plan(error) => error.node().cloned(),
            other => panic!("{problem}: {other:?}"),
        }
    };
    let cases = [
        // More experts kept than there are, and none.
        ("router", "top_k", 5),
        ("router", "top_k", 0),
        // Experts that the router does not have.
        ("scale4", "expert", 5),
        ("scale1", "expert", 0),
        // Fewer experts than the graph asks for: the first node that misses its own.
        ("router", "experts", 3),
    ];
    for (id, name, value) in cases {
        let mut graph = whole.clone();
        set(&mut graph, id, name, value);
        let expected = if name == "experts" { "scale4" } else { id };
        assert_eq!(
            node_of(&graph),
            Some(NodeId::new(expected)),
            "{id}: {name} = {value}"
        );
    }
    // A weight without its router.
    let mut graph = whole.clone();
    let scale = graph
        .nodes
        .iter_mut()
        .find(|node| node.id.as_str() == "scale2")
        .unwrap();
    scale.inputs.remove("weights");
    assert_eq!(node_of(&graph), Some(NodeId::new("scale2")));
}
