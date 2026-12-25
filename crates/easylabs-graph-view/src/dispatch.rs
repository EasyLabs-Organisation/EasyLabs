//! Hands the input of a frame to the editor, one input at a time, and collects its answers.
//!
//! Most input goes to the model unchanged, mirrored with the flow direction. The canvas
//! steps in only where it draws something the model does not know: the overview map and
//! the groups of nodes as boxes and frames; and it answers undo, redo and the group keys
//! itself (`view_commands`). An edit is
//! handed back before the next input is handled, so that the next input sees the document
//! with the edit; the rest of the frame's input waits for the next frame.

use crate::a11y_tree::{self, Chosen};
use crate::gather::{Gathered, gather};
use crate::groups::{self, GroupLayout};
use crate::input_map::{Input, Pointer, command_to_model};
use crate::intercept::collapse;
use crate::minimap::Minimap;
use crate::view_commands::nudge_group;
use crate::{CanvasTexts, FlowDirection, Projection, ViewRequest, ViewSettings};
use easylabs_egui_kit::KitTheme;
use easylabs_graph_model::{
    Annotations, Arg, CanvasRect, CanvasRequest, Direction, EditorCommand, EditorConfig,
    EditorContext, EditorOutcome, EditorState, Focus, GeometryCache, Gesture, GraphDoc, Modifiers,
    Msg, PointerButton, PortCatalog, RecordedEdit,
};
use easylabs_ir::{GraphLimits, NodeId};
use egui::{Context, Id, LayerId, Pos2, Rect};

/// What the editor answered to the input of one frame.
#[derive(Debug, Default)]
pub(crate) struct Answers {
    pub(crate) edits: Vec<RecordedEdit>,
    pub(crate) announcements: Vec<Msg>,
    pub(crate) requests: Vec<CanvasRequest>,
    pub(crate) view_requests: Vec<ViewRequest>,
}

/// What the canvas keeps about the pointer and the keyboard between frames.
#[derive(Debug, Clone, Default)]
pub(crate) struct CanvasMemory {
    /// Input of an earlier frame that waits for an edit to be committed.
    pub(crate) stash: Vec<Input>,
    /// A button went down on the canvas and has not come up yet.
    pub(crate) owned: bool,
    /// Whether the canvas held the keyboard focus at the end of the last frame.
    pub(crate) had_focus: bool,
    /// The overview map as it was when a drag on it began.
    pub(crate) minimap_drag: Option<Minimap>,
    /// What the sizes of the nodes were last measured for. Measuring is skipped while it
    /// stays the same.
    pub(crate) measured: Option<crate::prepare::MeasuredFor>,
    /// The titles several nodes have.
    pub(crate) shared_titles: crate::shared_titles::SharedTitles,
    /// The names and descriptions of the elements in the accessibility tree.
    pub(crate) descriptions: crate::a11y_cache::Descriptions,
    /// The document all of this was kept for.
    pub(crate) doc: Option<easylabs_graph_model::DocId>,
}

impl CanvasMemory {
    /// Forgets what was kept for another document than `doc`: a canvas may be handed
    /// another document under the same name, at the same revision. Whether a button is
    /// down and whether the canvas has the focus stay; they belong to the window.
    pub(crate) fn keep_for(&mut self, doc: &GraphDoc) {
        if self.doc != Some(doc.id()) {
            *self = Self {
                owned: self.owned,
                had_focus: self.had_focus,
                doc: Some(doc.id()),
                ..Self::default()
            };
        }
    }
}

/// Everything the input of one frame is handled with.
pub(crate) struct Dispatch<'a> {
    pub(crate) doc: &'a GraphDoc,
    pub(crate) catalog: &'a PortCatalog,
    pub(crate) cache: &'a GeometryCache,
    pub(crate) config: &'a EditorConfig,
    pub(crate) limits: &'a GraphLimits,
    pub(crate) annotations: Option<&'a Annotations>,
    pub(crate) settings: &'a ViewSettings,
    pub(crate) texts: &'a CanvasTexts,
    pub(crate) theme: &'a KitTheme,
    /// The canvas in the window.
    pub(crate) rect: Rect,
    /// What of it is in sight; the rest is scrolled away.
    pub(crate) shown: Rect,
}

/// Keeps only the last of consecutive moves of the pointer.
fn coalesce(inputs: Vec<Input>) -> Vec<Input> {
    let mut kept: Vec<Input> = Vec::with_capacity(inputs.len());
    for input in inputs {
        let replaces = matches!(
            (kept.last(), &input),
            (
                Some(Input::Pointer(Pointer::Move { .. })),
                Input::Pointer(Pointer::Move { .. })
            )
        );
        if replaces {
            kept.pop();
        }
        kept.push(input);
    }
    kept
}

/// The text "no node further …" in the direction on the screen instead of the model's.
fn screen_direction(message: Msg, projection: &Projection) -> Msg {
    const PREFIX: &str = "graph.focus.no_node.";
    let Some(name) = message.key.strip_prefix(PREFIX) else {
        return message;
    };
    let all = [
        Direction::Left,
        Direction::Right,
        Direction::Up,
        Direction::Down,
    ];
    let Some(direction) = all.into_iter().find(|direction| direction.name() == name) else {
        return message;
    };
    let key = format!("{PREFIX}{}", projection.direction(direction).name());
    Msg {
        key: key.into(),
        ..message
    }
}

/// Adds to `outcome` that the node now in focus lies in a collapsed group, if it moved there
/// from `before`.
fn note_hidden(doc: &GraphDoc, state: &EditorState, before: &Focus, outcome: &mut EditorOutcome) {
    if state.focus == *before {
        return;
    }
    if let Some(node) = state.focus.node()
        && let Some(group) = doc.hidden_by(node)
    {
        outcome.announce.push(
            Msg::new("graph_view.group.hidden")
                .with("node", Arg::Text(node.to_string()))
                .with("title", Arg::Text(group.title.clone())),
        );
    }
}

/// What the editor answers to `command`, given in the directions of the screen, for a graph
/// shown in `flow`. The keys of the canvas itself go this way, and so has every other command
/// for the canvas to go: a key bound in the settings, an entry of a menu.
///
/// From top to bottom the model lies mirrored ([`Projection`]), so a direction is turned
/// first. A collapsed group in focus is one thing: [`EditorCommand::Activate`] opens it,
/// moving moves all of it, deleting, copying and duplicating take all its nodes unless
/// others are selected, and what works on one node says to open the group first.
pub fn handle_command(
    state: &mut EditorState,
    context: &EditorContext<'_>,
    flow: FlowDirection,
    command: EditorCommand,
) -> EditorOutcome {
    let doc = context.doc;
    // Only the flow direction counts for a direction.
    let projection = Projection {
        flow,
        origin: Pos2::ZERO,
        view: state.view,
    };
    let closed = match &state.focus {
        Focus::Node(node) if state.connect.is_none() => doc.hidden_by(node),
        _ => None,
    };
    if let Some(group) = closed {
        match command {
            EditorCommand::Activate => return collapse(doc, &group.id, false),
            EditorCommand::Nudge { direction, large } => {
                let direction = projection.direction(direction);
                return nudge_group(context, &group.id, direction, large);
            }
            EditorCommand::Delete
            | EditorCommand::Copy
            | EditorCommand::Cut
            | EditorCommand::Duplicate
                if state.selection.is_empty() =>
            {
                state.selection.set(doc.group_nodes(&group.id));
            }
            EditorCommand::Rename | EditorCommand::Inspect => {
                return EditorOutcome {
                    announce: vec![
                        Msg::new("graph_view.group.open_first")
                            .with("title", Arg::Text(group.title.clone())),
                    ],
                    ..EditorOutcome::default()
                };
            }
            _ => {}
        }
    }
    let before = state.focus.clone();
    let mut outcome = state.handle_command(context, command_to_model(command, &projection));
    outcome.announce = std::mem::take(&mut outcome.announce)
        .into_iter()
        .map(|message| screen_direction(message, &projection))
        .collect();
    note_hidden(doc, state, &before, &mut outcome);
    outcome
}

impl Dispatch<'_> {
    /// How the canvas shows `state` now.
    pub(crate) fn projection(&self, state: &EditorState) -> Projection {
        Projection::new(self.settings.flow, self.rect, state.view)
    }

    /// What the editor reads, for the view of `projection`.
    pub(crate) fn context(&self, projection: &Projection) -> EditorContext<'_> {
        EditorContext {
            doc: self.doc,
            catalog: self.catalog,
            cache: self.cache,
            config: self.config,
            limits: self.limits,
            annotations: self.annotations,
            viewport: projection.viewport_for_model(self.rect),
        }
    }

    /// Where the groups are under `projection`.
    pub(crate) fn groups(&self, projection: &Projection) -> GroupLayout {
        groups::layout(self.doc, self.cache, self.theme, projection)
    }

    /// The overview map under `projection`, if it is shown. Where it comes only when it is
    /// needed, a graph without nodes has none, nor has one that is in sight as a whole.
    pub(crate) fn minimap(&self, projection: &Projection) -> Option<Minimap> {
        if self.settings.minimap && self.settings.minimap_when_needed {
            let seen = projection.rect_to_canvas(self.rect);
            let in_sight =
                |content: CanvasRect| seen.contains(content.min) && seen.contains(content.max);
            let empty = self.doc.graph().nodes.is_empty();
            if empty || self.cache.content_bounds().is_none_or(in_sight) {
                return None;
            }
        }
        Minimap::place(self.settings, self.theme, self.rect, self.cache, projection)
    }

    /// Handles the input of this frame for the canvas `id` on `layer`: first the input left
    /// from earlier frames, then the focus gained without a click, then what the search or
    /// assistive technology goes to, then the input of the frame. A gesture whose button
    /// came up where the canvas could not see it, outside the window, ends here. Input after
    /// an edit waits in `memory` for the next frame.
    pub(crate) fn frame(
        &self,
        ctx: &Context,
        id: Id,
        layer: LayerId,
        state: &mut EditorState,
        memory: &mut CanvasMemory,
    ) -> (Answers, Gathered) {
        let gained = ctx.memory(|egui| egui.has_focus(id)) && !memory.had_focus;
        let busy = state.gesture != Gesture::Idle || memory.minimap_drag.is_some();
        let places = (self.rect, self.shown);
        let mut gathered = gather(ctx, id, layer, places, memory, busy);
        let mut inputs = std::mem::take(&mut memory.stash);
        if gained {
            inputs.push(Input::FocusGained);
        }
        let jump = ctx.data_mut(|data| data.remove_temp::<Option<NodeId>>(id.with("jump")));
        if let Some(node) = jump.flatten() {
            // The keyboard comes along, so that the arrows go on from the node.
            ctx.memory_mut(|egui| egui.request_focus(id));
            inputs.push(Input::Jump(node));
        }
        for chosen in a11y_tree::clicked(ctx, id, self.doc, self.catalog) {
            ctx.memory_mut(|egui| egui.request_focus(id));
            inputs.push(Input::Choose(chosen));
        }
        inputs.append(&mut gathered.inputs);
        let mut answers = Answers::default();
        memory.stash = self.run(state, memory, inputs, &mut answers);
        if memory.stash.is_empty() && !gathered.any_down {
            memory.minimap_drag = None;
            memory.owned = false;
            if state.gesture != Gesture::Idle {
                let release = Pointer::Release {
                    at: gathered.pointer.unwrap_or(self.rect.center()),
                    button: PointerButton::Primary,
                    modifiers: Modifiers::default(),
                };
                let inputs = vec![Input::Pointer(release)];
                memory.stash = self.run(state, memory, inputs, &mut answers);
            }
        }
        (answers, gathered)
    }

    /// Handles `inputs` in order until one makes an edit; returns the inputs left for the
    /// next frame.
    pub(crate) fn run(
        &self,
        state: &mut EditorState,
        memory: &mut CanvasMemory,
        inputs: Vec<Input>,
        answers: &mut Answers,
    ) -> Vec<Input> {
        let mut inputs = inputs.into_iter();
        while let Some(input) = inputs.next() {
            let outcome = self.one(state, memory, input, answers);
            let edited = outcome.edit.is_some();
            answers.edits.extend(outcome.edit);
            answers.announcements.extend(outcome.announce);
            answers.requests.extend(outcome.request);
            if edited {
                return coalesce(inputs.collect());
            }
        }
        Vec::new()
    }

    fn one(
        &self,
        state: &mut EditorState,
        memory: &mut CanvasMemory,
        input: Input,
        answers: &mut Answers,
    ) -> EditorOutcome {
        let projection = self.projection(state);
        let context = self.context(&projection);
        match input {
            Input::FocusGained => state.on_focus_gained(&context),
            Input::Command(command) => handle_command(state, &context, self.settings.flow, command),
            Input::View(command) => {
                let groups = self.groups(&projection);
                self.view_command(state, &groups, command, answers)
            }
            Input::Pointer(pointer) => self.pointer(state, memory, &projection, pointer),
            Input::Jump(node) => {
                let before = state.focus.clone();
                let mut outcome = state.focus_node(&context, &node);
                note_hidden(self.doc, state, &before, &mut outcome);
                outcome
            }
            Input::Choose(Chosen::Element(focus)) => state.choose(&context, focus),
            Input::Choose(Chosen::ClosedGroup(group)) => collapse(self.doc, &group, false),
        }
    }

    fn pointer(
        &self,
        state: &mut EditorState,
        memory: &mut CanvasMemory,
        projection: &Projection,
        pointer: Pointer,
    ) -> EditorOutcome {
        if let Some(outcome) = self.minimap_input(state, memory, projection, pointer) {
            return outcome;
        }
        let groups = self.groups(projection);
        if let Some(outcome) = self.group_input(state, projection, &groups, pointer) {
            return outcome;
        }
        let context = self.context(projection);
        state.handle_pointer(&context, pointer.to_model(projection))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use easylabs_graph_model::{ScreenVec, ViewTransform};
    use egui::Vec2;

    fn projection(flow: FlowDirection) -> Projection {
        let view = ViewTransform {
            pan: ScreenVec::new(0.0, 0.0),
            zoom: 1.0,
        };
        Projection::new(
            flow,
            Rect::from_min_size(Pos2::ZERO, Vec2::splat(100.0)),
            view,
        )
    }

    #[test]
    fn a_missing_node_is_named_in_the_direction_on_screen() {
        let said = Msg::new("graph.focus.no_node.left");
        let top_down = screen_direction(said.clone(), &projection(FlowDirection::TopToBottom));
        assert_eq!(top_down.key, "graph.focus.no_node.up");
        let across = screen_direction(said, &projection(FlowDirection::LeftToRight));
        assert_eq!(across.key, "graph.focus.no_node.left");
    }

    #[test]
    fn only_the_last_of_consecutive_moves_is_kept() {
        let modifiers = Modifiers::default();
        let moved = |x: f32| {
            Input::Pointer(Pointer::Move {
                at: Pos2::new(x, 0.0),
                modifiers,
            })
        };
        let kept = coalesce(vec![moved(1.0), moved(2.0), Input::FocusGained, moved(3.0)]);
        assert_eq!(kept, vec![moved(2.0), Input::FocusGained, moved(3.0)]);
    }
}
