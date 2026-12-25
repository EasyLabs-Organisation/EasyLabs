//! Every row of the key table of the graph editor, as commands on `EditorState`.

mod common;

use common::editor::*;
use common::*;
use easylabs_graph_model::{
    Arg, CanvasRequest, Direction, Edit, EditLabel, EditorCommand, Focus, Msg, PortAddr, WireEnd,
    WireId,
};
use easylabs_ir::{Graph, NodeId};

fn id(name: &str) -> NodeId {
    NodeId::new(name)
}

fn input(node: &str, name: &str) -> PortAddr {
    PortAddr::Input {
        node: id(node),
        input: name.to_owned(),
    }
}

fn output(node: &str, name: &str) -> PortAddr {
    PortAddr::Output {
        node: id(node),
        port: name.to_owned(),
    }
}

/// The sample graph and one unwired `relu_1` below `embedding_1`.
fn with_relu() -> Bench {
    let mut graph = sample_graph();
    graph.nodes.push(node("relu_1", "std.relu", &[], &[]));
    let mut layout = layout_for(&graph);
    layout.positions.insert(id("relu_1"), [200.0, 300.0]);
    let (doc, _) = easylabs_graph_model::GraphDoc::new(graph, layout).unwrap();
    Bench::new(doc)
}

#[test]
fn arrows_move_the_focus_to_the_nearest_node_in_that_direction() {
    let mut bench = with_relu();
    bench.state.focus = Focus::Node(id("input_ids_1"));
    bench.command(EditorCommand::Move(Direction::Right));
    assert_eq!(bench.state.focus, Focus::Node(id("embedding_1")));
    let outcome = bench.command(EditorCommand::Move(Direction::Down));
    assert_eq!(bench.state.focus, Focus::Node(id("relu_1")));
    assert_eq!(keys(&outcome.announce)[0], "graph.node.name");
    bench.command(EditorCommand::Move(Direction::Up));
    bench.command(EditorCommand::Move(Direction::Right));
    assert_eq!(bench.state.focus, Focus::Node(id("linear_1")));
    let outcome = bench.command(EditorCommand::Move(Direction::Right));
    assert_eq!(
        bench.state.focus,
        Focus::Node(id("linear_1")),
        "no node further right"
    );
    assert_eq!(keys(&outcome.announce), ["graph.focus.no_node.right"]);
    assert!(outcome.edit.is_none());
}

/// A model in several lines: at the end of one the arrow goes on where the wire does, to the
/// beginning of the next line, and back again.
#[test]
fn at_the_end_of_a_line_an_arrow_follows_the_wire_into_the_next_one() {
    let mut graph = sample_graph();
    let read = [("x", port("linear_1", "out"))];
    graph.nodes.push(node("relu_1", "std.relu", &read, &[]));
    let mut layout = layout_for(&graph);
    // Two nodes in the upper line and two in the lower one.
    layout.positions.insert(id("linear_1"), [0.0, 240.0]);
    layout.positions.insert(id("relu_1"), [200.0, 240.0]);
    let (doc, _) = easylabs_graph_model::GraphDoc::new(graph, layout).unwrap();
    let mut bench = Bench::new(doc);
    let way = ["input_ids_1", "embedding_1", "linear_1", "relu_1"];
    bench.state.focus = Focus::Node(id(way[0]));
    for next in &way[1..] {
        bench.command(EditorCommand::Move(Direction::Right));
        assert_eq!(bench.state.focus, Focus::Node(id(next)));
    }
    let outcome = bench.command(EditorCommand::Move(Direction::Right));
    assert_eq!(keys(&outcome.announce), ["graph.focus.no_node.right"]);
    for before in way[..3].iter().rev() {
        bench.command(EditorCommand::Move(Direction::Left));
        assert_eq!(bench.state.focus, Focus::Node(id(before)));
    }
    let outcome = bench.command(EditorCommand::Move(Direction::Left));
    assert_eq!(keys(&outcome.announce), ["graph.focus.no_node.left"]);
    // Up and down stay a matter of places: no wire leads that way.
    bench.command(EditorCommand::Move(Direction::Down));
    assert_eq!(bench.state.focus, Focus::Node(id("linear_1")));
}

#[test]
fn the_direction_is_a_cone_of_sixty_degrees() {
    let mut graph = sample_graph();
    graph.nodes.push(node("relu_1", "std.relu", &[], &[]));
    let mut layout = layout_for(&graph);
    // From input_ids_1 (x 0) this lies 400 right and 80 down: 79 degrees off "down".
    layout.positions.insert(id("relu_1"), [400.0, 120.0]);
    let (doc, _) = easylabs_graph_model::GraphDoc::new(graph, layout).unwrap();
    let mut bench = Bench::new(doc);
    bench.state.focus = Focus::Node(id("input_ids_1"));
    let outcome = bench.command(EditorCommand::Move(Direction::Down));
    assert_eq!(bench.state.focus, Focus::Node(id("input_ids_1")));
    assert_eq!(keys(&outcome.announce), ["graph.focus.no_node.down"]);
}

#[test]
fn enter_goes_into_the_ports_and_arrows_walk_them() {
    let mut bench = Bench::new(sample_doc());
    bench.state.focus = Focus::Node(id("embedding_1"));
    let outcome = bench.command(EditorCommand::Activate);
    assert_eq!(bench.state.focus, Focus::Port(input("embedding_1", "x")));
    assert_eq!(keys(&outcome.announce)[0], "graph.port.input.name");
    bench.command(EditorCommand::Move(Direction::Down));
    assert_eq!(bench.state.focus, Focus::Port(output("embedding_1", "out")));
    bench.command(EditorCommand::Move(Direction::Down));
    assert_eq!(
        bench.state.focus,
        Focus::Port(input("embedding_1", "x")),
        "wraps around"
    );
    bench.command(EditorCommand::Move(Direction::Up));
    assert_eq!(bench.state.focus, Focus::Port(output("embedding_1", "out")));
}

#[test]
fn connecting_by_keyboard_walks_the_candidates_and_replaces() {
    let mut bench = Bench::new(sample_doc());
    bench.state.focus = Focus::Port(output("input_ids_1", "out"));
    let outcome = bench.command(EditorCommand::Activate);
    assert_eq!(keys(&outcome.announce)[0], "graph.connect.start");
    let session = bench.state.connect.clone().expect("connecting");
    let total = session.candidates.len();
    // embedding_1.x reads input_ids_1.out already and the node's own input comes from the
    // data: left are linear_1.x, the model output and the free slot.
    assert_eq!(total, 3, "{:?}", session.candidates);
    let target = WireEnd::Input {
        node: id("linear_1"),
        input: "x".to_owned(),
    };
    let mut announced = outcome.announce;
    for _ in 0..total {
        if bench
            .state
            .connect
            .as_ref()
            .and_then(|s| s.current())
            .map(|c| &c.to)
            == Some(&target)
        {
            break;
        }
        announced = bench.command(EditorCommand::Move(Direction::Down)).announce;
    }
    assert!(
        keys(&announced).contains(&"graph.connect.replaces"),
        "{announced:?}"
    );
    assert!(keys(&announced).contains(&"graph.connect.candidate.input"));
    let outcome = bench.command(EditorCommand::Activate);
    let entry = outcome.edit.expect("an edit");
    assert_eq!(entry.label, EditLabel::Connect);
    assert_eq!(
        entry.edit,
        Edit::Connect {
            to: target,
            from: port("input_ids_1", "out"),
            replaced: Some(port("embedding_1", "out")),
        }
    );
    assert_eq!(keys(&outcome.announce), ["graph.connect.done"]);
    assert!(bench.state.connect.is_none());
    assert_eq!(
        bench.doc.node(&id("linear_1")).unwrap().inputs["x"],
        port("input_ids_1", "out")
    );
}

#[test]
fn escape_cancels_connecting_and_then_goes_up_one_level() {
    let mut bench = Bench::new(sample_doc());
    bench.state.focus = Focus::Port(output("embedding_1", "out"));
    bench.command(EditorCommand::Activate);
    assert!(bench.state.connect.is_some());
    let outcome = bench.command(EditorCommand::Back);
    assert!(bench.state.connect.is_none() && outcome.edit.is_none());
    assert_eq!(keys(&outcome.announce), ["graph.connect.cancelled"]);
    assert_eq!(bench.state.focus, Focus::Port(output("embedding_1", "out")));
    bench.command(EditorCommand::Back);
    assert_eq!(bench.state.focus, Focus::Node(id("embedding_1")));
    bench.command(EditorCommand::ToggleSelection);
    bench.command(EditorCommand::Back);
    assert!(bench.state.selection.is_empty(), "Esc clears the selection");
    assert_eq!(bench.state.focus, Focus::Node(id("embedding_1")));
}

#[test]
fn space_toggles_the_selection_and_ctrl_a_selects_all() {
    let mut bench = Bench::new(sample_doc());
    bench.state.focus = Focus::Node(id("linear_1"));
    bench.command(EditorCommand::ToggleSelection);
    assert!(bench.state.selection.contains(&id("linear_1")));
    bench.command(EditorCommand::ToggleSelection);
    assert!(bench.state.selection.is_empty());
    let outcome = bench.command(EditorCommand::SelectAll);
    assert_eq!(bench.state.selection.len(), 3);
    assert_eq!(
        outcome.announce[0],
        Msg::new("graph.selection.all").with("count", Arg::Count(3))
    );
}

#[test]
fn delete_removes_the_selection_and_says_how_to_undo() {
    let mut bench = Bench::new(sample_doc());
    bench.state.selection.insert(id("embedding_1"));
    bench.state.selection.insert(id("linear_1"));
    let outcome = bench.command(EditorCommand::Delete);
    assert_eq!(
        outcome.edit.unwrap().label,
        EditLabel::RemoveNodes { count: 2 }
    );
    assert_eq!(
        outcome.announce,
        [Msg::new("graph.nodes.deleted").with("count", Arg::Count(2))]
    );
    assert_eq!(bench.doc.graph().nodes.len(), 1);
    assert!(bench.state.selection.is_empty());
    bench.undo();
    assert_eq!(bench.doc.graph(), &sample_graph());
}

#[test]
fn delete_on_a_focused_wire_or_wired_input_disconnects() {
    let mut bench = Bench::new(sample_doc());
    let end = WireEnd::Input {
        node: id("linear_1"),
        input: "x".to_owned(),
    };
    bench.state.focus = Focus::Wire(WireId(end.clone()));
    let outcome = bench.command(EditorCommand::Delete);
    assert_eq!(outcome.edit.unwrap().label, EditLabel::Disconnect);
    assert!(bench.doc.source_of(&end).is_none());
    bench.state.focus = Focus::Port(input("embedding_1", "x"));
    let outcome = bench.command(EditorCommand::Delete);
    assert_eq!(outcome.edit.unwrap().label, EditLabel::Disconnect);
    bench.state.focus = Focus::OutputSlot(0);
    let outcome = bench.command(EditorCommand::Delete);
    assert_eq!(outcome.edit.unwrap().label, EditLabel::RemoveOutput);
    assert!(bench.doc.graph().outputs.is_empty());
}

#[test]
fn ctrl_arrows_move_the_selection_by_grid_steps() {
    let mut bench = Bench::new(sample_doc());
    let step = bench.config.grid_step;
    bench.state.selection.insert(id("embedding_1"));
    let before = bench.doc.position(&id("embedding_1")).unwrap();
    let outcome = bench.command(EditorCommand::Nudge {
        direction: Direction::Right,
        large: false,
    });
    assert_eq!(
        outcome.edit.unwrap().label,
        EditLabel::MoveNodes { count: 1 }
    );
    bench.command(EditorCommand::Nudge {
        direction: Direction::Down,
        large: true,
    });
    let after = bench.doc.position(&id("embedding_1")).unwrap();
    assert_eq!((after.x - before.x, after.y - before.y), (step, 4.0 * step));
    // Without a selection, the focused node moves.
    bench.state.selection.clear();
    bench.state.focus = Focus::Node(id("linear_1"));
    let before = bench.doc.position(&id("linear_1")).unwrap();
    bench.command(EditorCommand::Nudge {
        direction: Direction::Left,
        large: false,
    });
    assert_eq!(
        bench.doc.position(&id("linear_1")).unwrap().x,
        before.x - step
    );
}

#[test]
fn alt_arrows_move_the_view_and_change_nothing_else() {
    let mut bench = Bench::new(sample_doc());
    let pan = bench.state.view.pan;
    let outcome = bench.command(EditorCommand::PanView(Direction::Left));
    assert!(outcome.edit.is_none());
    assert_eq!(bench.state.view.pan.x, pan.x + bench.config.key_pan_step);
    bench.command(EditorCommand::PanView(Direction::Up));
    assert_eq!(bench.state.view.pan.y, pan.y + bench.config.key_pan_step);
}

#[test]
fn ctrl_d_duplicates_beside_the_original_and_selects_the_copy() {
    let mut bench = Bench::new(sample_doc());
    bench.state.selection.insert(id("embedding_1"));
    let outcome = bench.command(EditorCommand::Duplicate);
    assert_eq!(
        outcome.edit.unwrap().label,
        EditLabel::Duplicate { count: 1 }
    );
    let copy = bench
        .doc
        .node(&id("embedding_2"))
        .expect("a copy with a fresh id");
    assert_eq!(
        copy.inputs["x"],
        port("input_ids_1", "out"),
        "wires from outside stay"
    );
    let offset = 2.0 * bench.config.grid_step;
    let original = bench.doc.position(&id("embedding_1")).unwrap();
    let placed = bench.doc.position(&id("embedding_2")).unwrap();
    assert_eq!(
        (placed.x - original.x, placed.y - original.y),
        (offset, offset)
    );
    assert!(bench.state.selection.contains(&id("embedding_2")) && bench.state.selection.len() == 1);
}

#[test]
fn ctrl_c_and_ctrl_v_copy_and_paste_with_new_ids() {
    let mut bench = Bench::new(sample_doc());
    bench.state.selection.insert(id("embedding_1"));
    bench.state.selection.insert(id("linear_1"));
    let outcome = bench.command(EditorCommand::Copy);
    let Some(CanvasRequest::CopyText(text)) = outcome.request else {
        panic!("copy hands text to the clipboard: {outcome:?}");
    };
    assert!(outcome.edit.is_none());
    Graph::from_json(text.as_bytes()).expect("the clipboard holds a graph");
    let outcome = bench.command(EditorCommand::Paste(text));
    assert_eq!(outcome.edit.unwrap().label, EditLabel::Paste { count: 2 });
    let pasted = bench.doc.node(&id("linear_2")).expect("renamed");
    assert_eq!(
        pasted.inputs["x"],
        port("embedding_2", "out"),
        "inner wires follow the rename"
    );
    assert!(
        bench
            .doc
            .node(&id("embedding_2"))
            .unwrap()
            .inputs
            .is_empty(),
        "outer wires are dropped"
    );
    assert_eq!(bench.state.selection.len(), 2);
    let outcome = bench.command(EditorCommand::Paste("no graph".to_owned()));
    assert!(outcome.edit.is_none());
    assert_eq!(keys(&outcome.announce), ["graph.paste.invalid"]);
}

/// Rename and Inspect go by the focus: left at the original, they would act on it although
/// the copy is what is selected.
#[test]
fn what_was_duplicated_or_pasted_has_the_focus() {
    let mut bench = Bench::new(sample_doc());
    bench.state.selection.insert(id("embedding_1"));
    bench.state.focus = Focus::Node(id("embedding_1"));
    let copied = bench.command(EditorCommand::Copy).request;
    bench.command(EditorCommand::Duplicate);
    let renamed = bench.command(EditorCommand::Rename).request;
    assert_eq!(renamed, Some(CanvasRequest::Rename(id("embedding_2"))));
    let Some(CanvasRequest::CopyText(text)) = copied else {
        panic!("copy hands text to the clipboard: {copied:?}");
    };
    bench.command(EditorCommand::Paste(text));
    let inspected = bench.command(EditorCommand::Inspect).request;
    let expected = CanvasRequest::OpenInspector(id("embedding_3"));
    assert_eq!(inspected, Some(expected));
}
