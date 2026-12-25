//! Where the canvas steps in before the model: it draws things the model does not know.
//!
//! The overview map takes clicks and drags on it. A collapsed group of nodes answers as
//! one box, the title band of an open group as the group. Everything else goes to the model
//! unchanged: its geometry knows the boxes and which wires end at them.

use crate::Projection;
use crate::dispatch::{CanvasMemory, Dispatch};
use crate::groups::GroupLayout;
use crate::input_map::Pointer;
use easylabs_graph_model::{
    CanvasRequest, EditLabel, EditorOutcome, EditorState, Entry, Focus, Gesture, GraphDoc,
    HitTarget, PointerButton,
};
use easylabs_ir::NodeId;
use egui::{Pos2, Vec2};

impl Dispatch<'_> {
    /// A click or a drag on the overview map moves the view there.
    pub(crate) fn minimap_input(
        &self,
        state: &mut EditorState,
        memory: &mut CanvasMemory,
        projection: &Projection,
        pointer: Pointer,
    ) -> Option<EditorOutcome> {
        if let Some(map) = memory.minimap_drag {
            match pointer {
                Pointer::Move { at, .. } => map.center_view(state, self.rect, at),
                Pointer::Release { at, .. } => {
                    map.center_view(state, self.rect, at);
                    memory.minimap_drag = None;
                }
                _ => {}
            }
            return Some(EditorOutcome::default());
        }
        let map = self.minimap(projection)?;
        match pointer {
            Pointer::Press {
                at,
                button: PointerButton::Primary,
                modifiers,
            } if !modifiers.space && state.gesture == Gesture::Idle && map.rect.contains(at) => {
                map.center_view(state, self.rect, at);
                memory.minimap_drag = Some(map);
                Some(EditorOutcome::default())
            }
            Pointer::Press { at, .. } | Pointer::DoubleClick { at, .. }
                if state.gesture == Gesture::Idle && map.rect.contains(at) =>
            {
                Some(EditorOutcome::default())
            }
            _ => None,
        }
    }

    /// A collapsed group answers as one: a press selects all its nodes and drags them, a
    /// double click expands it, a wire dropped on it is dropped on nothing. The title band
    /// of an open group does the same for the group, and a double click on it collapses it.
    pub(crate) fn group_input(
        &self,
        state: &mut EditorState,
        projection: &Projection,
        groups: &GroupLayout,
        pointer: Pointer,
    ) -> Option<EditorOutcome> {
        let held = |at: Pos2| {
            let boxed = groups.box_at(at).map(|found| (found.index, &found.members));
            boxed.or_else(|| {
                groups
                    .band_at(at)
                    .map(|found| (found.index, &found.members))
            })
        };
        match pointer {
            Pointer::Press {
                at,
                button,
                modifiers,
            } if button != PointerButton::Middle
                && !modifiers.space
                && state.gesture == Gesture::Idle =>
            {
                let (_, members) = held(at)?;
                let members: Vec<NodeId> = members.clone();
                let first = members.first()?.clone();
                let point = projection.to_canvas(at);
                state.connect = None;
                state.focus = Focus::Node(first.clone());
                let all = members
                    .iter()
                    .all(|member| state.selection.contains(member));
                if button == PointerButton::Secondary {
                    if !all {
                        state.selection.set(members);
                    }
                    let target = HitTarget::NodeBody(first);
                    let request = CanvasRequest::ContextMenu { at: point, target };
                    return Some(EditorOutcome {
                        request: Some(request),
                        ..EditorOutcome::default()
                    });
                }
                if modifiers.ctrl {
                    for member in &members {
                        state.selection.toggle(member);
                    }
                    return Some(EditorOutcome::default());
                }
                if !all {
                    if modifiers.shift {
                        members.into_iter().for_each(|member| {
                            state.selection.insert(member);
                        });
                    } else {
                        state.selection.set(members);
                    }
                }
                let dragged: Vec<NodeId> = state.selection.iter().cloned().collect();
                state.drag_nodes(self.doc, dragged, point);
                Some(EditorOutcome::default())
            }
            Pointer::DoubleClick {
                at,
                button: PointerButton::Primary,
            } => {
                let (index, _) = held(at)?;
                let group = self.doc.groups().get(index)?;
                Some(collapse(self.doc, &group.id, !group.collapsed))
            }
            Pointer::Release { at, .. }
                if matches!(state.gesture, Gesture::WireDrag { .. })
                    && groups.box_at(at).is_some() =>
            {
                // Far beyond every node: the model finds nothing to connect to there.
                let nowhere = at + Vec2::splat(f32::from(u16::MAX) * 16.0);
                let context = self.context(projection);
                let release = pointer.moved_to(nowhere).to_model(projection);
                Some(state.handle_pointer(&context, release))
            }
            _ => None,
        }
    }

    /// What the pointer at `at` is over; nothing over the box of a collapsed group or the title
    /// band of an open one.
    pub(crate) fn target_at(
        &self,
        state: &EditorState,
        projection: &Projection,
        groups: &GroupLayout,
        at: Pos2,
    ) -> Option<HitTarget> {
        if groups.box_at(at).is_some() || groups.band_at(at).is_some() {
            return None;
        }
        let tolerance = state.view.length_to_canvas(self.config.wire_hit_tolerance);
        Some(self.cache.hit_test(projection.to_canvas(at), tolerance))
    }
}

/// The edit that collapses (or expands) the group `id`, with what is said about it.
pub(crate) fn collapse(doc: &GraphDoc, id: &str, collapsed: bool) -> EditorOutcome {
    let Ok(Some(edit)) = doc.plan_collapse(id, collapsed) else {
        return EditorOutcome::default();
    };
    let title = doc
        .group(id)
        .map(|group| group.title.clone())
        .unwrap_or_default();
    let key = if collapsed {
        "graph_view.group.collapsed_now"
    } else {
        "graph_view.group.expanded_now"
    };
    EditorOutcome {
        edit: Some(Entry {
            edit,
            label: EditLabel::CollapseGroup { collapsed },
            merge: None,
        }),
        announce: vec![
            easylabs_graph_model::Msg::new(key)
                .with("title", easylabs_graph_model::Arg::Text(title)),
        ],
        request: None,
    }
}
