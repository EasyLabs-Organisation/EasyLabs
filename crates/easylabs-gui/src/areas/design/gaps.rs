//! What a model still lacks and one click can fill in: an input nothing is wired to, a number
//! without a default, and an output. They are recognized at the graph itself, so they are gone
//! from the screen as soon as they are filled in, also before the next check has ended.
//!
//! A check calls the first two a problem. A model without an output passes its check, but where
//! something else is wrong with it the output counts with the rest ([`unnamed`]): whoever puts
//! it in order sees all of what is left to do.

use super::forms::param_title;
use super::insert::{open_end, read_outputs, usable_value};
use super::session::Session;
use crate::{GuiError, UiTexts};
use easylabs_api::{ParamKind, PlanError, UseError};
use easylabs_graph_model::{
    Arg, Edit, EditLabel, GraphDoc, Msg, PortAddr, RecordedEdit, WireEnd, can_connect,
};
use easylabs_ir::{NodeId, ParamValue, PortRef};
use easylabs_workbench::{CoreFailure, Place, Problem};
use std::collections::BTreeSet;

/// Something a model lacks.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Gap {
    /// An input that has to be wired and is not.
    Input {
        /// The node.
        node: NodeId,
        /// Its input.
        input: String,
    },
    /// A parameter that has to be stated and is not.
    Value {
        /// The node.
        node: NodeId,
        /// Its parameter.
        name: String,
    },
    /// The output of the model, to which nothing is wired.
    Output,
}

/// What the graph of `session` lacks and `problems`, those of its check, do not say, in the order
/// of the nodes. A core may stop at the first problem it finds, and none calls a missing output
/// one.
pub fn unnamed(problems: &[Problem], session: &Session) -> Vec<CoreFailure> {
    let named = problems.iter();
    let named: BTreeSet<Gap> = named
        .filter_map(|problem| Gap::of(problem, session))
        .collect();
    let lacks = |gap: &Gap| gap.is_open(&session.doc) && !named.contains(gap);
    let graph = session.doc.graph();
    let mut found = Vec::new();
    for node in &graph.nodes {
        let ports = session.catalog.ports_of(node, graph);
        for input in ports.inputs.iter().filter(|input| !input.from_batch) {
            let gap = Gap::Input {
                node: node.id.clone(),
                input: input.name.clone(),
            };
            if lacks(&gap) {
                found.push(CoreFailure::from(PlanError::MissingInput {
                    node: node.id.clone(),
                    block: node.block.to_string(),
                    input: input.name.clone(),
                }));
            }
        }
        let block = session.blocks.get(&node.block);
        let params = block.into_iter().flat_map(|block| &block.spec.params);
        for param in params.filter(|param| param.default.is_none()) {
            let gap = Gap::Value {
                node: node.id.clone(),
                name: param.name.clone(),
            };
            if lacks(&gap) {
                found.push(CoreFailure::from(PlanError::Block {
                    node: node.id.clone(),
                    source: UseError::MissingParam {
                        block: node.block.clone(),
                        param: param.name.clone(),
                    },
                }));
            }
        }
    }
    if session.lacks_output() && lacks(&Gap::Output) {
        let error = GuiError::NoModelOutput;
        found.push(CoreFailure::other(error.code(), error.to_string()));
    }
    found
}

impl Gap {
    /// What the graph of `session` lacks now where `problem` is, if one click could fill it in.
    pub fn of(problem: &Problem, session: &Session) -> Option<Self> {
        if problem.failure.code == GuiError::NoModelOutput.code() {
            return Some(Self::Output);
        }
        Self::at(&problem.place, session)
    }

    /// The gap the graph of `session` has at `place` now, if it has one there.
    fn at(place: &Place, session: &Session) -> Option<Self> {
        match place {
            Place::Port(PortAddr::Input { node, input }) => {
                let found = session.doc.node(node)?;
                let ports = session.catalog.ports_of(found, session.doc.graph());
                let asks = ports.input(input).is_some_and(|port| !port.from_batch);
                let gap = Self::Input {
                    node: node.clone(),
                    input: input.clone(),
                };
                (asks && gap.is_open(&session.doc)).then_some(gap)
            }
            Place::Param { node, param } => {
                let found = session.doc.node(node)?;
                let spec = session.blocks.get(&found.block)?.spec.param(param)?;
                let gap = Self::Value {
                    node: node.clone(),
                    name: param.clone(),
                };
                (spec.default.is_none() && gap.is_open(&session.doc)).then_some(gap)
            }
            _ => None,
        }
    }

    /// Whether the graph still has the gap. It has none at a node that is gone.
    pub fn is_open(&self, doc: &GraphDoc) -> bool {
        match self {
            Self::Input { node, input } => doc
                .node(node)
                .is_some_and(|found| !found.inputs.contains_key(input)),
            Self::Value { node, name } => doc
                .node(node)
                .is_some_and(|found| !found.params.contains_key(name)),
            Self::Output => doc.graph().outputs.is_empty(),
        }
    }

    /// The gap in a few words, for its node on the canvas; `None` if it is at no node.
    pub fn in_short(&self) -> Option<Msg> {
        Some(match self {
            Self::Input { input, .. } => Msg::new("graph_view.problem.open_input")
                .with("input", Arg::Text(super::look::safe(input))),
            Self::Value { name, .. } => Msg::new("graph_view.problem.missing_value")
                .with("name", Arg::Text(super::look::safe(name))),
            Self::Output => return None,
        })
    }

    /// The gap in one sentence.
    pub fn sentence(&self, session: &Session, texts: &UiTexts) -> String {
        match self {
            Self::Input { node, input } => {
                let (block, input) = (session.name_of(node), super::look::safe(input));
                let args = [("block", block.as_str()), ("input", input.as_str())];
                texts.format("design.fix.open_input", &args)
            }
            Self::Value { node, name } => {
                let block = session.name_of(node);
                // As the field below the card is called.
                let name = match session.doc.node(node) {
                    Some(found) => param_title(&found.block, name, texts),
                    None => super::look::safe(name),
                };
                let args = [("block", block.as_str()), ("name", name.as_str())];
                texts.format("design.fix.missing_value", &args)
            }
            Self::Output => texts.text("design.fix.open_output"),
        }
    }

    /// What fills the gap, as the text of a button and one step of the history. `None` where
    /// EasyLabs cannot tell what belongs there. It is looked for in the whole graph;
    /// [`Session::filling`] keeps what was found.
    pub fn filling(&self, session: &Session, texts: &UiTexts) -> Option<(String, RecordedEdit)> {
        let doc = &session.doc;
        match self {
            Self::Input { node, input } => {
                let from = source_for(session, node, input)?;
                let source = session.name_of(&from.node);
                let label = texts.format("design.fix.connect", &[("source", &source)]);
                let to = WireEnd::Input {
                    node: node.clone(),
                    input: input.clone(),
                };
                let edit = doc.plan_connect(from, to).ok()?;
                Some((label, step(edit, EditLabel::Connect)))
            }
            Self::Value { node, name } => {
                let found = doc.node(node)?;
                let spec = session.blocks.get(&found.block)?.spec.param(name)?;
                if spec.kind != ParamKind::Int {
                    return None;
                }
                let sources: Vec<&NodeId> = found.inputs.values().map(|from| &from.node).collect();
                let value = usable_value(doc, &sources, &found.params, name)?;
                let label = texts.format("design.fix.use_value", &[("value", &value.to_string())]);
                let value = Some(ParamValue::Int(value));
                let edit = doc.plan_set_param(node, name, value).ok()?;
                Some((
                    label,
                    step(edit, EditLabel::SetParam { name: name.clone() }),
                ))
            }
            Self::Output => {
                let limits = &session.project.limits.graph;
                let edit = doc.plan_add_output(open_end(session)?, limits).ok()?;
                let label = texts.text("design.toolbar.connect_output");
                Some((label, step(edit, EditLabel::AddOutput)))
            }
        }
    }
}

/// `edit` as a step of its own.
fn step(edit: Edit, label: EditLabel) -> RecordedEdit {
    RecordedEdit {
        edit,
        label,
        merge: None,
    }
}

/// The output the open input `input` of `node` is most likely meant to read: the nearest one
/// that nothing reads yet, else the nearest of all. Never one the node reads already: that would
/// only take the same numbers twice.
fn source_for(session: &Session, node: &NodeId, input: &str) -> Option<PortRef> {
    let Session {
        doc,
        catalog,
        cache,
        ..
    } = session;
    let graph = doc.graph();
    let reader = doc.node(node)?;
    let here = cache.node(node).and_then(|shape| shape.input(input));
    let read: BTreeSet<(&NodeId, &str)> = read_outputs(graph)
        .into_iter()
        .map(|from| (&from.node, from.port.as_str()))
        .collect();
    // Whether it is read, how far away it is, and where it stands in the graph.
    let mut outputs: Vec<(bool, f32, usize, usize)> = Vec::new();
    for (index, other) in graph.nodes.iter().enumerate() {
        if other.id == *node {
            continue;
        }
        let shape = cache.node(&other.id);
        let ports = catalog.ports_of(other, graph);
        for (place, port) in ports.outputs.iter().enumerate() {
            let known = |from: &PortRef| from.node == other.id && from.port == *port;
            if reader.inputs.values().any(known) {
                continue;
            }
            let there = shape.and_then(|shape| shape.output(port));
            let distance = match (here, there) {
                (Some(here), Some(there)) => here.distance(there),
                _ => f32::INFINITY,
            };
            let is_read = read.contains(&(&other.id, port.as_str()));
            outputs.push((is_read, distance, index, place));
        }
    }
    outputs.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)));
    let end = WireEnd::Input {
        node: node.clone(),
        input: input.to_owned(),
    };
    outputs.into_iter().find_map(|(_, _, index, place)| {
        let other = graph.nodes.get(index)?;
        let port = catalog.ports_of(other, graph).outputs.get(place)?.clone();
        let node = other.id.clone();
        let output = PortRef { node, port };
        can_connect(doc, catalog, &output, &end)
            .is_ok()
            .then_some(output)
    })
}
