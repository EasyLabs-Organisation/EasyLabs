//! Large graphs: only what is in sight is drawn and put into the
//! accessibility tree, nothing is measured or described again in frames without a change,
//! and nodes out of sight stay reachable with the keyboard and the search.

mod common;

use common::{App, harness, id};
use easylabs_graph_model::testing::{GraphShape, shaped_graph};
use easylabs_graph_model::{CanvasRect, EditLabel, Entry, Focus, GraphDoc, ScreenVec, WireEnd};
use easylabs_graph_view::{CanvasStats, ViewRequest, jump_to_node};
use egui::accesskit::Role;
use egui::{Key, Modifiers};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT as _, Queryable as _};

const NODES: usize = 4096;

/// A chain of `nodes` nodes in a square grid, with its catalog.
fn large(nodes: usize) -> App {
    let synthetic = shaped_graph(GraphShape::Chain, nodes, 7);
    let (doc, report) =
        GraphDoc::new(synthetic.graph, synthetic.layout).expect("a valid synthetic graph");
    assert!(report.unplaced.is_empty());
    let mut app = App::with_doc(doc);
    app.catalog = synthetic.catalog;
    app.limits.max_nodes = nodes * 2;
    app
}

/// The nodes whose box touches the canvas as it is shown now.
fn in_sight(app: &App) -> usize {
    let output = app.last();
    let visible: CanvasRect = output.projection.rect_to_canvas(output.rect);
    app.cache.visible_nodes(visible).len()
}

/// Gives the canvas the keyboard focus.
fn focus_canvas(harness: &mut Harness<'_, App>) {
    let canvas = harness.state().last().id;
    harness
        .ctx
        .memory_mut(|memory| memory.request_focus(canvas));
    harness.run();
}

/// Whether the node `node` has an element in the tree (the status line may say its name too).
fn in_tree(harness: &Harness<'_, App>, node: &str) -> bool {
    harness
        .query_all_by_label(&label(node))
        .any(|found| found.accesskit_node().role() == Role::Group)
}

fn stats(harness: &Harness<'_, App>) -> CanvasStats {
    harness.state().last().stats
}

/// The name of a node of the synthetic graph in the tree.
fn label(node: &str) -> String {
    let title = if node == "node_0" { "Source" } else { "Mix" };
    format!("{node} \u{2013} {title}")
}

/// A harness that shows about 50 of the nodes: the zoom goes down from 1 until at least 45
/// are in sight.
fn about_fifty() -> Harness<'static, App> {
    let mut harness = harness(large(NODES));
    let mut zoom = 1.0;
    while in_sight(harness.state()) < 45 && zoom > 0.3 {
        zoom -= 0.05;
        harness.state_mut().state.view.zoom = zoom;
        harness.run();
    }
    harness
}

#[test]
fn of_four_thousand_nodes_only_those_in_sight_are_drawn() {
    let harness = about_fifty();
    let shown = in_sight(harness.state());
    assert!((45..=60).contains(&shown), "{shown} nodes in sight");
    let drawn = stats(&harness).nodes_drawn;
    assert!(
        drawn <= 60,
        "{drawn} of {NODES} nodes drawn, {shown} in sight"
    );
    assert!(
        drawn >= shown,
        "every node in sight is drawn: {drawn} < {shown}"
    );
}

#[test]
fn only_what_is_near_the_view_is_in_the_accessibility_tree() {
    let harness = about_fifty();
    let elements = stats(&harness).a11y_elements;
    assert!(
        elements < NODES / 4,
        "{elements} elements in the tree for {NODES} nodes"
    );
    assert!(harness.query_by_label(&label("node_1")).is_some());
    assert!(harness.query_by_label(&label("node_4000")).is_none());
}

#[test]
fn a_small_graph_has_every_node_in_the_tree() {
    let mut app = large(40);
    app.state.view.zoom = 2.0;
    let harness = harness(app);
    assert!(
        in_sight(harness.state()) < 40,
        "some nodes are out of sight"
    );
    for index in 0..40 {
        assert!(
            harness
                .query_by_label(&label(&format!("node_{index}")))
                .is_some(),
            "node_{index}"
        );
    }
}

#[test]
fn a_node_out_of_sight_is_reached_with_the_arrow_keys() {
    let mut harness = harness(large(NODES));
    focus_canvas(&mut harness);
    harness.state_mut().state.focus = Focus::Node(id("node_0"));
    harness.state_mut().state.view.pan = ScreenVec::new(40.0, 40.0);
    harness.run();
    let canvas = harness.state().last().rect;
    // Far to the right: the grid has 64 columns, the window shows about four.
    for _ in 0..20 {
        harness.key_press(Key::ArrowRight);
        harness.run();
    }
    let Focus::Node(node) = harness.state().state.focus.clone() else {
        panic!("the focus is on a node");
    };
    assert_ne!(node, id("node_0"));
    let drawn = harness.state().node_rect(node.as_str());
    assert!(canvas.contains_rect(drawn), "the view follows the focus");
    let name = label(node.as_str());
    let found = harness
        .query_all_by_label(&name)
        .find(|found| found.accesskit_node().role() == Role::Group)
        .expect("the node is in the tree");
    let tree = harness
        .get_by_label("Model graph \u{201c}synthetic\u{201d}")
        .accesskit_node()
        .active_descendant()
        .expect("the canvas names the element in focus");
    assert_eq!(tree.id(), found.accesskit_node().id());
}

#[test]
fn a_node_out_of_sight_is_found_and_jumped_to() {
    let mut harness = about_fifty();
    let target = id("node_4000");
    assert!(harness.query_by_label(&label("node_4000")).is_none());
    let found = easylabs_graph_model::find_nodes(
        &harness.state().doc,
        &harness.state().catalog,
        "node_4000",
    );
    assert_eq!(found, vec![target.clone()]);
    let ctx = harness.ctx.clone();
    jump_to_node(&ctx, "synthetic", target.clone());
    harness.run();
    let app = harness.state();
    assert_eq!(app.state.focus, Focus::Node(target.clone()));
    assert!(app.last().rect.contains_rect(app.node_rect("node_4000")));
    assert!(in_tree(&harness, "node_4000"));
    let keys = app.announced();
    assert!(keys.iter().any(|key| key.starts_with("graph.")), "{keys:?}");
    assert!(
        harness.ctx.memory(|memory| memory.has_focus(app.last().id)),
        "the canvas takes the keyboard after a jump"
    );
}

#[test]
fn ctrl_f_asks_the_area_for_the_search() {
    let mut harness = harness(large(40));
    focus_canvas(&mut harness);
    harness.key_press_modifiers(Modifiers::COMMAND, Key::F);
    harness.run();
    let asked = harness
        .state()
        .outputs
        .iter()
        .any(|output| output.view_requests.contains(&ViewRequest::Find));
    assert!(asked);
}

#[test]
fn moving_one_node_computes_one_node_and_measures_none() {
    let mut harness = about_fifty();
    focus_canvas(&mut harness);
    harness.state_mut().state.focus = Focus::Node(id("node_10"));
    harness.state_mut().state.selection.set([id("node_10")]);
    harness.run();
    let recomputed = harness.state().cache.recomputed_nodes();
    let frames = harness.state().outputs.len();
    harness.key_press_modifiers(Modifiers::COMMAND, Key::ArrowDown);
    harness.run();
    let app = harness.state();
    assert_eq!(app.history.undo_len(), 1, "one nudge");
    assert_eq!(app.cache.recomputed_nodes() - recomputed, 1);
    let measured: usize = app
        .outputs
        .iter()
        .skip(frames)
        .map(|output| output.stats.measured_nodes)
        .sum();
    assert_eq!(measured, 0, "a move changes no text");
}

#[test]
fn unwiring_one_node_measures_that_node() {
    let mut harness = about_fifty();
    let app = harness.state_mut();
    let node = app.doc.node(&id("node_10")).expect("node_10").clone();
    let input = node.inputs.keys().next().expect("node_10 reads").clone();
    let to = WireEnd::Input {
        node: node.id,
        input,
    };
    let edit = app.doc.plan_disconnect(&to).expect("node_10 is wired");
    let entry = Entry {
        edit,
        label: EditLabel::Disconnect,
        merge: None,
    };
    app.history.commit(&mut app.doc, entry).expect("applies");
    let frames = app.outputs.len();
    harness.run();
    let measured: usize = harness
        .state()
        .outputs
        .iter()
        .skip(frames)
        .map(|output| output.stats.measured_nodes)
        .sum();
    assert_eq!(measured, 1, "only the unwired node is measured again");
}

#[test]
fn a_frame_without_a_change_measures_and_describes_nothing() {
    let mut harness = about_fifty();
    let first = stats(&harness);
    assert!(first.a11y_elements > 0);
    harness.hover_at(egui::pos2(300.0, 300.0));
    harness.run();
    let again = stats(&harness);
    assert_eq!(again.measured_nodes, 0);
    assert_eq!(again.a11y_described, 0, "the descriptions are kept");
    assert_eq!(again.a11y_elements, first.a11y_elements);
}

#[test]
fn a_large_graph_at_rest_asks_for_no_frame() {
    let mut harness = about_fifty();
    harness.step();
    assert!(!harness.ctx.has_requested_repaint());
}
