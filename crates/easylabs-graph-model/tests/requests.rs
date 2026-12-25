//! The keys that ask the view for something (F2, Ctrl+I, A), walk the problems (F8) or
//! change the zoom, and what the canvas says when it gains the focus.

mod common;

use common::editor::*;
use common::space::close;
use common::*;
use easylabs_graph_model::{
    Annotations, CanvasRequest, DocStamp, EditorCommand, Focus, GraphDoc, Msg, PortAddr, ProblemRef,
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

#[test]
fn f2_ctrl_i_and_a_ask_the_view_for_dialogs() {
    let mut bench = Bench::new(sample_doc());
    bench.state.focus = Focus::Node(id("linear_1"));
    assert_eq!(
        bench.command(EditorCommand::Rename).request,
        Some(CanvasRequest::Rename(id("linear_1")))
    );
    assert_eq!(
        bench.command(EditorCommand::Inspect).request,
        Some(CanvasRequest::OpenInspector(id("linear_1")))
    );
    bench.state.focus = Focus::Port(input("linear_1", "x"));
    assert_eq!(
        bench.command(EditorCommand::Inspect).request,
        Some(CanvasRequest::OpenInspector(id("linear_1")))
    );
    bench.state.focus = Focus::Node(id("linear_1"));
    let Some(CanvasRequest::AddNodeAt(at)) = bench.command(EditorCommand::AddNode).request else {
        panic!("A asks for the block search");
    };
    let rect = bench.cache.node(&id("linear_1")).unwrap().rect;
    assert!(
        at.x > rect.max.x,
        "the new node goes right of the focused one"
    );
    bench.state.focus = Focus::None;
    let Some(CanvasRequest::AddNodeAt(at)) = bench.command(EditorCommand::AddNode).request else {
        panic!("A without focus asks too");
    };
    assert_eq!(at, bench.state.view.to_canvas(bench.viewport.center()));
}

fn problem(index: usize, code: &str) -> ProblemRef {
    ProblemRef {
        index,
        code: code.to_owned(),
        what: Msg::new("test.what"),
    }
}

#[test]
fn f8_walks_the_problems_in_node_order_and_wraps() {
    let mut bench = Bench::new(sample_doc());
    let outcome = bench.command(EditorCommand::NextProblem);
    assert_eq!(keys(&outcome.announce), ["graph.problem.none"]);
    let mut annotations = Annotations::new(bench.doc.stamp());
    annotations
        .node_problems
        .insert(id("linear_1"), vec![problem(0, "EL-API-232")]);
    annotations
        .port_problems
        .insert(input("embedding_1", "x"), vec![problem(1, "EL-API-233")]);
    annotations.graph_problems.push(problem(2, "EL-API-234"));
    bench.annotations = Some(annotations);

    let chosen = |bench: &Bench| {
        let nodes = bench.state.selection.iter();
        nodes.map(ToString::to_string).collect::<Vec<_>>()
    };
    let outcome = bench.command(EditorCommand::NextProblem);
    assert_eq!(bench.state.focus, Focus::Port(input("embedding_1", "x")));
    assert_eq!(chosen(&bench), ["embedding_1"], "its node is chosen");
    assert_eq!(
        outcome.request,
        Some(CanvasRequest::ShowProblem(problem(1, "EL-API-233")))
    );
    assert_eq!(keys(&outcome.announce)[0], "graph.problem.position");
    bench.command(EditorCommand::NextProblem);
    assert_eq!(bench.state.focus, Focus::Node(id("linear_1")));
    assert_eq!(chosen(&bench), ["linear_1"]);
    let outcome = bench.command(EditorCommand::NextProblem);
    assert_eq!(
        outcome.request,
        Some(CanvasRequest::ShowProblem(problem(2, "EL-API-234")))
    );
    bench.command(EditorCommand::NextProblem);
    assert_eq!(
        bench.state.focus,
        Focus::Port(input("embedding_1", "x")),
        "wraps around"
    );
    let outcome = bench.command(EditorCommand::PreviousProblem);
    assert_eq!(
        outcome.request,
        Some(CanvasRequest::ShowProblem(problem(2, "EL-API-234")))
    );
}

/// The list of another check is another one: its first problem comes next, not the one that has
/// moved up to where the walk through the list before it was.
#[test]
fn f8_begins_with_the_first_problem_of_another_check() {
    let mut bench = Bench::new(sample_doc());
    let mut annotations = Annotations::new(bench.doc.stamp());
    for (index, node) in ["embedding_1", "linear_1"].into_iter().enumerate() {
        let problems = vec![problem(index, "EL-API-232")];
        annotations.node_problems.insert(id(node), problems);
    }
    bench.annotations = Some(annotations.clone());
    bench.command(EditorCommand::NextProblem);
    assert_eq!(bench.state.focus, Focus::Node(id("embedding_1")));

    // Checked once more, a graph that was not changed has the same problems.
    let mut other = annotations.clone();
    bench.annotations = Some(annotations);
    bench.command(EditorCommand::NextProblem);
    assert_eq!(bench.state.focus, Focus::Node(id("linear_1")));
    bench.command(EditorCommand::PreviousProblem);
    assert_eq!(bench.state.focus, Focus::Node(id("embedding_1")));

    other.stamp = DocStamp::default();
    bench.annotations = Some(other);
    bench.command(EditorCommand::NextProblem);
    assert_eq!(bench.state.focus, Focus::Node(id("embedding_1")));
}

#[test]
fn zoom_keys_zoom_about_the_middle_reset_and_fit() {
    let mut bench = Bench::new(sample_doc());
    let middle = bench.viewport.center();
    let under = bench.state.view.to_canvas(middle);
    bench.command(EditorCommand::ZoomIn);
    assert_eq!(bench.state.view.zoom, bench.config.key_zoom_factor);
    let still = bench.state.view.to_canvas(middle);
    assert!(close(still.x, under.x) && close(still.y, under.y));
    bench.command(EditorCommand::ZoomOut);
    bench.command(EditorCommand::ZoomOut);
    bench.command(EditorCommand::ZoomReset);
    assert_eq!(bench.state.view.zoom, 1.0);
    bench.command(EditorCommand::FitView);
    let content = bench.cache.content_bounds().unwrap();
    let shown = bench.state.view.rect_to_screen(content);
    assert!(bench.viewport.contains(shown.min) && bench.viewport.contains(shown.max));
}

/// A chain of `count` nodes in one row.
fn row(count: usize) -> GraphDoc {
    let name = |index: usize| format!("relu_{index}");
    let nodes = (0..count).map(|index| {
        let source = index.checked_sub(1).map(|last| port(&name(last), "out"));
        let inputs: Vec<_> = source.into_iter().map(|source| ("x", source)).collect();
        node(&name(index), "std.relu", &inputs, &[])
    });
    doc_of(Graph {
        schema_version: 1,
        name: "row".to_owned(),
        nodes: nodes.collect(),
        outputs: Vec::new(),
    })
}

#[test]
fn a_row_too_long_for_the_smallest_zoom_is_fitted_from_its_first_node_on() {
    let mut bench = Bench::new(row(40));
    let start = bench.cache.beginning().unwrap();
    assert_eq!(start, bench.node_center("relu_0"));
    bench.command(EditorCommand::FitView);
    assert_eq!(bench.state.view.zoom, bench.config.zoom.min);
    let shown = |name: &str| {
        let shape = bench.cache.node(&id(name)).unwrap();
        bench.state.view.rect_to_screen(shape.rect)
    };
    let first = shown("relu_0");
    assert!(close(first.min.x, bench.config.fit_margin), "{first:?}");
    assert!(bench.viewport.contains(first.min) && bench.viewport.contains(first.max));
    assert!(!bench.viewport.contains(shown("relu_39").min));
}

#[test]
fn gaining_focus_describes_the_canvas_and_focuses_a_node() {
    let mut bench = Bench::new(sample_doc());
    let outcome = bench.focus_gained();
    assert_eq!(keys(&outcome.announce)[0], "graph.canvas.name");
    assert!(matches!(bench.state.focus, Focus::Node(_)));
}
