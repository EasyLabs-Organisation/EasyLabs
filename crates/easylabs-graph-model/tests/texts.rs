//! The texts of both languages, and every message the editor gives in them.

mod common;

use common::editor::*;
use common::*;
use easylabs_graph_model::{
    Arg, ConnectRefusal, Direction, EditorCommand, Focus, LOCALE_DE, LOCALE_EN, Msg, PortAddr,
    WireEnd, WireId, describe_canvas, describe_node, describe_port, describe_slot, describe_wire,
    label_of,
};
use easylabs_ir::NodeId;
use std::collections::{BTreeMap, BTreeSet};

fn id(name: &str) -> NodeId {
    NodeId::new(name)
}

/// The texts of one language: key to text.
fn locale(source: &str) -> BTreeMap<String, String> {
    toml::from_str(source).expect("a flat table of texts")
}

fn placeholders(text: &str) -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    let mut rest = text;
    while let Some(open) = rest.find('{') {
        let Some(close) = rest[open..].find('}') else {
            break;
        };
        found.insert(rest[open + 1..open + close].to_owned());
        rest = &rest[open + close + 1..];
    }
    found
}

#[test]
fn both_languages_have_the_same_keys_and_placeholders() {
    let (en, de) = (locale(LOCALE_EN), locale(LOCALE_DE));
    assert_eq!(en.keys().collect::<Vec<_>>(), de.keys().collect::<Vec<_>>());
    for (key, text) in &en {
        assert!(key.starts_with("graph."), "{key}");
        assert!(
            !text.trim().is_empty() && !de[key].trim().is_empty(),
            "{key}"
        );
        assert_eq!(placeholders(text), placeholders(&de[key]), "{key}");
    }
}

/// Every message the editor gives in the scenarios of this test.
fn produced_messages() -> Vec<Msg> {
    let mut messages: Vec<Msg> = every_label().iter().map(label_of).collect();
    let refusals = [
        ConnectRefusal::SameNode,
        ConnectRefusal::BatchInput {
            input: "ids".to_owned(),
        },
        ConnectRefusal::WouldCycle {
            path: vec![id("a"), id("b")],
        },
        ConnectRefusal::UnknownOutput {
            port: port("a", "out"),
        },
        ConnectRefusal::UnknownInput {
            end: WireEnd::GraphOutput { position: 3 },
        },
        ConnectRefusal::AlreadyConnected,
    ];
    messages.extend(refusals.iter().map(ConnectRefusal::message));

    let mut graph = sample_graph();
    graph.nodes.push(node("relu_1", "std.relu", &[], &[]));
    let doc = doc_of(graph);
    let catalog = catalog();
    for annotations in [
        None,
        Some(annotated(doc.stamp())),
        Some(annotated(easylabs_graph_model::DocStamp {
            revision: doc.revision() + 1,
            ..doc.stamp()
        })),
    ] {
        let annotations = annotations.as_ref();
        let canvas = describe_canvas(&doc, annotations);
        messages.push(canvas.name);
        messages.extend(canvas.details);
        for node in &doc.graph().nodes {
            let ports = catalog.ports_of(node, doc.graph());
            let described = describe_node(&doc, &catalog, annotations, &node.id, false).unwrap();
            messages.push(described.name);
            messages.extend(described.details);
            let addrs = ports
                .inputs
                .iter()
                .map(|input| PortAddr::Input {
                    node: node.id.clone(),
                    input: input.name.clone(),
                })
                .chain(ports.outputs.iter().map(|out| PortAddr::Output {
                    node: node.id.clone(),
                    port: out.clone(),
                }));
            for addr in addrs {
                let described = describe_port(&doc, &catalog, annotations, &addr).unwrap();
                messages.push(described.name);
                messages.extend(described.details);
            }
        }
        for wire in doc.wires() {
            let described = describe_wire(&doc, annotations, &wire.id).unwrap();
            messages.push(described.name);
            messages.extend(described.details);
        }
        for position in 0..=doc.graph().outputs.len() {
            let described = describe_slot(&doc, annotations, position).unwrap();
            messages.push(described.name);
            messages.extend(described.details);
        }
    }

    // Announcements along a walk through the key table.
    let mut bench = Bench::new(doc);
    messages.extend(bench.focus_gained().announce);
    let mut announce = |bench: &mut Bench, command: EditorCommand| {
        let outcome = bench.command(command);
        messages.extend(outcome.announce);
    };
    bench.state.focus = Focus::Node(id("input_ids_1"));
    for direction in [
        Direction::Up,
        Direction::Down,
        Direction::Left,
        Direction::Right,
    ] {
        announce(&mut bench, EditorCommand::Move(direction));
    }
    announce(&mut bench, EditorCommand::ToggleSelection);
    announce(&mut bench, EditorCommand::ToggleSelection);
    announce(&mut bench, EditorCommand::SelectAll);
    announce(&mut bench, EditorCommand::Back);
    bench.state.focus = Focus::Port(PortAddr::Output {
        node: id("embedding_1"),
        port: "out".to_owned(),
    });
    announce(&mut bench, EditorCommand::Activate);
    for _ in 0..4 {
        announce(&mut bench, EditorCommand::Move(Direction::Down));
    }
    announce(&mut bench, EditorCommand::Back);
    announce(&mut bench, EditorCommand::Activate);
    announce(&mut bench, EditorCommand::Activate);
    announce(&mut bench, EditorCommand::NextProblem);
    bench.annotations = Some(annotated(bench.doc.stamp()));
    announce(&mut bench, EditorCommand::NextProblem);
    announce(&mut bench, EditorCommand::Paste("not a graph".to_owned()));
    bench.state.selection.insert(id("relu_1"));
    announce(&mut bench, EditorCommand::Copy);
    announce(&mut bench, EditorCommand::Duplicate);
    announce(&mut bench, EditorCommand::ZoomIn);
    announce(&mut bench, EditorCommand::Delete);
    bench.state.focus = Focus::Port(PortAddr::Output {
        node: id("relu_1"),
        port: "out".to_owned(),
    });
    announce(&mut bench, EditorCommand::Activate);
    bench.state.focus = Focus::Wire(WireId(WireEnd::Input {
        node: id("linear_1"),
        input: "x".to_owned(),
    }));
    announce(&mut bench, EditorCommand::Delete);
    let mut small = Bench::new(sample_doc());
    small.limits.max_nodes = 3;
    small.state.selection.insert(id("linear_1"));
    let outcome = small.command(EditorCommand::Duplicate);
    messages.extend(outcome.announce);
    messages
}

#[test]
fn every_message_the_editor_gives_has_a_text_in_both_languages() {
    let (en, de) = (locale(LOCALE_EN), locale(LOCALE_DE));
    let messages = produced_messages();
    let produced: BTreeSet<&str> = messages
        .iter()
        .map(|message| message.key.as_ref())
        .collect();
    assert!(
        produced.len() >= 60,
        "the scenarios reach most texts: {}",
        produced.len()
    );
    for message in messages
        .iter()
        .filter(|message| !message.key.starts_with("test."))
    {
        let names: BTreeSet<String> = message
            .args
            .iter()
            .map(|(name, _)| name.to_string())
            .collect();
        let counted = message
            .args
            .iter()
            .any(|(_, arg)| matches!(arg, Arg::Count(_)));
        let forms: Vec<String> = if counted {
            vec![
                format!("{}.one", message.key),
                format!("{}.other", message.key),
            ]
        } else {
            vec![message.key.to_string()]
        };
        for (language, texts) in [("en", &en), ("de", &de)] {
            for form in &forms {
                let text = texts
                    .get(form)
                    .unwrap_or_else(|| panic!("{language} has no text {form}"));
                assert_eq!(placeholders(text), names, "{language} {form}");
            }
        }
    }
}

/// "Undo" and "Redo" can be given other keys in the settings; a text that names their
/// standard keys would be wrong for whoever changed them.
#[test]
fn no_text_names_the_keys_of_undo_or_redo() {
    for (language, source) in [("en", LOCALE_EN), ("de", LOCALE_DE)] {
        for (key, text) in locale(source) {
            for fixed in ["Ctrl+Z", "Strg+Z", "Ctrl+Y", "Strg+Y", "Ctrl+Shift+Z"] {
                assert!(!text.contains(fixed), "{language} {key}: {text}");
            }
        }
    }
}
