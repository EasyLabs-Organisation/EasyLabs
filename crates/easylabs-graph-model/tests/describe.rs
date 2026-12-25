//! Names and descriptions for screen readers, and labels of history steps.

mod common;

use common::editor::*;
use common::*;
use easylabs_graph_model::{
    AccessRole, Arg, EditLabel, Msg, PortAddr, WireEnd, WireId, describe_canvas, describe_node,
    describe_port, describe_slot, describe_wire, label_of,
};
use easylabs_ir::{BlockId, NodeId};
use std::collections::BTreeSet;

fn id(name: &str) -> NodeId {
    NodeId::new(name)
}

fn text_args(message: &Msg) -> Vec<String> {
    message
        .args
        .iter()
        .map(|(_, arg)| match arg {
            Arg::Text(text) | Arg::Code(text) => text.clone(),
            Arg::Int(value) => value.to_string(),
            Arg::Count(value) => value.to_string(),
            Arg::Float { value, .. } => value.to_string(),
        })
        .collect()
}

fn all_args(messages: &[Msg]) -> String {
    messages
        .iter()
        .flat_map(text_args)
        .collect::<Vec<_>>()
        .join(" | ")
}

/// Only a title several nodes have needs the name of the node with it. Blocks count by their
/// titles, which is what people see, and an unknown block by its id.
#[test]
fn a_title_several_nodes_have_is_found() {
    let mut catalog = catalog();
    let mut graph = sample_doc().graph().clone();
    assert!(catalog.shared_titles(&graph).is_empty());
    let mut second = graph.nodes.last().expect("the sample has nodes").clone();
    let title = catalog.title_of(&second).to_owned();
    second.id = id("second");
    graph.nodes.push(second.clone());
    second.id = id("third");
    graph.nodes.push(second.clone());
    let shared: Vec<&str> = catalog.shared_titles(&graph).into_iter().collect();
    assert_eq!(shared, [title.as_str()]);

    let unknown = BlockId::new("my.block");
    second.block = unknown.clone();
    assert_eq!(catalog.title_of(&second), unknown.as_str());

    // Two blocks that are called the same look the same.
    graph.nodes.truncate(3);
    let blocks: Vec<BlockId> = graph.nodes.iter().map(|node| node.block.clone()).collect();
    catalog.set_title(&blocks[0], "Layer".to_owned());
    catalog.set_title(&blocks[1], "Layer".to_owned());
    let shared: Vec<&str> = catalog.shared_titles(&graph).into_iter().collect();
    assert_eq!(shared, ["Layer"]);
}

#[test]
fn a_node_is_described_with_block_inputs_shapes_and_problems() {
    let doc = sample_doc();
    let annotations = annotated(doc.stamp());
    let description =
        describe_node(&doc, &catalog(), Some(&annotations), &id("linear_1"), true).unwrap();
    assert_eq!(description.role, AccessRole::Group);
    assert_eq!(description.selected, Some(true));
    assert_eq!(
        description.name,
        Msg::new("graph.node.name")
            .with("id", Arg::Text("linear_1".into()))
            .with("title", Arg::Text("Linear".into()))
    );
    let details = keys(&description.details);
    assert!(details.contains(&"graph.node.block"));
    assert!(
        details.contains(&"graph.node.input.wired_shape"),
        "{details:?}"
    );
    assert!(details.contains(&"graph.problems"));
    let args = all_args(&description.details);
    assert!(args.contains("f32[batch, seq, 32]"), "{args}");
    assert!(args.contains("embedding_1.out"));
    assert!(args.contains("EL-API-232"));
    assert!(description.details.contains(&Msg::new("test.what")));
}

#[test]
fn ports_say_where_they_are_wired_from_or_that_they_are_open_or_fed() {
    let mut graph = sample_graph();
    graph.nodes.push(node("relu_1", "std.relu", &[], &[]));
    let doc = doc_of(graph);
    let annotations = annotated(doc.stamp());
    let catalog = catalog();
    let wired = describe_port(&doc, &catalog, Some(&annotations), &linear_x()).unwrap();
    assert_eq!(wired.role, AccessRole::Button);
    assert_eq!(wired.name.key, "graph.port.input.name");
    assert_eq!(keys(&wired.details)[0], "graph.port.wired_shape");
    assert!(all_args(&wired.details).contains("f32[batch, seq, 32]"));
    assert!(keys(&wired.details).contains(&"graph.problems"));
    let open = PortAddr::Input {
        node: id("relu_1"),
        input: "x".to_owned(),
    };
    let open = describe_port(&doc, &catalog, None, &open).unwrap();
    assert_eq!(keys(&open.details), ["graph.port.open"]);
    let fed = PortAddr::Input {
        node: id("input_ids_1"),
        input: "ids".to_owned(),
    };
    let fed = describe_port(&doc, &catalog, None, &fed).unwrap();
    assert_eq!(keys(&fed.details), ["graph.port.data"]);
    let out = PortAddr::Output {
        node: id("embedding_1"),
        port: "out".to_owned(),
    };
    let out = describe_port(&doc, &catalog, Some(&annotations), &out).unwrap();
    assert_eq!(out.name.key, "graph.port.output.name");
    assert!(all_args(&out.details).contains("f32[batch, seq, 32]"));
}

#[test]
fn the_canvas_wires_and_slots_are_described() {
    let doc = sample_doc();
    let annotations = annotated(doc.stamp());
    let canvas = describe_canvas(&doc, Some(&annotations));
    assert_eq!(
        canvas.name,
        Msg::new("graph.canvas.name").with("name", Arg::Text("sample".into()))
    );
    assert_eq!(
        canvas.details,
        [
            Msg::new("graph.canvas.nodes").with("count", Arg::Count(3)),
            Msg::new("graph.canvas.wires").with("count", Arg::Count(3)),
            Msg::new("graph.canvas.problems").with("count", Arg::Count(1)),
        ]
    );
    let wire = describe_wire(
        &doc,
        Some(&annotations),
        &WireId(WireEnd::Input {
            node: id("linear_1"),
            input: "x".to_owned(),
        }),
    )
    .unwrap();
    assert_eq!(wire.name.key, "graph.wire.name");
    assert!(all_args(&wire.details).contains("f32[batch, seq, 32]"));
    let to_output =
        describe_wire(&doc, None, &WireId(WireEnd::GraphOutput { position: 0 })).unwrap();
    assert_eq!(to_output.name.key, "graph.wire.to_output.name");
    let slot = describe_slot(&doc, None, 0).unwrap();
    assert_eq!(
        slot.name,
        Msg::new("graph.slot.name").with("position", Arg::Int(1))
    );
    assert!(
        keys(&slot.details).contains(&"graph.slot.loss_hint"),
        "slot 1 says what the loss compares"
    );
    let free = describe_slot(&doc, None, 1).unwrap();
    assert_eq!(free.name.key, "graph.slot.free");
    assert!(describe_slot(&doc, None, 2).is_none());
}

#[test]
fn stale_annotations_are_said_to_be_stale() {
    let doc = sample_doc();
    let annotations = annotated(easylabs_graph_model::DocStamp {
        revision: doc.revision() + 1,
        ..doc.stamp()
    });
    assert!(!annotations.is_current(&doc));
    let description =
        describe_node(&doc, &catalog(), Some(&annotations), &id("linear_1"), false).unwrap();
    assert!(keys(&description.details).contains(&"graph.annotations.stale"));
    let fresh = annotated(doc.stamp());
    assert!(fresh.is_current(&doc));
}

#[test]
fn every_label_has_its_own_text() {
    let labels: BTreeSet<String> = every_label()
        .iter()
        .map(|label| label_of(label).key.into_owned())
        .collect();
    assert_eq!(labels.len(), every_label().len());
    assert_eq!(
        label_of(&EditLabel::RemoveNodes { count: 4 }).args,
        [("count".into(), Arg::Count(4))]
    );
}
