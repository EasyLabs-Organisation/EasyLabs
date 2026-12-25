//! Names and descriptions for screen readers, and the texts of history steps.
//!
//! Everything here is a [`Msg`]: a key and its values, translated by the drawing layer. A
//! description is a name and a list of details; the drawing layer joins the details.

use crate::text::{count, int, text};
use crate::{
    Annotations, EditLabel, GeometryCache, GraphDoc, Msg, PortAddr, PortCatalog, ProblemRef,
    WireEnd, WireId,
};
use easylabs_ir::{NodeId, PortRef};

/// The accessibility role proposed for an element of the canvas.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AccessRole {
    /// A group: the canvas and every node.
    Group,
    /// A button: ports, wires and slots of the model output node.
    Button,
}

/// What a screen reader says about an element.
#[derive(Debug, Clone, PartialEq)]
pub struct Description {
    /// The role.
    pub role: AccessRole,
    /// The name.
    pub name: Msg,
    /// The description, in parts.
    pub details: Vec<Msg>,
    /// Whether the element is selected, for elements that can be.
    pub selected: Option<bool>,
}

fn port_text(port: &PortRef) -> String {
    format!("{}.{}", port.node, port.port)
}

/// The details about problems and stale annotations at one place.
fn problem_details(
    annotations: Option<&Annotations>,
    doc: &GraphDoc,
    problems: &[&ProblemRef],
) -> Vec<Msg> {
    let mut details = Vec::new();
    if !problems.is_empty() {
        details.push(Msg::new("graph.problems").with("count", count(problems.len())));
        for problem in problems {
            details.push(
                Msg::new("graph.problem.code").with("code", crate::Arg::Code(problem.code.clone())),
            );
            details.push(problem.what.clone());
        }
    }
    if annotations.is_some_and(|annotations| !annotations.is_current(doc)) {
        details.push(Msg::new("graph.annotations.stale"));
    }
    details
}

/// The canvas: the name of the graph, and how many nodes, wires and problems it has.
pub fn describe_canvas(doc: &GraphDoc, annotations: Option<&Annotations>) -> Description {
    let problems = annotations.map_or(0, Annotations::problem_count);
    let mut details = vec![
        Msg::new("graph.canvas.nodes").with("count", count(doc.graph().nodes.len())),
        Msg::new("graph.canvas.wires").with("count", count(doc.wires().len())),
        Msg::new("graph.canvas.problems").with("count", count(problems)),
    ];
    details.extend(problem_details(annotations, doc, &[]));
    Description {
        role: AccessRole::Group,
        name: Msg::new("graph.canvas.name").with("name", text(&doc.graph().name)),
        details,
        selected: None,
    }
}

/// A node: id and title; block, every input with its source and shape, every output with
/// its shape, and the problems at the node and its ports.
pub fn describe_node(
    doc: &GraphDoc,
    catalog: &PortCatalog,
    annotations: Option<&Annotations>,
    id: &NodeId,
    selected: bool,
) -> Option<Description> {
    let node = doc.node(id)?;
    let ports = catalog.ports_of(node, doc.graph());
    let shape = |port: &PortRef| annotations.and_then(|annotations| annotations.shape_of(port));
    let block_key = if ports.known {
        "graph.node.block"
    } else {
        "graph.node.unknown_block"
    };
    let mut details = vec![Msg::new(block_key).with("block", text(&node.block))];
    for input in &ports.inputs {
        let name = text(&input.name);
        details.push(match node.inputs.get(&input.name) {
            _ if input.from_batch => Msg::new("graph.node.input.data").with("input", name),
            Some(source) => match shape(source) {
                Some(found) => Msg::new("graph.node.input.wired_shape")
                    .with("input", name)
                    .with("source", text(port_text(source)))
                    .with("shape", text(found)),
                None => Msg::new("graph.node.input.wired")
                    .with("input", name)
                    .with("source", text(port_text(source))),
            },
            None => Msg::new("graph.node.input.open").with("input", name),
        });
    }
    for output in &ports.outputs {
        let port = PortRef {
            node: id.clone(),
            port: output.clone(),
        };
        details.push(match shape(&port) {
            Some(found) => Msg::new("graph.node.output_shape")
                .with("output", text(output))
                .with("shape", text(found)),
            None => Msg::new("graph.node.output").with("output", text(output)),
        });
    }
    let mut problems: Vec<&ProblemRef> = Vec::new();
    if let Some(annotations) = annotations {
        problems.extend(annotations.problems_of_node(id));
        problems.extend(
            annotations
                .port_problems
                .iter()
                .filter(|(port, _)| port.node() == id)
                .flat_map(|(_, found)| found),
        );
    }
    details.extend(problem_details(annotations, doc, &problems));
    Some(Description {
        role: AccessRole::Group,
        name: Msg::new("graph.node.name")
            .with("id", text(id))
            .with("title", text(&ports.title)),
        details,
        selected: Some(selected),
    })
}

/// A port: "input x of linear_1" with its source and shape, "not connected, required" or
/// "comes from the data"; an output with its shape and how many inputs read it.
///
/// The readers of an output are counted in the whole graph. A drawing layer that describes
/// many ports of a large graph uses [`describe_port_in`], which counts them at the node.
pub fn describe_port(
    doc: &GraphDoc,
    catalog: &PortCatalog,
    annotations: Option<&Annotations>,
    port: &PortAddr,
) -> Option<Description> {
    let readers = |source: &PortRef| {
        doc.readers_of(&source.node)
            .into_iter()
            .filter(|(_, from)| from == source)
            .count()
    };
    port_description(doc, catalog, annotations, port, readers)
}

/// Like [`describe_port`], with the readers of an output counted from the wires `cache`
/// keeps at its node ([`GeometryCache::wires_at`]): time in proportion to the wires of one
/// node instead of the whole graph. `cache` must be synced with `doc`.
pub fn describe_port_in(
    doc: &GraphDoc,
    catalog: &PortCatalog,
    annotations: Option<&Annotations>,
    cache: &GeometryCache,
    port: &PortAddr,
) -> Option<Description> {
    let readers = |source: &PortRef| {
        cache
            .wires_at(&source.node)
            .iter()
            .filter_map(|wire| cache.wire(wire))
            .filter(|wire| wire.source == *source)
            .count()
    };
    port_description(doc, catalog, annotations, port, readers)
}

fn port_description(
    doc: &GraphDoc,
    catalog: &PortCatalog,
    annotations: Option<&Annotations>,
    port: &PortAddr,
    readers: impl Fn(&PortRef) -> usize,
) -> Option<Description> {
    let node = doc.node(port.node())?;
    let ports = catalog.ports_of(node, doc.graph());
    let shape = |port: &PortRef| annotations.and_then(|annotations| annotations.shape_of(port));
    let (name, mut details) = match port {
        PortAddr::Input { node: id, input } => {
            let found = ports.input(input)?;
            let detail = match node.inputs.get(input) {
                _ if found.from_batch => Msg::new("graph.port.data").with("field", text(input)),
                Some(source) => match shape(source) {
                    Some(found) => Msg::new("graph.port.wired_shape")
                        .with("source", text(port_text(source)))
                        .with("shape", text(found)),
                    None => Msg::new("graph.port.wired").with("source", text(port_text(source))),
                },
                None => Msg::new("graph.port.open"),
            };
            let name = Msg::new("graph.port.input.name")
                .with("input", text(input))
                .with("node", text(id));
            (name, vec![detail])
        }
        PortAddr::Output {
            node: id,
            port: output,
        } => {
            if !ports.has_output(output) {
                return None;
            }
            let source = PortRef {
                node: id.clone(),
                port: output.clone(),
            };
            let mut details = Vec::new();
            if let Some(found) = shape(&source) {
                details.push(Msg::new("graph.port.output_shape").with("shape", text(found)));
            }
            let readers = readers(&source);
            if readers > 0 {
                details.push(Msg::new("graph.port.readers").with("count", count(readers)));
            }
            let name = Msg::new("graph.port.output.name")
                .with("output", text(output))
                .with("node", text(id));
            (name, details)
        }
    };
    let problems: Vec<&ProblemRef> = annotations
        .map(|annotations| annotations.problems_of_port(port).iter().collect())
        .unwrap_or_default();
    details.extend(problem_details(annotations, doc, &problems));
    Some(Description {
        role: AccessRole::Button,
        name,
        details,
        selected: None,
    })
}

/// A wire: from where to where, with the shape it carries and the problems at its end.
pub fn describe_wire(
    doc: &GraphDoc,
    annotations: Option<&Annotations>,
    wire: &WireId,
) -> Option<Description> {
    let source = doc.source_of(&wire.0)?;
    let from = text(port_text(source));
    let (name, end_problems) = match &wire.0 {
        WireEnd::Input { node, input } => {
            let name = Msg::new("graph.wire.name")
                .with("from", from)
                .with("to", text(format!("{node}.{input}")));
            let port = PortAddr::Input {
                node: node.clone(),
                input: input.clone(),
            };
            let problems: Vec<&ProblemRef> = annotations
                .map(|annotations| annotations.problems_of_port(&port).iter().collect())
                .unwrap_or_default();
            (name, problems)
        }
        WireEnd::GraphOutput { position } => {
            let name = Msg::new("graph.wire.to_output.name")
                .with("from", from)
                .with("position", int(position + 1));
            (name, Vec::new())
        }
    };
    let mut details = Vec::new();
    if let Some(found) = annotations.and_then(|annotations| annotations.shape_of(source)) {
        details.push(Msg::new("graph.wire.shape").with("shape", text(found)));
    }
    details.extend(problem_details(annotations, doc, &end_problems));
    Some(Description {
        role: AccessRole::Button,
        name,
        details,
        selected: None,
    })
}

/// A slot of the model output node, numbered from 1 for people; the slot after the last
/// graph output is the free one. `None` for a position further on.
pub fn describe_slot(
    doc: &GraphDoc,
    annotations: Option<&Annotations>,
    position: usize,
) -> Option<Description> {
    let outputs = &doc.graph().outputs;
    if position > outputs.len() {
        return None;
    }
    let Some(source) = outputs.get(position) else {
        return Some(Description {
            role: AccessRole::Button,
            name: Msg::new("graph.slot.free"),
            details: Vec::new(),
            selected: None,
        });
    };
    let mut details = vec![
        match annotations.and_then(|annotations| annotations.shape_of(source)) {
            Some(found) => Msg::new("graph.slot.reads_shape")
                .with("source", text(port_text(source)))
                .with("shape", text(found)),
            None => Msg::new("graph.slot.reads").with("source", text(port_text(source))),
        },
    ];
    if position == 0 {
        details.push(Msg::new("graph.slot.loss_hint"));
    }
    details.extend(problem_details(annotations, doc, &[]));
    Some(Description {
        role: AccessRole::Button,
        name: Msg::new("graph.slot.name").with("position", int(position + 1)),
        details,
        selected: None,
    })
}

/// The text of a history step, for "Undo: …" and "Redo: …".
pub fn label_of(label: &EditLabel) -> Msg {
    match label {
        EditLabel::AddNode { block } => Msg::new("graph.undo.add_node").with("block", text(block)),
        EditLabel::RemoveNodes { count: n } => {
            Msg::new("graph.undo.remove_nodes").with("count", count(*n))
        }
        EditLabel::Connect => Msg::new("graph.undo.connect"),
        EditLabel::Disconnect => Msg::new("graph.undo.disconnect"),
        EditLabel::MoveNodes { count: n } => {
            Msg::new("graph.undo.move_nodes").with("count", count(*n))
        }
        EditLabel::SetParam { name } => Msg::new("graph.undo.set_param").with("name", text(name)),
        EditLabel::RenameNode => Msg::new("graph.undo.rename"),
        EditLabel::ReplaceBlock => Msg::new("graph.undo.replace_block"),
        EditLabel::AddOutput => Msg::new("graph.undo.add_output"),
        EditLabel::RemoveOutput => Msg::new("graph.undo.remove_output"),
        EditLabel::Paste { count: n } => Msg::new("graph.undo.paste").with("count", count(*n)),
        EditLabel::Duplicate { count: n } => {
            Msg::new("graph.undo.duplicate").with("count", count(*n))
        }
        EditLabel::MakeGroup => Msg::new("graph.undo.group"),
        EditLabel::Ungroup => Msg::new("graph.undo.ungroup"),
        EditLabel::CollapseGroup { collapsed: true } => Msg::new("graph.undo.collapse_group"),
        EditLabel::CollapseGroup { collapsed: false } => Msg::new("graph.undo.expand_group"),
        EditLabel::RenameGroup => Msg::new("graph.undo.rename_group"),
        EditLabel::MoveGroup => Msg::new("graph.undo.move_group"),
        EditLabel::SwitchFlow => Msg::new("graph.undo.switch_flow"),
    }
}
