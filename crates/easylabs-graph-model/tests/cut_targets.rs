//! Cutting removes exactly what it copied: the selected nodes, wherever the focus is.

mod common;

use common::editor::*;
use common::*;
use easylabs_graph_model::{
    CanvasRequest, EditLabel, EditorCommand, Focus, PortAddr, WireEnd, WireId,
};
use easylabs_ir::{Graph, NodeId};

fn id(name: &str) -> NodeId {
    NodeId::new(name)
}

/// Cuts with `focus` while `embedding_1` is selected, and checks that the node that went to
/// the clipboard is the node that left the graph, and that nothing else changed.
fn cut_with_focus(focus: Focus) {
    let mut bench = Bench::new(sample_doc());
    bench.state.selection.insert(id("embedding_1"));
    bench.state.focus = focus.clone();
    let wires_before = bench.doc.wires().len();
    let outputs_before = bench.doc.graph().outputs.clone();

    let outcome = bench.command(EditorCommand::Cut);

    let Some(CanvasRequest::CopyText(text)) = &outcome.request else {
        panic!("cut hands text to the clipboard: {outcome:?}");
    };
    let copied = Graph::from_json(text.as_bytes()).expect("the clipboard holds a graph");
    let copied: Vec<&str> = copied.nodes.iter().map(|node| node.id.as_str()).collect();
    assert_eq!(copied, ["embedding_1"], "focus {focus:?}");
    let label = outcome.edit.as_ref().map(|entry| entry.label.clone());
    assert_eq!(
        label,
        Some(EditLabel::RemoveNodes { count: 1 }),
        "focus {focus:?}"
    );
    assert!(
        bench.doc.node(&id("embedding_1")).is_none(),
        "focus {focus:?}"
    );
    assert!(bench.doc.node(&id("linear_1")).is_some(), "focus {focus:?}");
    assert_eq!(bench.doc.graph().outputs, outputs_before, "focus {focus:?}");
    // Only the two wires of the removed node are gone.
    assert_eq!(bench.doc.wires().len() + 2, wires_before, "focus {focus:?}");
}

#[test]
fn cut_with_the_focus_on_a_wire_removes_the_selected_node() {
    cut_with_focus(Focus::Wire(WireId(WireEnd::Input {
        node: id("linear_1"),
        input: "x".to_owned(),
    })));
}

#[test]
fn cut_with_the_focus_on_a_wired_input_removes_the_selected_node() {
    cut_with_focus(Focus::Port(PortAddr::Input {
        node: id("linear_1"),
        input: "x".to_owned(),
    }));
}

#[test]
fn cut_with_the_focus_on_a_model_output_removes_the_selected_node() {
    cut_with_focus(Focus::OutputSlot(0));
}

#[test]
fn cut_without_a_selection_takes_the_focused_node_and_undo_brings_it_back() {
    let mut bench = Bench::new(sample_doc());
    bench.state.focus = Focus::Node(id("linear_1"));
    let before = bench.doc.graph().clone();
    let outcome = bench.command(EditorCommand::Cut);
    assert!(matches!(outcome.request, Some(CanvasRequest::CopyText(_))));
    assert!(bench.doc.node(&id("linear_1")).is_none());
    bench.undo();
    assert_eq!(bench.doc.graph(), &before);
}
