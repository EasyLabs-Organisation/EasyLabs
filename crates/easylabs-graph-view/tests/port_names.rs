//! The names of the ports stand in the picture where they help: always at a node with several
//! inputs or outputs, and at any other one once someone points at it, chooses it or draws a
//! wire. Assistive technology hears all of them at any time.

mod common;

use common::{
    App, annotated, button, click, drawn_texts, harness, id, none, port, sample_graph,
    sample_layout, specs,
};
use easylabs_api::{BlockKind, BlockSpec, InputSpec, OutputSpec};
use easylabs_graph_model::{GraphDoc, PortCatalog};
use easylabs_ir::{BlockId, Node};
use egui::{Key, Pos2, Vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable as _;

/// The nodes of the sample, each with one input and one output.
const NODES: [&str; 4] = ["input_ids_1", "embedding_1", "linear_1", "relu_1"];

/// A place of the canvas where nothing stands.
const NOWHERE: Pos2 = Pos2::new(120.0, 520.0);

/// Whether `text` is written in the node `node`.
fn written(harness: &Harness<'_, App>, node: &str, text: &str) -> bool {
    let node = harness.state().node_rect(node);
    drawn_texts(harness)
        .iter()
        .any(|(found, place)| found == text && node.contains(place.center()))
}

/// Whether the output of each of [`NODES`] is named in the picture.
fn named(harness: &Harness<'_, App>) -> [bool; 4] {
    NODES.map(|node| written(harness, node, "out"))
}

/// The texts in the model output node.
fn at_the_output(harness: &Harness<'_, App>) -> Vec<String> {
    let app = harness.state();
    let output = app.cache.output_node().expect("it is always there");
    let place = app.last().projection.rect_to_display(output.rect);
    let mut found = drawn_texts(harness);
    found.retain(|(_, text)| place.contains(text.center()));
    found.into_iter().map(|(text, _)| text).collect()
}

#[test]
fn a_node_with_one_input_and_one_output_names_them_when_someone_points_at_it() {
    let mut harness = harness(App::new());
    assert_eq!(named(&harness), [false; 4]);
    for heard in ["Input x of embedding_1", "Output out of embedding_1"] {
        assert!(harness.query_by_label(heard).is_some(), "{heard}");
    }

    let node = harness.state().node_header("embedding_1");
    let its_input = harness.state().input_at("embedding_1", "x");
    for at in [node, its_input] {
        harness.hover_at(at);
        harness.run();
        assert_eq!(named(&harness), [false, true, false, false], "{at:?}");
        assert!(written(&harness, "embedding_1", "x"), "{at:?}");
        harness.hover_at(NOWHERE);
        harness.run();
        assert_eq!(named(&harness), [false; 4]);
    }
}

#[test]
fn the_names_stay_while_the_node_is_chosen() {
    let mut harness = harness(App::new());
    let node = harness.state().node_header("linear_1");
    click(&mut harness, node, none());
    harness.hover_at(NOWHERE);
    harness.run();
    assert_eq!(named(&harness), [false, false, true, false]);
}

/// A wire can end at any node, so all of them say what they take.
#[test]
fn every_port_is_named_while_a_wire_is_drawn() {
    let mut with_pointer = harness(App::new());
    let from = with_pointer.state().output_at("embedding_1", "out");
    with_pointer.hover_at(from);
    button(&mut with_pointer, from, true, none());
    with_pointer.hover_at(from + Vec2::new(30.0, 90.0));
    with_pointer.run();
    assert_eq!(named(&with_pointer), [true; 4]);
    button(&mut with_pointer, NOWHERE, false, none());
    with_pointer.hover_at(NOWHERE);
    with_pointer.run();
    assert!(!written(&with_pointer, "relu_1", "out"), "it is let go");

    let mut with_keys = harness(App::new());
    // Onto a node, into its ports, on to its output, and connecting begins there.
    for key in [Key::Tab, Key::Enter, Key::ArrowDown, Key::Enter] {
        with_keys.key_press(key);
        with_keys.run();
    }
    assert!(with_keys.state().state.connect.is_some(), "it connects");
    assert_eq!(named(&with_keys), [true; 4]);
}

#[test]
fn a_port_with_a_problem_is_named() {
    let mut app = App::new();
    app.annotations = Some(annotated(app.doc.stamp()));
    let harness = harness(app);
    assert_eq!(named(&harness), [false, false, true, false]);
}

/// Two inputs cannot be told apart without their names.
#[test]
fn a_node_with_several_inputs_names_them_always() {
    let add = BlockSpec {
        inputs: vec![
            InputSpec::wired("a", "One of them."),
            InputSpec::wired("b", "The other one."),
        ],
        outputs: vec![OutputSpec::new("out", "The sum.")],
        ..BlockSpec::native("std.add", BlockKind::Layer, "Add", "Adds two tensors.")
    };
    let mut graph = sample_graph();
    graph.nodes.push(Node {
        id: id("add_1"),
        block: BlockId::new("std.add"),
        inputs: [("a", "embedding_1"), ("b", "relu_1")]
            .map(|(input, from)| (input.to_owned(), port(from, "out")))
            .into(),
        params: std::collections::BTreeMap::new(),
    });
    let mut layout = sample_layout();
    layout.positions.insert(id("add_1"), [760.0, 220.0]);
    let (doc, _) = GraphDoc::new(graph, layout).expect("the graph is a valid document");
    let mut app = App::with_doc(doc);
    app.catalog = PortCatalog::from_specs(specs().iter().chain([&add]));
    let harness = harness(app);
    for name in ["a", "b", "out"] {
        assert!(written(&harness, "add_1", name), "{name}");
    }
    assert_eq!(named(&harness), [false; 4]);
}

/// The places of the model output are numbered. One output needs no number.
#[test]
fn the_model_output_numbers_its_places_when_there_are_several() {
    let mut one = harness(App::new());
    assert_eq!(at_the_output(&one), ["Model output"]);
    let output = one.state().cache.output_node().expect("it is there").rect;
    let over = one.state().screen(output.center());
    one.hover_at(over);
    one.run();
    assert_eq!(at_the_output(&one), ["Model output", "1", "new"]);

    let mut graph = sample_graph();
    graph.outputs.push(port("relu_1", "out"));
    let (doc, _) = GraphDoc::new(graph, sample_layout()).expect("a valid document");
    let two = harness(App::with_doc(doc));
    assert_eq!(at_the_output(&two), ["Model output", "1", "2", "new"]);
}
