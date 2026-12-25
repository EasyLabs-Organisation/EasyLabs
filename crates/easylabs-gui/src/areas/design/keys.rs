//! The keys of the canvas, as the settings bind them.
//!
//! The canvas has a key table of its own. The window lets the person change every key of
//! an action in the settings, so the area reads the keys meant for the canvas first: a key
//! bound to an action of the canvas becomes that command, and a key of the canvas's own
//! table that the settings bind to nothing (or to something else) is taken away, so that
//! only the settings decide what a key does.

use crate::shell::keys::chord;
use easylabs_graph_model::{Direction, EditorCommand};
use easylabs_workbench::{
    ActionId, ActionRegistry, Direction as WbDirection, KeyChord, Keymap, ShortcutScope,
    ShortcutSettings,
};
use egui::Event;
use std::collections::BTreeSet;

/// The direction of the editor for a direction of the actions.
fn direction(direction: WbDirection) -> Direction {
    match direction {
        WbDirection::Left => Direction::Left,
        WbDirection::Right => Direction::Right,
        WbDirection::Up => Direction::Up,
        WbDirection::Down => Direction::Down,
    }
}

/// The command of the canvas an action stands for, if it is one. Paste is not one: the
/// text comes with the paste event of the system, which the canvas reads itself.
pub fn canvas_command(action: ActionId) -> Option<EditorCommand> {
    Some(match action {
        ActionId::AddNode => EditorCommand::AddNode,
        ActionId::DeleteSelection => EditorCommand::Delete,
        ActionId::DuplicateSelection => EditorCommand::Duplicate,
        ActionId::CopySelection => EditorCommand::Copy,
        ActionId::SelectAll => EditorCommand::SelectAll,
        ActionId::ToggleSelection => EditorCommand::ToggleSelection,
        ActionId::FocusMove(to) => EditorCommand::Move(direction(to)),
        ActionId::Activate => EditorCommand::Activate,
        ActionId::Back => EditorCommand::Back,
        ActionId::MoveSelection { direction: to, far } => EditorCommand::Nudge {
            direction: direction(to),
            large: far,
        },
        ActionId::PanView(to) => EditorCommand::PanView(direction(to)),
        ActionId::RenameNode => EditorCommand::Rename,
        ActionId::OpenInspector => EditorCommand::Inspect,
        ActionId::ZoomIn => EditorCommand::ZoomIn,
        ActionId::ZoomOut => EditorCommand::ZoomOut,
        ActionId::ZoomReset => EditorCommand::ZoomReset,
        ActionId::FitView => EditorCommand::FitView,
        ActionId::NextProblem => EditorCommand::NextProblem,
        ActionId::PreviousProblem => EditorCommand::PreviousProblem,
        _ => return None,
    })
}

/// The key bindings of the canvas: those of the settings, and the standard keys the canvas
/// reads by itself.
pub struct CanvasKeys {
    registry: Option<ActionRegistry>,
    settings: ShortcutSettings,
    keymap: Option<Keymap>,
    /// The standard keys of every action of the canvas.
    standard: BTreeSet<String>,
}

impl Default for CanvasKeys {
    fn default() -> Self {
        let registry = ActionRegistry::standard().ok();
        let standard = registry
            .iter()
            .flat_map(|registry| registry.specs().iter())
            .filter(|spec| spec.scope == ShortcutScope::Canvas)
            .flat_map(|spec| spec.shortcuts.iter().map(KeyChord::to_string))
            .collect();
        let settings = ShortcutSettings::default();
        let keymap = registry.as_ref().map(|registry| registry.keymap(&settings));
        Self {
            registry,
            settings,
            keymap,
            standard,
        }
    }
}

impl CanvasKeys {
    /// Follows changed key bindings.
    pub fn follow(&mut self, settings: &ShortcutSettings) {
        if &self.settings != settings {
            self.settings = settings.clone();
            self.keymap = self
                .registry
                .as_ref()
                .map(|registry| registry.keymap(settings));
        }
    }

    /// The keys of a canvas action as the settings bind them, for hints.
    pub fn shortcuts(&self, action: ActionId) -> &[KeyChord] {
        self.keymap
            .as_ref()
            .map_or(&[], |keymap| keymap.shortcuts(action))
    }

    /// Takes the keys of `action` out of the input, for an action of the canvas that is no
    /// command of the editor; `true` if one was pressed this frame. Call it before
    /// [`take`](Self::take), and only while the canvas has the keyboard focus.
    pub fn took(&self, ctx: &egui::Context, action: ActionId) -> bool {
        let Some(keymap) = &self.keymap else {
            return false;
        };
        ctx.input_mut(|input| {
            let mut found = false;
            input.events.retain(|event| {
                let Event::Key {
                    key,
                    modifiers,
                    pressed,
                    ..
                } = event
                else {
                    return true;
                };
                let bound = chord(*key, *modifiers)
                    .and_then(|chord| keymap.by_shortcut(&chord, ShortcutScope::Canvas));
                if bound != Some(action) {
                    return true;
                }
                found |= *pressed;
                false
            });
            found
        })
    }

    /// Takes the keys pressed this frame for the canvas out of the input and gives the
    /// commands they stand for. Call it only while the canvas has the keyboard focus.
    pub fn take(&self, ctx: &egui::Context) -> Vec<EditorCommand> {
        let Some(keymap) = &self.keymap else {
            return Vec::new();
        };
        ctx.input_mut(|input| {
            let mut commands = Vec::new();
            input.events.retain(|event| {
                let Event::Key { key, modifiers, .. } = event else {
                    return true;
                };
                let Some(chord) = chord(*key, *modifiers) else {
                    return true;
                };
                let bound = keymap
                    .by_shortcut(&chord, ShortcutScope::Canvas)
                    .and_then(canvas_command);
                if let Some(command) = bound {
                    if matches!(event, Event::Key { pressed: true, .. }) {
                        commands.push(command);
                    }
                    return false;
                }
                // A standard key of the canvas that the settings gave away.
                !self.standard.contains(&chord.to_string())
            });
            commands
        })
    }
}
