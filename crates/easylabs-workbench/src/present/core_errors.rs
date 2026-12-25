//! The values and actions for errors of the graph: structure, blocks, wiring, shapes.

use super::{FixAction, SettingsPage, fields::Typed};
use easylabs_api::{BlockError, PlanError, UseError};
use easylabs_graph_model::PortAddr;
use easylabs_ir::{BlockId, GraphError, NameKind, NodeId, ReadError};

/// Jump to the input `input` of `node`.
fn focus_input(node: &NodeId, input: &str) -> FixAction {
    FixAction::FocusPort(PortAddr::Input {
        node: node.clone(),
        input: input.to_owned(),
    })
}

/// A number that may be larger than a whole number of the text layer holds.
fn number(value: u64) -> String {
    value.to_string()
}

/// Values of an error of the strict reader.
pub(super) fn read(error: &ReadError) -> Typed {
    let typed = Typed::new(error.code());
    match error {
        ReadError::TooLarge { limit } => typed.text("limit", limit),
        ReadError::DuplicateKey { key } => typed.text("key", key),
        ReadError::Syntax { detail } | ReadError::File { detail } => typed.text("detail", detail),
    }
}

/// Values and actions for an error of the structure of a graph.
pub(super) fn graph(error: &GraphError) -> Typed {
    let typed = Typed::new(error.code());
    match error {
        GraphError::Read(error) => read(error),
        GraphError::Format { detail } => typed.text("detail", detail),
        GraphError::UnsupportedSchemaVersion { found, supported } => {
            typed.text("found", found).text("supported", supported)
        }
        GraphError::TooLarge {
            what,
            found,
            maximum,
        } => typed
            .text("what", what)
            .text("found", found)
            .text("maximum", maximum),
        GraphError::NodeTooLarge {
            node,
            what,
            found,
            maximum,
        } => typed
            .node(node)
            .text("what", what)
            .text("found", found)
            .text("maximum", maximum)
            .then(FixAction::FocusNode(node.clone())),
        GraphError::InvalidNodeId { position, id, .. } => typed
            .text("position", position)
            .text("id", id)
            .then(FixAction::FocusNode(NodeId::new(id.clone()))),
        GraphError::InvalidName {
            node, kind, name, ..
        } => {
            let jump = match kind {
                NameKind::Input => focus_input(node, name),
                _ => FixAction::FocusNode(node.clone()),
            };
            typed
                .node(node)
                .text("kind", kind)
                .text("name", name)
                .then(jump)
        }
        GraphError::NonFiniteParam { node, param } => typed
            .node(node)
            .text("param", param)
            .then(FixAction::FocusNode(node.clone())),
        GraphError::DuplicateNode { node } => {
            typed.node(node).then(FixAction::FocusNode(node.clone()))
        }
        GraphError::DanglingInput {
            node,
            input,
            target,
        } => typed
            .node(node)
            .text("input", input)
            .text("target", target)
            .then(focus_input(node, input)),
        GraphError::SelfReference { node, input } => typed
            .node(node)
            .text("input", input)
            .then(focus_input(node, input)),
        GraphError::DanglingOutput { position, target } => {
            typed.text("position", position).text("target", target)
        }
        GraphError::Cycle { nodes } => {
            let typed = typed.text("nodes", ring(nodes));
            match nodes.first() {
                Some(first) => typed.then(FixAction::FocusNode(first.clone())),
                None => typed,
            }
        }
        GraphError::InvalidText { what } => typed.text("what", what),
    }
}

/// The ring as `a → b → a`; a long ring is cut and its length is stated.
fn ring(nodes: &[NodeId]) -> String {
    const SHOWN: usize = 16;
    let mut path: Vec<String> = nodes.iter().take(SHOWN).map(ToString::to_string).collect();
    if nodes.len() > SHOWN {
        // Without words, so that it reads the same in every language: "… (+21)".
        path.push(format!("… (+{})", nodes.len() - SHOWN));
    } else if let Some(first) = path.first().cloned() {
        path.push(first);
    }
    path.join(" → ")
}

/// Values and actions for a block that cannot be used as asked.
pub(super) fn use_error(error: &UseError) -> Typed {
    let typed = Typed::new(error.code());
    match error {
        UseError::UnknownBlock { block } => typed.text("block", block),
        UseError::WrongKind {
            block,
            expected,
            found,
        } => typed
            .text("block", block)
            .text("expected", expected)
            .text("found", found),
        UseError::UnknownParam { block, param } | UseError::MissingParam { block, param } => {
            typed.text("block", block).text("param", param)
        }
        UseError::ParamType {
            block,
            param,
            expected,
            found,
        } => typed
            .text("block", block)
            .text("param", param)
            .text("expected", expected)
            .text("found", found),
        UseError::Rejected { block, source } => typed.text("block", block).text("source", source),
    }
}

/// The block an error of the use of a block names.
fn block_of(error: &UseError) -> &BlockId {
    match error {
        UseError::UnknownBlock { block }
        | UseError::WrongKind { block, .. }
        | UseError::UnknownParam { block, .. }
        | UseError::MissingParam { block, .. }
        | UseError::ParamType { block, .. }
        | UseError::Rejected { block, .. } => block,
    }
}

/// Values and actions for a graph that cannot be planned.
pub(super) fn plan(error: &PlanError) -> Typed {
    let typed = Typed::new(error.code());
    match error {
        PlanError::Graph(error) => graph(error),
        PlanError::Block { node, source } => {
            let mut typed = use_error(source).node(node);
            typed = typed.then(FixAction::FocusNode(node.clone()));
            match source {
                UseError::UnknownBlock { .. } => {
                    typed.then(FixAction::OpenSettings(SettingsPage::Components))
                }
                UseError::WrongKind { .. } | UseError::Rejected { .. } => {
                    typed.then(FixAction::ShowBlock(block_of(source).clone()))
                }
                _ => typed,
            }
        }
        PlanError::UnknownInput { node, block, input } => typed
            .node(node)
            .text("block", block)
            .text("input", input)
            .then(focus_input(node, input))
            .then(FixAction::ShowBlock(BlockId::new(block.clone()))),
        PlanError::MissingInput { node, block, input } => typed
            .node(node)
            .text("block", block)
            .text("input", input)
            .then(focus_input(node, input))
            .then(FixAction::FocusNode(node.clone())),
        PlanError::BatchInputWired { node, input }
        | PlanError::MissingBatchField { node, input } => typed
            .node(node)
            .text("input", input)
            .then(focus_input(node, input)),
        PlanError::UnknownPort {
            node,
            input,
            from,
            port,
        } => typed
            .node(node)
            .text("input", input)
            .text("from", from)
            .text("port", port)
            .then(focus_input(node, input))
            .then(FixAction::FocusNode(from.clone())),
        PlanError::UnknownOutput {
            position,
            node,
            port,
        } => typed
            .text("position", position)
            .node(node)
            .text("port", port)
            .then(FixAction::FocusNode(node.clone())),
        PlanError::Shape { node, source } => {
            let typed = typed.node(node).text("source", source);
            match source {
                BlockError::Input { input, .. } => typed
                    .then(focus_input(node, input))
                    .then(FixAction::FocusNode(node.clone())),
                _ => typed.then(FixAction::FocusNode(node.clone())),
            }
        }
        PlanError::Contract {
            node,
            block,
            reason,
        } => typed
            .node(node)
            .text("block", block)
            .text("reason", reason)
            .then(FixAction::FocusNode(node.clone()))
            .then(FixAction::ShowBlock(BlockId::new(block.clone()))),
        PlanError::TooManyParameters { found, maximum } => {
            let shown = if *found == u64::MAX {
                "∞".to_owned()
            } else {
                number(*found)
            };
            typed.text("found", shown).text("maximum", number(*maximum))
        }
        PlanError::ParameterCountOverflow { node } => {
            typed.node(node).then(FixAction::FocusNode(node.clone()))
        }
    }
}
