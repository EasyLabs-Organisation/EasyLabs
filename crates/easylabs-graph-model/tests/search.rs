//! Cutting, finding nodes by name and going to a node out of sight.

mod common;

use common::editor::*;
use common::*;
use easylabs_graph_model::{
    CanvasRequest, EditorCommand, EditorContext, Focus, Gesture, ScreenVec, find_nodes,
};
use easylabs_ir::NodeId;

#[test]
fn cut_copies_and_removes_in_one_step() {
    let mut bench = Bench::new(sample_doc());
    let before = snapshot(&bench.doc);
    bench.state.selection.set([NodeId::new("linear_1")]);
    let outcome = bench.command(EditorCommand::Cut);
    let Some(CanvasRequest::CopyText(fragment)) = &outcome.request else {
        panic!("cut asks to put the fragment on the clipboard: {outcome:?}");
    };
    assert!(fragment.contains("linear_1"));
    assert!(!bench.doc.contains(&NodeId::new("linear_1")));
    assert_eq!(bench.history.undo_len(), 1);
    bench.undo();
    assert_eq!(snapshot(&bench.doc), before);

    // Nothing selected and nothing in focus: nothing to cut.
    bench.state.selection.clear();
    bench.state.focus = Focus::None;
    let outcome = bench.command(EditorCommand::Cut);
    assert_eq!(outcome.edit, None);
    assert_eq!(outcome.request, None);
}

#[test]
fn nodes_are_found_by_id_and_by_block_title() {
    let doc = sample_doc();
    let catalog = catalog();
    assert_eq!(
        find_nodes(&doc, &catalog, "LINEAR"),
        vec![NodeId::new("linear_1")]
    );
    assert_eq!(find_nodes(&doc, &catalog, "_1").len(), 3);
    assert!(find_nodes(&doc, &catalog, "  ").is_empty());
    assert!(find_nodes(&doc, &catalog, "nothing like it").is_empty());
}

#[test]
fn a_node_out_of_sight_is_reached_by_search_and_shown() {
    let mut bench = Bench::new(sample_doc());
    let linear = NodeId::new("linear_1");
    let edit = bench
        .doc
        .plan_move(&[(linear.clone(), point(90_000.0, 70_000.0))])
        .unwrap();
    bench.doc.apply(&edit).unwrap();
    bench.cache.sync(&bench.doc, &bench.catalog);
    let rect = bench.cache.node(&linear).unwrap().rect;
    assert!(
        !bench
            .viewport
            .contains(bench.state.view.to_screen(rect.center()))
    );

    let found = find_nodes(&bench.doc, &bench.catalog, "linear");
    let context = EditorContext {
        doc: &bench.doc,
        catalog: &bench.catalog,
        cache: &bench.cache,
        config: &bench.config,
        limits: &bench.limits,
        annotations: None,
        viewport: bench.viewport,
    };
    let outcome = bench.state.focus_node(&context, &found[0]);
    assert_eq!(bench.state.focus, Focus::Node(linear.clone()));
    assert!(
        !outcome.announce.is_empty(),
        "the screen reader hears where"
    );
    let shown = bench.state.view.rect_to_screen(rect);
    assert!(bench.viewport.contains(shown.min) && bench.viewport.contains(shown.max));
    let unknown = bench.state.focus_node(&context, &NodeId::new("ghost"));
    assert_eq!(unknown, Default::default());
}

#[test]
fn choosing_an_element_selects_a_node_and_brings_anything_into_sight() {
    let mut bench = Bench::new(sample_doc());
    bench.state.view.pan = ScreenVec::new(-5000.0, 0.0);
    let context = EditorContext {
        doc: &bench.doc,
        catalog: &bench.catalog,
        cache: &bench.cache,
        config: &bench.config,
        limits: &bench.limits,
        annotations: None,
        viewport: bench.viewport,
    };
    let embedding = NodeId::new("embedding_1");
    let node = Focus::Node(embedding.clone());
    let outcome = bench.state.choose(&context, node.clone());
    assert_eq!(bench.state.focus, node);
    assert!(bench.state.selection.contains(&embedding));
    assert!(!outcome.announce.is_empty(), "it is described");
    let rect = bench.cache.node(&embedding).unwrap().rect;
    let shown = bench.state.view.rect_to_screen(rect);
    assert!(bench.viewport.contains(shown.min) && bench.viewport.contains(shown.max));

    // A port only takes the focus; what is not there changes nothing.
    let port = Focus::Port(linear_x());
    bench.state.choose(&context, port.clone());
    assert_eq!(bench.state.focus, port);
    assert_eq!(bench.state.selection.len(), 1);
    let ghost = Focus::Node(NodeId::new("ghost"));
    let outcome = bench.state.choose(&context, ghost);
    assert_eq!(outcome, Default::default());
    assert_eq!(bench.state.focus, port);
}

#[test]
fn a_drawing_layer_can_start_a_drag_of_nodes() {
    let mut bench = Bench::new(sample_doc());
    let nodes = [NodeId::new("embedding_1"), NodeId::new("linear_1")];
    let grab = bench.node_center("embedding_1");
    bench.state.drag_nodes(&bench.doc, nodes.clone(), grab);
    let Gesture::NodeDrag { origins, .. } = &bench.state.gesture else {
        panic!("a drag begins");
    };
    assert_eq!(origins.len(), 2);
    let to = grab + easylabs_graph_model::CanvasVec::new(40.0, 0.0);
    bench.drag_to(to, Default::default());
    bench.release(to, Default::default());
    let start = layout_for(&sample_graph()).positions;
    let shift = |node: &NodeId| bench.doc.position(node).unwrap().x - start[node][0];
    assert!(shift(&nodes[0]) > 0.0);
    assert_eq!(shift(&nodes[0]), shift(&nodes[1]), "moved together");
    assert_eq!(shift(&NodeId::new("input_ids_1")), 0.0);
    assert_eq!(bench.history.undo_len(), 1, "one step of the history");
}
