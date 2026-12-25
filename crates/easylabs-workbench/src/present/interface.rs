//! Errors the interface meets while it edits the graph itself.

use super::{
    FixAction, Presentation,
    fields::{Typed, build},
};
use crate::Place;
use easylabs_graph_model::EditError;

/// The message for an edit of the graph that was refused.
///
/// The editor checks what it can before the core does, so these errors come from the
/// interface itself and are not wrapped in a [`CoreFailure`](crate::CoreFailure).
pub fn present_edit_error(error: &EditError) -> Presentation {
    let typed = Typed::new(error.code());
    let (typed, place) = match error {
        EditError::UnknownNode { node } => (typed.node(node), Place::Graph),
        EditError::NodeExists { node } => (
            typed.node(node).then(FixAction::FocusNode(node.clone())),
            Place::Node(node.clone()),
        ),
        EditError::InvalidName { name, .. } => (typed.text("name", name), Place::Graph),
        EditError::TooManyNodes { maximum } | EditError::TooManyOutputs { maximum } => {
            (typed.text("maximum", maximum), Place::Graph)
        }
        EditError::Stale { .. }
        | EditError::NotFinite { .. }
        | EditError::NothingToGroup
        | EditError::UnknownGroup { .. }
        | EditError::InvalidGroups { .. } => (typed, Place::Graph),
    };
    build(typed, &error.to_string(), &place)
}
