//! A run record accepts only a recipe, a graph and a log that belong together.

mod common;

use common::*;
use easylabs_compare::{CompareError, CurveOptions, RunRecord, RunState};
use easylabs_ir::{Graph, JsonFile, ParamValue, SafetyProfile};

fn losses() -> Vec<f64> {
    vec![2.0, 1.5, 1.2, 1.0]
}

fn make(
    manifest: easylabs_ir::RunManifest,
    recipe: &easylabs_ir::Recipe,
    graph: &Graph,
    events: Vec<easylabs_ir::Event>,
) -> Result<RunRecord, CompareError> {
    RunRecord::new(
        manifest,
        recipe.clone(),
        graph.clone(),
        &log(events),
        &learning_limits(),
        &compare_limits(),
    )
}

fn good_recipe() -> easylabs_ir::Recipe {
    let mut recipe = recipe();
    recipe.steps = 4;
    recipe
}

#[test]
fn a_record_gives_back_what_it_was_made_from() {
    let record = record("run-a", &recipe(), &graph(), &losses());
    assert_eq!(record.run_id(), "run-a");
    assert_eq!(record.recipe().steps, 4);
    assert_eq!(record.graph(), &graph());
    assert_eq!(record.manifest().run_id, "run-a");
    assert_eq!(record.summary().state, RunState::Finished);
    assert_eq!(record.summary().planned_steps, Some(4));
    assert_eq!(record.curve().points().len(), 4);
    assert_eq!(record.curve_points(&CurveOptions::none()).unwrap().len(), 4);
}

#[test]
fn a_recipe_that_is_not_the_pinned_one_is_refused() {
    let recipe = good_recipe();
    let mut changed = recipe.clone();
    changed
        .optimizer
        .params
        .insert("lr".into(), ParamValue::Float(0.5));
    let manifest = pinned_manifest("run-a", &recipe, &graph());
    let error = make(
        manifest,
        &changed,
        &graph(),
        complete_events("run-a", &losses()),
    )
    .unwrap_err();
    assert_eq!(error, CompareError::PinMismatch { what: "recipe" });
    assert_eq!(error.code(), "EL-CMP-009");
}

#[test]
fn a_graph_that_is_not_the_pinned_one_is_refused() {
    let recipe = good_recipe();
    let mut changed = graph();
    changed.name = "another".into();
    let manifest = pinned_manifest("run-a", &recipe, &graph());
    let error = make(
        manifest,
        &recipe,
        &changed,
        complete_events("run-a", &losses()),
    )
    .unwrap_err();
    assert_eq!(error, CompareError::PinMismatch { what: "graph" });
}

#[test]
fn a_manifest_with_invalid_values_is_refused() {
    let recipe = good_recipe();
    let mut manifest = pinned_manifest("run-a", &recipe, &graph());
    manifest.profile = SafetyProfile::Free;
    manifest.free_profile_confirmed = false;
    let error = make(
        manifest,
        &recipe,
        &graph(),
        complete_events("run-a", &losses()),
    )
    .unwrap_err();
    assert!(matches!(
        error,
        CompareError::InvalidFile {
            what: "run manifest",
            ..
        }
    ));
    assert_eq!(error.code(), "EL-CMP-010");

    let mut manifest = pinned_manifest("run-a", &recipe, &graph());
    manifest.dataset_sha256 = "not a checksum".into();
    let error = make(
        manifest,
        &recipe,
        &graph(),
        complete_events("run-a", &losses()),
    )
    .unwrap_err();
    assert!(matches!(
        error,
        CompareError::InvalidFile {
            what: "run manifest",
            ..
        }
    ));
}

#[test]
fn a_recipe_with_invalid_values_is_refused() {
    let mut recipe = good_recipe();
    recipe.steps = 0;
    let manifest = pinned_manifest("run-a", &recipe, &graph());
    let error = make(manifest, &recipe, &graph(), vec![started("run-a", 0)]).unwrap_err();
    assert!(matches!(
        error,
        CompareError::InvalidFile { what: "recipe", .. }
    ));
}

#[test]
fn a_log_of_another_run_or_beyond_the_plan_is_refused() {
    let recipe = good_recipe();
    let manifest = pinned_manifest("run-a", &recipe, &graph());
    let error = make(
        manifest.clone(),
        &recipe,
        &graph(),
        complete_events("run-b", &losses()),
    )
    .unwrap_err();
    assert_eq!(error.code(), "EL-CMP-008");

    let mut too_long = losses();
    too_long.push(0.9);
    let error = make(
        manifest,
        &recipe,
        &graph(),
        complete_events("run-a", &too_long),
    )
    .unwrap_err();
    assert!(matches!(
        error,
        CompareError::BeyondPlan {
            found: 5,
            planned: 4,
            ..
        }
    ));
}

#[test]
fn a_graph_with_a_node_twice_or_too_many_nodes_is_refused() {
    let recipe = good_recipe();
    let mut twice = graph();
    twice.nodes.push(twice.nodes[0].clone());
    let manifest = pinned_manifest("run-a", &recipe, &twice);
    let error = make(
        manifest,
        &recipe,
        &twice,
        complete_events("run-a", &losses()),
    )
    .unwrap_err();
    assert_eq!(error.code(), "EL-CMP-013");

    let mut limits = compare_limits();
    limits.max_graph_nodes = 1;
    let manifest = pinned_manifest("run-a", &recipe, &graph());
    let error = RunRecord::new(
        manifest,
        recipe,
        graph(),
        &log(complete_events("run-a", &losses())),
        &learning_limits(),
        &limits,
    )
    .unwrap_err();
    assert_eq!(error.code(), "EL-CMP-012");
}

#[test]
fn an_unfinished_run_is_a_record_too() {
    let recipe = good_recipe();
    let manifest = pinned_manifest("run-a", &recipe, &graph());
    let mut events = vec![started("run-a", 0)];
    events.extend(steps_from(1, &[2.0, 1.5]));
    let record = make(manifest, &recipe, &graph(), events).unwrap();
    assert_eq!(record.summary().state, RunState::Incomplete);
    assert_eq!(record.summary().steps_done, 2);
}

#[test]
fn the_recipe_fingerprint_is_the_one_of_the_format() {
    // The record relies on JsonFile::fingerprint; this keeps the two in step.
    let recipe = good_recipe();
    let record = make(
        pinned_manifest("run-a", &recipe, &graph()),
        &recipe,
        &graph(),
        complete_events("run-a", &losses()),
    )
    .unwrap();
    assert_eq!(
        record.manifest().recipe_sha256,
        recipe.fingerprint().unwrap()
    );
}
