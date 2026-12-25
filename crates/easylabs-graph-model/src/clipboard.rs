//! Copy, paste and duplicate from the keyboard.

use crate::keyboard::step;
use crate::state::refused;
use crate::text::count;
use crate::{
    CanvasRequest, CanvasVec, EditLabel, EditorContext, EditorOutcome, EditorState, Focus,
    LayoutSpacing, Msg, PasteError, copy_fragment, plan_duplicate, plan_paste,
};

impl EditorState {
    pub(crate) fn duplicate(&mut self, context: &EditorContext<'_>) -> EditorOutcome {
        let targets = self.targets();
        if targets.is_empty() {
            return EditorOutcome::default();
        }
        let gap = 2.0 * context.config.grid_step;
        match plan_duplicate(
            context.doc,
            &targets,
            CanvasVec::new(gap, gap),
            context.limits,
        ) {
            Ok((edit, added)) => {
                let label = EditLabel::Duplicate { count: added.len() };
                let said = Msg::new("graph.nodes.duplicated").with("count", count(added.len()));
                self.take_up(added);
                EditorOutcome::change(step(edit, label), vec![said])
            }
            Err(error) => EditorOutcome::say(vec![refused(&error)]),
        }
    }

    pub(crate) fn copy(&mut self, context: &EditorContext<'_>) -> EditorOutcome {
        let targets = self.targets();
        copy_nodes(context, &targets)
    }

    /// Copies the selection and removes it: the request for the clipboard and the removal
    /// in one outcome. Copied and removed are the same nodes, wherever the focus is (a
    /// focused wire or output is not what Delete would take here). Nothing is removed if
    /// the copy fails.
    pub(crate) fn cut(&mut self, context: &EditorContext<'_>) -> EditorOutcome {
        let targets = self.targets();
        let copied = copy_nodes(context, &targets);
        if copied.request.is_none() {
            return copied;
        }
        let removed = self.remove_nodes(context, &targets);
        let mut announce = copied.announce;
        announce.extend(removed.announce);
        EditorOutcome {
            edit: removed.edit,
            announce,
            request: copied.request,
        }
    }

    pub(crate) fn paste(&mut self, context: &EditorContext<'_>, clipboard: &str) -> EditorOutcome {
        let at = self.view.to_canvas(context.viewport.center());
        let planned = plan_paste(
            context.doc,
            clipboard,
            at,
            context.catalog,
            context.cache.metrics(),
            &LayoutSpacing::default(),
            context.limits,
        );
        match planned {
            Ok((edit, added)) => {
                let label = EditLabel::Paste { count: added.len() };
                let said = Msg::new("graph.nodes.pasted").with("count", count(added.len()));
                self.take_up(added);
                EditorOutcome::change(step(edit, label), vec![said])
            }
            Err(PasteError::Edit(error)) => EditorOutcome::say(vec![refused(&error)]),
            Err(PasteError::Graph(_) | PasteError::Empty) => {
                EditorOutcome::say(vec![Msg::new("graph.paste.invalid")])
            }
        }
    }

    /// The nodes that came in are what the next command is about: they are selected, and the
    /// first has the focus, which Rename and Inspect go by.
    fn take_up(&mut self, added: Vec<easylabs_ir::NodeId>) {
        if let Some(first) = added.first() {
            self.focus = Focus::Node(first.clone());
        }
        self.selection.set(added);
    }
}

/// The nodes `targets` as text for the clipboard; nothing for no nodes.
fn copy_nodes(
    context: &EditorContext<'_>,
    targets: &std::collections::BTreeSet<easylabs_ir::NodeId>,
) -> EditorOutcome {
    if targets.is_empty() {
        return EditorOutcome::default();
    }
    match copy_fragment(context.doc, targets) {
        Ok(fragment) => EditorOutcome {
            edit: None,
            announce: vec![Msg::new("graph.nodes.copied").with("count", count(targets.len()))],
            request: Some(CanvasRequest::CopyText(fragment)),
        },
        Err(error) => EditorOutcome::say(vec![
            Msg::new("graph.edit.refused").with("code", crate::Arg::Code(error.code().to_owned())),
        ]),
    }
}
