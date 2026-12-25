//! The mouse: clicking, dragging nodes and wires, the selection frame, panning and zooming.

mod common;

use common::editor::*;
use common::*;
use easylabs_graph_model::{
    CanvasPoint, CanvasRequest, CanvasVec, Edit, EditLabel, EditorCommand, Focus, Gesture,
    GraphDoc, HitTarget, MergeKey, Modifiers, PointerButton, PointerEvent, ScreenVec, WireEnd,
};
use easylabs_ir::NodeId;

fn id(name: &str) -> NodeId {
    NodeId::new(name)
}

fn with_relu() -> Bench {
    let mut graph = sample_graph();
    graph.nodes.push(node("relu_1", "std.relu", &[], &[]));
    let mut layout = layout_for(&graph);
    layout.positions.insert(id("relu_1"), [200.0, 300.0]);
    let (doc, _) = GraphDoc::new(graph, layout).unwrap();
    Bench::new(doc)
}

fn relu_input() -> WireEnd {
    WireEnd::Input {
        node: id("relu_1"),
        input: "x".to_owned(),
    }
}

#[test]
fn dragging_from_an_output_to_an_input_connects() {
    let mut bench = with_relu();
    let from = bench.output_at("input_ids_1", "out");
    let to = bench.input_at("relu_1", "x");
    let outcomes = bench.drag(from, to);
    assert!(outcomes[..2].iter().all(|outcome| outcome.edit.is_none()));
    assert!(matches!(bench.state.gesture, Gesture::Idle));
    let entry = outcomes[2].edit.clone().expect("the release connects");
    assert_eq!(entry.label, EditLabel::Connect);
    assert_eq!(
        entry.edit,
        Edit::Connect {
            to: relu_input(),
            from: port("input_ids_1", "out"),
            replaced: None,
        }
    );
    assert_eq!(keys(&outcomes[2].announce), ["graph.connect.done"]);
}

#[test]
fn the_wire_being_dragged_shows_whether_it_may_end_there() {
    let mut bench = with_relu();
    let none = Modifiers::default();
    bench.press(bench.output_at("embedding_1", "out"), none);
    bench.drag_to(bench.input_at("relu_1", "x"), none);
    let context = easylabs_graph_model::EditorContext {
        doc: &bench.doc,
        catalog: &bench.catalog,
        cache: &bench.cache,
        config: &bench.config,
        limits: &bench.limits,
        annotations: None,
        viewport: bench.viewport,
    };
    let (end, verdict) = bench.state.drop_target(&context).expect("over an input");
    assert_eq!(end, relu_input());
    assert!(verdict.is_ok());
}

#[test]
fn dropping_a_wire_on_empty_canvas_does_nothing() {
    let mut bench = with_relu();
    let from = bench.output_at("input_ids_1", "out");
    let outcomes = bench.drag(from, CanvasPoint::new(900.0, 700.0));
    assert!(
        outcomes
            .iter()
            .all(|outcome| outcome.edit.is_none() && outcome.announce.is_empty())
    );
    assert!(matches!(bench.state.gesture, Gesture::Idle));
}

#[test]
fn a_refused_drop_says_why() {
    let mut bench = with_relu();
    let from = bench.output_at("embedding_1", "out");
    let to = bench.input_at("embedding_1", "x");
    let outcomes = bench.drag(from, to);
    assert!(outcomes[2].edit.is_none());
    assert_eq!(
        keys(&outcomes[2].announce),
        ["graph.connect.refused.same_node"]
    );
}

#[test]
fn dragging_a_wired_input_away_detaches_or_moves_the_wire() {
    let mut bench = with_relu();
    let linear_x = bench.input_at("linear_1", "x");
    let outcomes = bench.drag(linear_x, CanvasPoint::new(900.0, 700.0));
    let entry = outcomes[2]
        .edit
        .clone()
        .expect("dropping on nothing disconnects");
    assert_eq!(entry.label, EditLabel::Disconnect);
    bench.undo();
    let outcomes = bench.drag(linear_x, bench.input_at("relu_1", "x"));
    let entry = outcomes[2]
        .edit
        .clone()
        .expect("dropping on another input moves the wire");
    assert_eq!(entry.label, EditLabel::Connect);
    let linear_end = WireEnd::Input {
        node: id("linear_1"),
        input: "x".to_owned(),
    };
    assert!(bench.doc.source_of(&linear_end).is_none());
    assert_eq!(
        bench.doc.source_of(&relu_input()),
        Some(&port("embedding_1", "out"))
    );
    assert_eq!(bench.history.undo_len(), 1, "one step");
}

#[test]
fn dropping_on_the_free_output_slot_adds_a_model_output() {
    let mut bench = with_relu();
    let free = bench
        .cache
        .slot_position(1)
        .expect("a free slot after the one output");
    let outcomes = bench.drag(bench.output_at("embedding_1", "out"), free);
    assert_eq!(
        outcomes[2].edit.clone().unwrap().label,
        EditLabel::AddOutput
    );
    assert_eq!(bench.doc.graph().outputs[1], port("embedding_1", "out"));
}

#[test]
fn dragging_a_node_is_one_merging_step() {
    let mut bench = Bench::new(sample_doc());
    let none = Modifiers::default();
    let start = bench.node_center("embedding_1");
    let before = bench.doc.position(&id("embedding_1")).unwrap();
    bench.press(start, none);
    let first = bench.drag_to(
        start + easylabs_graph_model::CanvasVec::new(30.0, 0.0),
        none,
    );
    let second = bench.drag_to(
        start + easylabs_graph_model::CanvasVec::new(50.0, 20.0),
        none,
    );
    bench.release(
        start + easylabs_graph_model::CanvasVec::new(50.0, 20.0),
        none,
    );
    let (first, second) = (first.edit.unwrap(), second.edit.unwrap());
    assert!(matches!(first.merge, Some(MergeKey::Drag(_))));
    assert_eq!(first.merge, second.merge);
    assert_eq!(second.label, EditLabel::MoveNodes { count: 1 });
    assert_eq!(bench.history.undo_len(), 1);
    let after = bench.doc.position(&id("embedding_1")).unwrap();
    assert_eq!((after.x - before.x, after.y - before.y), (50.0, 20.0));
    // A second drag is a step of its own.
    let start = bench.node_center("embedding_1");
    bench.press(start, none);
    let third = bench.drag_to(
        start + easylabs_graph_model::CanvasVec::new(0.0, 10.0),
        none,
    );
    bench.release(
        start + easylabs_graph_model::CanvasVec::new(0.0, 10.0),
        none,
    );
    assert_ne!(third.edit.unwrap().merge, first.merge);
    assert_eq!(bench.history.undo_len(), 2);
    bench.undo();
    bench.undo();
    assert_eq!(bench.doc.position(&id("embedding_1")).unwrap(), before);
}

/// A hand trembles while it clicks. What is clicked stays where the person put it, or the graph
/// would count as changed after a look at a node, and a wire would be gone.
#[test]
fn a_trembling_click_moves_no_node_and_takes_no_wire_away() {
    let mut bench = Bench::new(sample_doc());
    for zoom in [0.25, 1.0, 2.0] {
        bench.state.view.zoom = zoom;
        // Two or three points on the screen, whatever the zoom.
        let tremble = CanvasVec::new(-3.0 / zoom, 1.0 / zoom);
        let node = bench.node_center("embedding_1");
        let input = bench.input_at("linear_1", "x");
        let output = bench.output_at("embedding_1", "out");
        for at in [node, input, output] {
            let outcomes = bench.drag(at, at + tremble);
            let is_quiet = outcomes.iter().all(|outcome| outcome.edit.is_none());
            assert!(is_quiet, "at {at:?}, zoom {zoom}: {outcomes:?}");
        }
    }
    assert_eq!(bench.doc.revision(), 0);
}

/// Once a node follows the pointer it can be put down anywhere, also close to where it was.
#[test]
fn a_drag_ends_wherever_the_pointer_lets_go() {
    let mut bench = Bench::new(sample_doc());
    let none = Modifiers::default();
    let start = bench.node_center("embedding_1");
    let before = bench.doc.position(&id("embedding_1")).unwrap();
    bench.press(start, none);
    bench.drag_to(start + CanvasVec::new(40.0, 0.0), none);
    bench.drag_to(start + CanvasVec::new(2.0, 0.0), none);
    bench.release(start + CanvasVec::new(2.0, 0.0), none);
    let after = bench.doc.position(&id("embedding_1")).unwrap();
    assert_eq!((after.x - before.x, after.y - before.y), (2.0, 0.0));
    assert_eq!(bench.history.undo_len(), 1);
}

#[test]
fn escape_during_a_node_drag_puts_the_nodes_back_without_a_step() {
    let mut bench = Bench::new(sample_doc());
    let none = Modifiers::default();
    let start = bench.node_center("linear_1");
    let before = bench.doc.position(&id("linear_1")).unwrap();
    bench.press(start, none);
    bench.drag_to(
        start + easylabs_graph_model::CanvasVec::new(70.0, 70.0),
        none,
    );
    bench.command(EditorCommand::Back);
    assert!(matches!(bench.state.gesture, Gesture::Idle));
    assert_eq!(bench.doc.position(&id("linear_1")).unwrap(), before);
    assert_eq!(
        bench.history.undo_len(),
        0,
        "the drag and its return merge into nothing"
    );
}

#[test]
fn a_click_selects_and_focuses_without_an_edit_and_ctrl_toggles() {
    let mut bench = Bench::new(sample_doc());
    let at = bench.node_center("linear_1");
    let outcomes = bench.drag(at, at);
    assert!(outcomes.iter().all(|outcome| outcome.edit.is_none()));
    assert_eq!(bench.state.focus, Focus::Node(id("linear_1")));
    assert!(bench.state.selection.contains(&id("linear_1")) && bench.state.selection.len() == 1);
    let other = bench.node_center("embedding_1");
    bench.press(other, ctrl());
    bench.release(other, ctrl());
    assert_eq!(bench.state.selection.len(), 2);
    bench.press(other, ctrl());
    bench.release(other, ctrl());
    assert!(!bench.state.selection.contains(&id("embedding_1")));
    let empty = CanvasPoint::new(900.0, 700.0);
    bench.drag(empty, empty);
    assert!(
        bench.state.selection.is_empty(),
        "a click on nothing clears the selection"
    );
    assert_eq!(bench.state.focus, Focus::None, "the keys have no target");
}

#[test]
fn a_frame_on_empty_canvas_selects_what_it_touches_and_shift_adds() {
    let mut bench = Bench::new(sample_doc());
    bench.drag(
        CanvasPoint::new(-100.0, -100.0),
        CanvasPoint::new(250.0, 150.0),
    );
    let selected: Vec<&str> = bench.state.selection.iter().map(NodeId::as_str).collect();
    assert_eq!(selected, ["embedding_1", "input_ids_1"]);
    let none = Modifiers::default();
    bench.press(CanvasPoint::new(450.0, -100.0), shift());
    bench.drag_to(CanvasPoint::new(470.0, 150.0), shift());
    assert!(matches!(bench.state.gesture, Gesture::BoxSelect { .. }));
    bench.release(CanvasPoint::new(470.0, 150.0), none);
    assert_eq!(bench.state.selection.len(), 3);
}

#[test]
fn wheel_pans_ctrl_wheel_zooms_about_the_pointer_and_middle_drag_pans() {
    let mut bench = Bench::new(sample_doc());
    let at = bench.screen(CanvasPoint::new(100.0, 100.0));
    let none = Modifiers::default();
    bench.pointer(PointerEvent::Scroll {
        at,
        delta: ScreenVec::new(0.0, -40.0),
        modifiers: none,
    });
    assert_eq!(bench.state.view.pan.y, -40.0);
    bench.pointer(PointerEvent::Scroll {
        at,
        delta: ScreenVec::new(0.0, -40.0),
        modifiers: shift(),
    });
    assert_eq!(
        bench.state.view.pan.x, -40.0,
        "Shift turns the wheel sideways"
    );
    let under = bench.state.view.to_canvas(at);
    bench.pointer(PointerEvent::Scroll {
        at,
        delta: ScreenVec::new(0.0, 100.0),
        modifiers: ctrl(),
    });
    assert!(bench.state.view.zoom > 1.0);
    let still = bench.state.view.to_canvas(at);
    assert!(common::space::close(still.x, under.x) && common::space::close(still.y, under.y));
    bench.pointer(PointerEvent::Zoom { at, factor: 0.5 });
    assert!(bench.state.view.zoom < 1.0);
    let pan = bench.state.view.pan;
    bench.pointer(PointerEvent::Press {
        at,
        button: PointerButton::Middle,
        modifiers: none,
    });
    bench.pointer(PointerEvent::Move {
        at: at + ScreenVec::new(10.0, 5.0),
        modifiers: none,
    });
    bench.pointer(PointerEvent::Release {
        at: at + ScreenVec::new(10.0, 5.0),
        button: PointerButton::Middle,
        modifiers: none,
    });
    assert_eq!(bench.state.view.pan, pan + ScreenVec::new(10.0, 5.0));
    // Space and the primary button pan too, also over a node.
    let pan = bench.state.view.pan;
    let space = Modifiers {
        space: true,
        ..Modifiers::default()
    };
    let node = bench.screen(bench.node_center("linear_1"));
    bench.pointer(PointerEvent::Press {
        at: node,
        button: PointerButton::Primary,
        modifiers: space,
    });
    let outcome = bench.pointer(PointerEvent::Move {
        at: node + ScreenVec::new(-7.0, 0.0),
        modifiers: space,
    });
    assert!(outcome.edit.is_none(), "the node does not move");
    assert_eq!(bench.state.view.pan, pan + ScreenVec::new(-7.0, 0.0));
}

#[test]
fn double_click_on_empty_canvas_asks_for_a_block_and_right_click_for_a_menu() {
    let mut bench = Bench::new(sample_doc());
    let empty = CanvasPoint::new(900.0, 700.0);
    let outcome = bench.pointer(PointerEvent::DoubleClick {
        at: bench.screen(empty),
        button: PointerButton::Primary,
    });
    assert_eq!(outcome.request, Some(CanvasRequest::AddNodeAt(empty)));
    let at = bench.node_center("linear_1");
    let outcome = bench.pointer(PointerEvent::Press {
        at: bench.screen(at),
        button: PointerButton::Secondary,
        modifiers: Modifiers::default(),
    });
    let Some(CanvasRequest::ContextMenu { target, .. }) = outcome.request else {
        panic!("a context menu: {outcome:?}");
    };
    assert!(matches!(
        target,
        HitTarget::NodeBody(_) | HitTarget::NodeHeader(_)
    ));
    assert!(bench.state.selection.contains(&id("linear_1")));
}
