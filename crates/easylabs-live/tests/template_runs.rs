//! Every template with the real worker, the way the window goes: a project is made from it,
//! its graph is checked, a few steps are trained and the run is evaluated on the data that
//! was held back.
//!
//! The worker is the program of this build; `cargo test --workspace` builds it.

mod common;

use common::{Scratch, follow, live, new_project_from, steps};
use easylabs_core::{EvaluateOptions, RunOptions};
use easylabs_ir::{Event, Recipe};
use easylabs_workbench::{Core, JobEnd, RunState, TaskContext};

/// The steps each template trains here; its recipe plans more, so the run stops early.
const STEPS: u64 = 3;

/// Every template with a test below.
const TESTED: [&str; 7] = [
    "simple-sentences",
    "tiny-bytes",
    "tiny-mlp",
    "tiny-transformer",
    "char-lm",
    "signal-classifier",
    "moe-experts",
];

/// Makes a project from `template`, checks its graph, trains [`STEPS`] steps of its recipe
/// and evaluates the run on the split `validation`.
fn goes_all_the_way(template: &str) {
    assert!(TESTED.contains(&template), "{template} is not in the list");
    let scratch = Scratch::new(&format!("template-{template}"));
    let core = live(&scratch.path("home"));
    let project = new_project_from(&core, &scratch.path("lab"), template);
    assert_eq!(project.graphs, ["graphs/main.json"]);
    assert_eq!(project.recipes, ["recipes/default.json"]);

    // The graph on its own, and the graph as its recipe uses it.
    let graph = core.load_graph(&project, "graphs/main.json").unwrap();
    let check = core
        .check_graph(&project, &graph, None, &TaskContext::detached())
        .unwrap();
    assert!(check.problems.is_empty(), "{:?}", check.problems);
    assert!(check.parameter_count.unwrap() > 0);
    // The window can say it of every block and of everything that comes out of the model.
    assert_eq!(check.node_parameters.len(), graph.nodes.len());
    let together: u64 = check.node_parameters.values().sum();
    assert_eq!(Some(together), check.parameter_count);
    for output in &graph.outputs {
        assert!(check.port_types.contains_key(output), "{output:?}");
    }
    let opened = core.core().open_project(&project.folder).unwrap();
    let recipe: Recipe = core
        .core()
        .load_recipe(&opened, "recipes/default.json")
        .unwrap();
    let ready = core.core().check(&opened, &recipe).unwrap();
    assert_eq!(Some(ready.parameter_count), check.parameter_count);

    // A few steps of the recipe as it is.
    assert!(recipe.steps > STEPS);
    let options = RunOptions {
        stop_after: Some(STEPS),
        ..RunOptions::default()
    };
    let ticket = core.start_run_with(&project, &recipe, options).unwrap();
    let (events, end) = follow(&ticket.feed, |_| {});
    assert_eq!(end, JobEnd::Cancelled, "{events:?}");
    assert_eq!(steps(&events), (1..=STEPS).collect::<Vec<_>>());
    for event in &events {
        if let Event::Step { step, loss, .. } = event {
            assert!(loss.is_finite() && *loss > 0.0, "step {step}: {loss}");
        }
    }
    let runs = core.runs(&project).unwrap();
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0].run, ticket.run);
    assert_eq!(runs[0].state, RunState::Cancelled);
    assert!(runs[0].has_checkpoint);

    // The held-back data of the template.
    let report = core
        .core()
        .evaluate_run(
            &opened,
            ticket.run.as_str(),
            &EvaluateOptions::split("validation"),
        )
        .unwrap();
    assert_eq!(report.step, STEPS);
    assert_eq!(report.split, "validation");
    assert!(!report.trained_on && !report.other_data);
    assert!(report.batches >= 1);
    assert_eq!(
        report.batches,
        report.sequences.div_ceil(u64::from(recipe.batch))
    );
    assert_eq!(Some(report.sequence_length), ready.sequence_length);
    assert!(report.loss.is_finite() && report.loss > 0.0);
    let accuracy = report.accuracy().unwrap();
    assert!((0.0..=1.0).contains(&accuracy), "{accuracy}");
}

#[test]
fn every_template_has_a_test_here() {
    let scratch = Scratch::new("template-list");
    let core = live(&scratch.path("home"));
    let templates = core.templates().unwrap();
    let ids: Vec<&str> = templates
        .iter()
        .map(|template| template.id.as_str())
        .collect();
    assert_eq!(ids, TESTED);
}

#[test]
fn simple_sentences_go_all_the_way() {
    goes_all_the_way("simple-sentences");
}

#[test]
fn tiny_bytes_goes_all_the_way() {
    goes_all_the_way("tiny-bytes");
}

#[test]
fn tiny_mlp_goes_all_the_way() {
    goes_all_the_way("tiny-mlp");
}

#[test]
fn tiny_transformer_goes_all_the_way() {
    goes_all_the_way("tiny-transformer");
}

#[test]
fn char_lm_goes_all_the_way() {
    goes_all_the_way("char-lm");
}

#[test]
fn signal_classifier_goes_all_the_way() {
    goes_all_the_way("signal-classifier");
}

#[test]
fn moe_experts_goes_all_the_way() {
    goes_all_the_way("moe-experts");
}
