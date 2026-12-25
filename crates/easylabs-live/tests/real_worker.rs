//! The gateway with the real core and the real worker process: a project from a template,
//! a check, a run that stops, goes on and finishes, and the same result as the command
//! line computes for the same project.
//!
//! The worker and the command line are the programs of this build; `cargo test
//! --workspace` builds them.

mod common;

use common::{Scratch, easylabs, follow, live, new_project, steps};
use easylabs_core::RunOptions;
use easylabs_graph_model::DocStamp;
use easylabs_ir::{Event, Graph, NodeId, PortRef, Recipe, RunStatus};
use easylabs_workbench::{Core, Diagnosis, JobEnd, RunState, RunTable, TaskContext};
use std::time::Duration;

#[test]
fn a_run_through_the_window_ends_where_the_command_line_ends() {
    let scratch = Scratch::new("same-result");
    let home = scratch.path("home");
    let lab = scratch.path("lab");
    let core = live(&home);
    let project = new_project(&core, &lab);
    assert_eq!(project.graphs, ["graphs/main.json"]);
    assert_eq!(project.recipes, ["recipes/default.json"]);
    assert_eq!(
        project.profile.profile(),
        Some(easylabs_ir::SafetyProfile::Learning)
    );

    // Check: the graph of the template can run.
    let graph = core.load_graph(&project, "graphs/main.json").unwrap();
    let check = core
        .check_graph(&project, &graph, None, &TaskContext::detached())
        .unwrap();
    assert!(check.problems.is_empty(), "{:?}", check.problems);
    assert!(check.parameter_count.unwrap() > 0);
    let devices = core.devices(&TaskContext::detached()).unwrap();
    assert!(!devices.is_empty());

    // A run that stops after 10 of its 30 steps, as if the user had stopped it there.
    let opened = core.core().open_project(&project.folder).unwrap();
    let recipe: Recipe = core
        .core()
        .load_recipe(&opened, "recipes/default.json")
        .unwrap();
    let ticket = core
        .start_run_with(
            &project,
            &recipe,
            RunOptions {
                stop_after: Some(10),
                ..RunOptions::default()
            },
        )
        .unwrap();
    assert_eq!(core.active_jobs().len(), 1);
    let (events, end) = follow(&ticket.feed, |_| {});
    assert_eq!(end, JobEnd::Cancelled);
    assert!(matches!(
        events.first(),
        Some(Event::Started { step: 0, .. })
    ));
    assert_eq!(steps(&events), (1..=10).collect::<Vec<_>>());
    assert!(core.active_jobs().is_empty());
    let runs = core.runs(&project).unwrap();
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0].run, ticket.run);
    assert_eq!(runs[0].state, RunState::Cancelled);
    assert!(runs[0].state.can_resume());
    assert_eq!(runs[0].last_step, Some(10));
    assert!(runs[0].has_checkpoint);
    assert_eq!(runs[0].graph.as_deref(), Some("graphs/main.json"));

    // It goes on from its checkpoint and finishes.
    let resumed = core.resume_run(&project, &ticket.run, false).unwrap();
    assert_eq!(resumed.run, ticket.run);
    let (events, end) = follow(&resumed.feed, |_| {});
    assert_eq!(end, JobEnd::Finished);
    assert!(matches!(
        events.first(),
        Some(Event::Started { step: 10, .. })
    ));
    assert_eq!(steps(&events), (11..=30).collect::<Vec<_>>());
    let finished = core.runs(&project).unwrap().remove(0);
    assert_eq!(finished.state, RunState::Finished);
    assert!(finished.state.has_result());
    assert_eq!(finished.last_step, Some(30));
    let window_loss = finished.last_loss.unwrap();
    let detail = core.run_detail(&project, &ticket.run).unwrap();
    assert_eq!(detail.log.status, RunStatus::Finished);
    assert_eq!(detail.recipe, recipe);

    // The command line runs the same recipe of the same project in one go.
    let folder = project.folder.to_str().unwrap();
    let output = easylabs(&home, &["run", "--project", folder]);
    let text = String::from_utf8_lossy(&output.stdout);
    assert!(text.contains("finished after 30 steps"), "{text}");
    let runs = core.runs(&project).unwrap();
    assert_eq!(runs.len(), 2);
    let by_cli = runs.iter().find(|run| run.run != ticket.run).unwrap();
    assert_eq!(by_cli.state, RunState::Finished);
    assert_eq!(by_cli.last_step, Some(30));
    assert_eq!(
        by_cli.last_loss.unwrap().to_bits(),
        window_loss.to_bits(),
        "the window computed {window_loss}, the command line {:?}",
        by_cli.last_loss
    );

    // The run table of the window shows both as finished.
    let table = RunTable::from_summaries(&runs);
    assert!(
        table
            .rows()
            .iter()
            .all(|row| row.state == RunState::Finished)
    );
    drop(core);
}

#[test]
fn a_check_brings_the_shapes_the_numbers_and_the_place_of_every_problem_to_the_window() {
    let scratch = Scratch::new("check");
    let core = live(&scratch.path("home"));
    let project = new_project(&core, &scratch.path("lab"));
    let mut graph = core.load_graph(&project, "graphs/main.json").unwrap();
    let check = |graph: &Graph| {
        core.check_graph(&project, graph, None, &TaskContext::detached())
            .unwrap()
    };
    let output = |node: &str| PortRef {
        node: NodeId::new(node),
        port: "out".to_owned(),
    };
    let sound = check(&graph);
    assert!(sound.problems.is_empty(), "{:?}", sound.problems);
    assert_eq!(
        sound.port_types[&output("hidden")].to_string(),
        "f32[batch, 16, 64]"
    );
    assert_eq!(sound.node_parameters[&NodeId::new("hidden")], 32 * 64 + 64);
    assert_eq!(sound.node_parameters[&NodeId::new("act")], 0);
    let together: u64 = sound.node_parameters.values().sum();
    assert_eq!(sound.parameter_count, Some(together));

    // An input without a connection, and further behind a setting without a value.
    for node in &mut graph.nodes {
        match node.id.as_str() {
            "act" => node.inputs.clear(),
            "scores" => node.params.clear(),
            _ => {}
        }
    }
    let broken = check(&graph);
    let (_, problems) = Diagnosis::from_check(&broken, DocStamp::default());
    let places: Vec<String> = problems
        .iter()
        .map(|problem| problem.place.to_string())
        .collect();
    assert_eq!(
        places,
        ["parameter vocab of node scores", "input x of node act"]
    );
    // What is known in front of the problems is there all the same.
    assert_eq!(
        broken.port_types.keys().collect::<Vec<_>>(),
        [&output("emb"), &output("hidden"), &output("ids")]
    );
    assert_eq!(broken.node_parameters.len(), 3);
    assert_eq!(broken.parameter_count, None);
}

#[test]
fn a_job_stopped_in_the_window_ends_cancelled_and_goes_on_from_its_checkpoint() {
    let scratch = Scratch::new("cancel");
    let home = scratch.path("home");
    let lab = scratch.path("lab");
    let core = live(&home);
    let project = new_project(&core, &lab);
    let opened = core.core().open_project(&project.folder).unwrap();
    let mut recipe = core
        .core()
        .load_recipe(&opened, "recipes/default.json")
        .unwrap();
    // As long as the learning profile allows, so that the run is still going when the
    // request to stop arrives after its first step.
    recipe.steps = 2_000;
    recipe.checkpoint_every = 2_000;
    let ticket = core.start_run(&project, &recipe, false).unwrap();
    let mut asked = false;
    let (events, end) = follow(&ticket.feed, |event| {
        if matches!(event, Event::Step { .. }) && !asked {
            asked = true;
            core.cancel_job(ticket.job).unwrap();
            assert_eq!(core.active_jobs().len(), 1, "the job ends when it says so");
        }
    });
    assert_eq!(end, JobEnd::Cancelled);
    let stopped_at = *steps(&events).last().unwrap();
    assert!(stopped_at < 2_000);
    assert!(matches!(events.last(), Some(Event::Cancelled { .. })));
    assert!(core.active_jobs().is_empty());
    assert!(core.wait_for_jobs(Duration::ZERO));
    assert_eq!(
        core.cancel_job(ticket.job).unwrap_err().code,
        "EL-CORE-020",
        "a job that ended cannot be stopped again"
    );
    let run = core.runs(&project).unwrap().remove(0);
    assert_eq!(run.state, RunState::Cancelled);
    assert_eq!(run.last_step, Some(stopped_at));
    assert!(run.has_checkpoint, "stopping writes a checkpoint");

    // Going on starts at the step where it stopped; stopping again and waiting for the
    // jobs, as closing the window does, leaves no job behind.
    let resumed = core.resume_run(&project, &ticket.run, false).unwrap();
    let mut asked = false;
    let (events, end) = follow(&resumed.feed, |event| {
        if matches!(event, Event::Step { .. }) && !asked {
            asked = true;
            for active in core.active_jobs() {
                core.cancel_job(active.job).unwrap();
            }
        }
    });
    assert_eq!(end, JobEnd::Cancelled);
    assert!(matches!(
        events.first(),
        Some(Event::Started { step, .. }) if *step == stopped_at
    ));
    assert!(core.wait_for_jobs(Duration::ZERO));
}
