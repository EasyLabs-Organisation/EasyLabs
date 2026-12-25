//! The keys the canvas answers itself: undo and redo (asked of the caller, who owns the
//! history) and the groups of nodes.

use crate::ViewRequest;
use crate::dispatch::{Answers, Dispatch};
use crate::groups::GroupLayout;
use crate::input_map::ViewCommand;
use crate::intercept::collapse;
use easylabs_graph_model::{
    Arg, CanvasVec, Direction, EditLabel, EditorContext, EditorOutcome, EditorState, Entry, Msg,
    NodeGroup,
};

impl Dispatch<'_> {
    /// Answers a key the canvas handles itself.
    pub(crate) fn view_command(
        &self,
        state: &mut EditorState,
        groups: &GroupLayout,
        command: ViewCommand,
        answers: &mut Answers,
    ) -> EditorOutcome {
        match command {
            ViewCommand::Undo => {
                answers.view_requests.push(ViewRequest::Undo);
                EditorOutcome::default()
            }
            ViewCommand::Redo => {
                answers.view_requests.push(ViewRequest::Redo);
                EditorOutcome::default()
            }
            ViewCommand::Find => {
                answers.view_requests.push(ViewRequest::Find);
                EditorOutcome::default()
            }
            ViewCommand::Group => self.group_selection(state),
            ViewCommand::Ungroup => match self.group_at_focus(state, groups) {
                Some(group) => self.ungroup(group),
                None => say(Msg::new("graph_view.group.none")),
            },
            ViewCommand::ToggleCollapse => match self.group_at_focus(state, groups) {
                Some(group) => collapse(self.doc, &group.id, !group.collapsed),
                None => say(Msg::new("graph_view.group.none")),
            },
        }
    }

    /// The group the focus is in: the collapsed box that hides it, else the innermost group
    /// of the node in focus.
    pub(crate) fn group_at_focus(
        &self,
        state: &EditorState,
        groups: &GroupLayout,
    ) -> Option<&NodeGroup> {
        let node = state.focus.node()?;
        if let Some(found) = groups.box_of(node) {
            return self.doc.groups().get(found.index);
        }
        self.doc.group_of(node)
    }

    /// Puts the selected nodes into a new group; without a selection the node in focus, or the
    /// whole collapsed group that hides it, which is one thing.
    fn group_selection(&self, state: &EditorState) -> EditorOutcome {
        let mut targets = state.selection.nodes().clone();
        if targets.is_empty()
            && let Some(node) = state.focus.node()
        {
            match self.doc.hidden_by(node) {
                Some(closed) => targets.extend(self.doc.group_nodes(&closed.id)),
                None => {
                    targets.insert(node.clone());
                }
            }
        }
        let number = u64::try_from(self.doc.groups().len() + 1).unwrap_or(u64::MAX);
        let title = self
            .texts
            .render(&Msg::new("graph_view.group.default_title").with("number", Arg::Count(number)));
        match self.doc.plan_group(&targets, &title) {
            Ok(edit) => EditorOutcome {
                edit: Some(Entry {
                    edit,
                    label: EditLabel::MakeGroup,
                    merge: None,
                }),
                announce: vec![Msg::new("graph_view.group.made").with("title", Arg::Text(title))],
                request: None,
            },
            Err(error) => {
                say(Msg::new("graph.edit.refused").with("code", Arg::Code(error.code().to_owned())))
            }
        }
    }

    fn ungroup(&self, group: &NodeGroup) -> EditorOutcome {
        let Ok(edit) = self.doc.plan_ungroup(&group.id) else {
            return EditorOutcome::default();
        };
        EditorOutcome {
            edit: Some(Entry {
                edit,
                label: EditLabel::Ungroup,
                merge: None,
            }),
            announce: vec![
                Msg::new("graph_view.group.dissolved")
                    .with("title", Arg::Text(group.title.clone())),
            ],
            request: None,
        }
    }
}

/// An outcome that only says `message`.
fn say(message: Msg) -> EditorOutcome {
    EditorOutcome {
        announce: vec![message],
        ..EditorOutcome::default()
    }
}

/// (Ctrl+arrow on a collapsed group) Moves the group `id` with every node in it by one
/// grid step in `direction` of the model, or four with `large`, as one step.
pub(crate) fn nudge_group(
    context: &EditorContext<'_>,
    id: &str,
    direction: Direction,
    large: bool,
) -> EditorOutcome {
    let (x, y) = direction.unit();
    let distance = context.config.grid_step * if large { 4.0 } else { 1.0 };
    let by = CanvasVec::new(x * distance, y * distance);
    match context.doc.plan_move_group(id, by) {
        Ok(edit) => EditorOutcome {
            edit: Some(Entry {
                edit,
                label: EditLabel::MoveGroup,
                merge: None,
            }),
            ..EditorOutcome::default()
        },
        Err(error) => {
            say(Msg::new("graph.edit.refused").with("code", Arg::Code(error.code().to_owned())))
        }
    }
}
