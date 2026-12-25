//! Arranging a large graph without waiting in a frame: a [`LayoutJob`] plans the new places
//! and builds the geometry for them away from the frame (on a worker thread of the host),
//! and the frame only puts the result in place.

mod common;

use common::{App, harness};
use easylabs_graph_model::testing::{GraphShape, shaped_graph};
use easylabs_graph_model::{EditLabel, GeometryCache, GraphDoc};
use easylabs_graph_view::{FlowDirection, LayoutJob, PreparedLayout, arrange, switch_flow};
use egui_kittest::Harness;

/// A densely wired graph of `nodes` nodes in a grid, shown once so that the canvas has
/// measured its texts.
fn shown(nodes: usize) -> Harness<'static, App> {
    let synthetic = shaped_graph(GraphShape::Dense, nodes, 3);
    let (doc, _) = GraphDoc::new(synthetic.graph, synthetic.layout).expect("a valid graph");
    let mut app = App::with_doc(doc);
    app.catalog = synthetic.catalog;
    app.limits.max_nodes = nodes * 2;
    let mut harness = harness(app);
    harness.run();
    harness
}

/// Every node has the same rectangle in both caches.
fn same_geometry(doc: &GraphDoc, left: &GeometryCache, right: &GeometryCache) {
    for node in &doc.graph().nodes {
        let a = left.node(&node.id).map(|geometry| geometry.rect);
        let b = right.node(&node.id).map(|geometry| geometry.rect);
        assert_eq!(a, b, "{}", node.id);
    }
}

fn on_a_worker(job: LayoutJob) -> PreparedLayout {
    std::thread::spawn(move || job.run())
        .join()
        .expect("the worker finishes")
        .expect("the job runs")
}

#[test]
fn a_job_arranges_as_arrange_does_and_is_one_step_of_the_history() {
    let mut harness = shown(120);
    let app = harness.state_mut();
    let flow = FlowDirection::LeftToRight;
    let (mut expected_doc, mut expected_cache) = (app.doc.clone(), app.cache.clone());
    let entry = arrange(&app.doc, &app.catalog, &app.config, &app.cache, flow)
        .expect("arranges")
        .expect("the grid is not the arrangement");
    expected_doc.apply(&entry.edit).expect("applies");
    expected_cache.sync(&expected_doc, &app.catalog);
    let before = app.doc.clone();

    let job = LayoutJob::arrange(&app.doc, &app.catalog, &app.config, &app.cache, flow);
    let prepared = on_a_worker(job);
    let step = prepared
        .install(&mut app.doc, &mut app.cache)
        .expect("the document did not change meanwhile")
        .step;
    assert!(matches!(step.label, EditLabel::MoveNodes { .. }));
    assert_eq!(step.edit, entry.edit);
    assert_eq!(app.doc.graph(), expected_doc.graph());
    for node in &app.doc.graph().nodes {
        assert_eq!(app.doc.position(&node.id), expected_doc.position(&node.id));
    }
    same_geometry(&app.doc, &app.cache, &expected_cache);

    app.history.record(step);
    app.history.undo(&mut app.doc).expect("undoes");
    for node in &before.graph().nodes {
        assert_eq!(app.doc.position(&node.id), before.position(&node.id));
    }
}

#[test]
fn the_frame_after_installing_computes_and_measures_nothing() {
    let mut harness = shown(400);
    let app = harness.state_mut();
    let flow = FlowDirection::LeftToRight;
    let job = LayoutJob::arrange(&app.doc, &app.catalog, &app.config, &app.cache, flow);
    let step = on_a_worker(job)
        .install(&mut app.doc, &mut app.cache)
        .expect("installs")
        .step;
    app.history.record(step);
    let recomputed = app.cache.recomputed_nodes();
    let frames = app.outputs.len();
    harness.run();
    let app = harness.state();
    assert_eq!(
        app.cache.recomputed_nodes(),
        recomputed,
        "the geometry is ready"
    );
    let measured: usize = app.outputs[frames..]
        .iter()
        .map(|output| output.stats.measured_nodes)
        .sum();
    assert_eq!(measured, 0, "a move changes no text");
}

#[test]
fn a_job_for_another_flow_switches_with_ready_geometry() {
    let mut harness = shown(120);
    let app = harness.state_mut();
    let flow = FlowDirection::TopToBottom;
    let (mut expected_doc, mut expected_cache) = (app.doc.clone(), app.cache.clone());
    let entry = switch_flow(&app.doc, &app.catalog, &app.config, &app.cache, flow)
        .expect("the document is left to right");
    expected_doc.apply(&entry.edit).expect("applies");

    let job = LayoutJob::switch_flow(&app.doc, &app.catalog, &app.config, &app.cache, flow);
    let step = on_a_worker(job)
        .install(&mut app.doc, &mut app.cache)
        .expect("installs")
        .step;
    assert_eq!(step.label, EditLabel::SwitchFlow);
    assert_eq!(app.doc.flow(), FlowDirection::TopToBottom);
    app.history.record(step);
    app.settings.flow = flow;
    let recomputed = app.cache.recomputed_nodes();
    harness.run();
    let app = harness.state_mut();
    assert_eq!(
        app.cache.recomputed_nodes(),
        recomputed,
        "the geometry is ready"
    );
    // The frame fitted a cache of its own the same way.
    expected_cache.set_metrics(*app.cache.metrics());
    expected_cache.clear_widths();
    expected_cache.clear_label_widths();
    expected_cache.sync(&expected_doc, &app.catalog);
    same_geometry(&app.doc, &app.cache, &expected_cache);
}

#[test]
fn a_job_does_not_overwrite_an_edit_made_meanwhile() {
    let mut harness = shown(60);
    let app = harness.state_mut();
    let flow = FlowDirection::LeftToRight;
    let job = LayoutJob::arrange(&app.doc, &app.catalog, &app.config, &app.cache, flow);
    let first = app.doc.graph().nodes[0].id.clone();
    let at = app.doc.position(&first).expect("placed");
    let moved = easylabs_graph_model::CanvasPoint::new(at.x + 48.0, at.y);
    let edit = app.doc.plan_move(&[(first.clone(), moved)]).expect("moves");
    app.doc.apply(&edit).expect("applies");
    let revision = app.doc.revision();
    let rect = app.cache.node(&first).map(|geometry| geometry.rect);

    let prepared = on_a_worker(job);
    assert!(prepared.install(&mut app.doc, &mut app.cache).is_none());
    assert_eq!(app.doc.revision(), revision);
    assert_eq!(app.doc.position(&first), Some(moved));
    assert_eq!(app.cache.node(&first).map(|geometry| geometry.rect), rect);
}

#[test]
fn a_job_with_nothing_to_move_installs_nothing() {
    let mut harness = shown(60);
    let app = harness.state_mut();
    let flow = FlowDirection::LeftToRight;
    let job = LayoutJob::arrange(&app.doc, &app.catalog, &app.config, &app.cache, flow);
    let step = on_a_worker(job).install(&mut app.doc, &mut app.cache);
    app.history
        .record(step.expect("the grid is not the arrangement").step);
    let revision = app.doc.revision();
    let again = LayoutJob::arrange(&app.doc, &app.catalog, &app.config, &app.cache, flow);
    let prepared = on_a_worker(again);
    assert!(prepared.changes_nothing());
    assert!(prepared.install(&mut app.doc, &mut app.cache).is_none());
    assert_eq!(app.doc.revision(), revision);
}
