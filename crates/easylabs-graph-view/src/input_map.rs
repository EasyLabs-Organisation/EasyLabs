//! egui's input as input of the editor: keys as [`EditorCommand`]s by the key table, pointer
//! events in window coordinates.
//!
//! Only translation happens here. Which events belong to the canvas, and what the model
//! does with them, is decided by the canvas and the model.

use crate::Projection;
use crate::a11y_tree::Chosen;
use easylabs_graph_model::{
    Direction, EditorCommand, Modifiers as ModelModifiers, PointerButton, PointerEvent,
};
use easylabs_ir::NodeId;
use egui::{Event, Key, Modifiers, MouseWheelUnit, Pos2, Rect, Vec2};

/// The modifier keys a line of the key table asks for; others must not be held.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Chord {
    command: bool,
    shift: bool,
    alt: bool,
}

const PLAIN: Chord = Chord {
    command: false,
    shift: false,
    alt: false,
};
const COMMAND: Chord = Chord {
    command: true,
    ..PLAIN
};
const SHIFT: Chord = Chord {
    shift: true,
    ..PLAIN
};
const ALT: Chord = Chord { alt: true, ..PLAIN };
const COMMAND_SHIFT: Chord = Chord {
    command: true,
    shift: true,
    alt: false,
};

/// The keys of the graph editor without the arrows (see [`arrow_command`]). Ctrl+C and Ctrl+V
/// arrive as egui's copy and paste events, not as keys.
const KEY_TABLE: [(Key, Chord, EditorCommand); 19] = [
    (Key::Enter, PLAIN, EditorCommand::Activate),
    (Key::Escape, PLAIN, EditorCommand::Back),
    (Key::Space, PLAIN, EditorCommand::ToggleSelection),
    (Key::A, COMMAND, EditorCommand::SelectAll),
    (Key::Delete, PLAIN, EditorCommand::Delete),
    (Key::Backspace, PLAIN, EditorCommand::Delete),
    (Key::D, COMMAND, EditorCommand::Duplicate),
    (Key::F2, PLAIN, EditorCommand::Rename),
    (Key::A, PLAIN, EditorCommand::AddNode),
    (Key::A, COMMAND_SHIFT, EditorCommand::AddNode),
    (Key::F8, PLAIN, EditorCommand::NextProblem),
    (Key::F8, SHIFT, EditorCommand::PreviousProblem),
    (Key::I, COMMAND, EditorCommand::Inspect),
    (Key::Equals, COMMAND, EditorCommand::ZoomIn),
    (Key::Plus, COMMAND, EditorCommand::ZoomIn),
    (Key::Plus, COMMAND_SHIFT, EditorCommand::ZoomIn),
    (Key::Minus, COMMAND, EditorCommand::ZoomOut),
    (Key::Num0, COMMAND, EditorCommand::ZoomReset),
    (Key::Home, PLAIN, EditorCommand::FitView),
];

fn chord_of(modifiers: Modifiers) -> Chord {
    Chord {
        command: modifiers.command,
        shift: modifiers.shift,
        alt: modifiers.alt,
    }
}

/// The arrow keys: alone they move the focus, with Ctrl they move the selection (four
/// steps with Shift), with Alt the view.
fn arrow_command(direction: Direction, chord: Chord) -> Option<EditorCommand> {
    match chord {
        PLAIN => Some(EditorCommand::Move(direction)),
        COMMAND => Some(EditorCommand::Nudge {
            direction,
            large: false,
        }),
        COMMAND_SHIFT => Some(EditorCommand::Nudge {
            direction,
            large: true,
        }),
        ALT => Some(EditorCommand::PanView(direction)),
        _ => None,
    }
}

/// The command of a pressed key, in screen directions.
pub(crate) fn command_for(key: Key, modifiers: Modifiers) -> Option<EditorCommand> {
    let chord = chord_of(modifiers);
    let direction = match key {
        Key::ArrowLeft => Some(Direction::Left),
        Key::ArrowRight => Some(Direction::Right),
        Key::ArrowUp => Some(Direction::Up),
        Key::ArrowDown => Some(Direction::Down),
        _ => None,
    };
    if let Some(direction) = direction {
        return arrow_command(direction, chord);
    }
    KEY_TABLE
        .iter()
        .find(|(bound, wanted, _)| *bound == key && *wanted == chord)
        .map(|(_, _, command)| command.clone())
}

/// A command in screen directions as the model's command under `projection`.
pub(crate) fn command_to_model(command: EditorCommand, projection: &Projection) -> EditorCommand {
    match command {
        EditorCommand::Move(direction) => EditorCommand::Move(projection.direction(direction)),
        EditorCommand::Nudge { direction, large } => EditorCommand::Nudge {
            direction: projection.direction(direction),
            large,
        },
        EditorCommand::PanView(direction) => {
            EditorCommand::PanView(projection.direction(direction))
        }
        other => other,
    }
}

/// A pointer event in window coordinates, as drawn: before the flow direction applies.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Pointer {
    /// A button went down.
    Press {
        at: Pos2,
        button: PointerButton,
        modifiers: ModelModifiers,
    },
    /// The pointer moved.
    Move { at: Pos2, modifiers: ModelModifiers },
    /// A button went up.
    Release {
        at: Pos2,
        button: PointerButton,
        modifiers: ModelModifiers,
    },
    /// The wheel turned; `delta` in logical pixels.
    Scroll {
        at: Pos2,
        delta: Vec2,
        modifiers: ModelModifiers,
    },
    /// A pinch.
    Zoom { at: Pos2, factor: f32 },
    /// A double click.
    DoubleClick { at: Pos2, button: PointerButton },
}

impl Pointer {
    /// Where the event happened.
    pub(crate) fn at(&self) -> Pos2 {
        match *self {
            Self::Press { at, .. }
            | Self::Move { at, .. }
            | Self::Release { at, .. }
            | Self::Scroll { at, .. }
            | Self::Zoom { at, .. }
            | Self::DoubleClick { at, .. } => at,
        }
    }

    /// The same event at another place.
    pub(crate) fn moved_to(self, to: Pos2) -> Self {
        match self {
            Self::Press {
                button, modifiers, ..
            } => Self::Press {
                at: to,
                button,
                modifiers,
            },
            Self::Move { modifiers, .. } => Self::Move { at: to, modifiers },
            Self::Release {
                button, modifiers, ..
            } => Self::Release {
                at: to,
                button,
                modifiers,
            },
            Self::Scroll {
                delta, modifiers, ..
            } => Self::Scroll {
                at: to,
                delta,
                modifiers,
            },
            Self::Zoom { factor, .. } => Self::Zoom { at: to, factor },
            Self::DoubleClick { button, .. } => Self::DoubleClick { at: to, button },
        }
    }

    /// The event as the model takes it.
    pub(crate) fn to_model(self, projection: &Projection) -> PointerEvent {
        let at = projection.model_of(self.at());
        match self {
            Self::Press {
                button, modifiers, ..
            } => PointerEvent::Press {
                at,
                button,
                modifiers,
            },
            Self::Move { modifiers, .. } => PointerEvent::Move { at, modifiers },
            Self::Release {
                button, modifiers, ..
            } => PointerEvent::Release {
                at,
                button,
                modifiers,
            },
            Self::Scroll {
                delta, modifiers, ..
            } => PointerEvent::Scroll {
                at,
                delta: projection.vec_to_model(delta),
                modifiers,
            },
            Self::Zoom { factor, .. } => PointerEvent::Zoom { at, factor },
            Self::DoubleClick { button, .. } => PointerEvent::DoubleClick { at, button },
        }
    }
}

/// A key the canvas answers itself, beyond the commands of the model.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ViewCommand {
    /// (Ctrl+Z) Asks the caller to undo the last step.
    Undo,
    /// (Ctrl+Y, Ctrl+Shift+Z) Asks the caller to redo the step undone last.
    Redo,
    /// (Ctrl+G) Groups the selection, or the node in focus.
    Group,
    /// (Ctrl+Shift+G) Dissolves the group of the focus.
    Ungroup,
    /// (Ctrl+E) Collapses the group of the focus, or expands the collapsed one.
    ToggleCollapse,
    /// (Ctrl+F) Asks the area for the search for nodes.
    Find,
}

/// The keys of [`ViewCommand`]s.
const VIEW_KEYS: [(Key, Chord, ViewCommand); 7] = [
    (Key::Z, COMMAND, ViewCommand::Undo),
    (Key::Y, COMMAND, ViewCommand::Redo),
    (Key::Z, COMMAND_SHIFT, ViewCommand::Redo),
    (Key::G, COMMAND, ViewCommand::Group),
    (Key::G, COMMAND_SHIFT, ViewCommand::Ungroup),
    (Key::E, COMMAND, ViewCommand::ToggleCollapse),
    (Key::F, COMMAND, ViewCommand::Find),
];

/// One input for the canvas, in the order it happened.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Input {
    /// The canvas got the keyboard focus without a click.
    FocusGained,
    /// A key, in screen directions.
    Command(EditorCommand),
    /// A key the canvas answers itself.
    View(ViewCommand),
    /// Go to this node: the focus, the view and the keyboard ([`crate::jump_to_node`]).
    Jump(NodeId),
    /// Assistive technology clicked on an element of the canvas.
    Choose(Chosen),
    /// The pointer.
    Pointer(Pointer),
}

/// The model's button for egui's; the extra buttons have none.
pub(crate) fn model_button(button: egui::PointerButton) -> Option<PointerButton> {
    match button {
        egui::PointerButton::Primary => Some(PointerButton::Primary),
        egui::PointerButton::Secondary => Some(PointerButton::Secondary),
        egui::PointerButton::Middle => Some(PointerButton::Middle),
        egui::PointerButton::Extra1 | egui::PointerButton::Extra2 => None,
    }
}

/// The model's modifier keys for egui's, with the space bar held or not.
pub(crate) fn model_modifiers(modifiers: Modifiers, space: bool) -> ModelModifiers {
    ModelModifiers {
        ctrl: modifiers.command,
        shift: modifiers.shift,
        alt: modifiers.alt,
        space,
    }
}

/// The distance of a turn of the wheel in logical pixels.
pub(crate) fn wheel_delta(unit: MouseWheelUnit, delta: Vec2, line: f32, page: Rect) -> Vec2 {
    match unit {
        MouseWheelUnit::Point => delta,
        MouseWheelUnit::Line => delta * line,
        MouseWheelUnit::Page => Vec2::new(delta.x * page.width(), delta.y * page.height()),
    }
}

/// The input of a key event the canvas takes while it has the focus, if any.
pub(crate) fn key_command(event: &Event) -> Option<Input> {
    match event {
        Event::Key {
            key,
            pressed: true,
            modifiers,
            ..
        } => {
            let chord = chord_of(*modifiers);
            let view = VIEW_KEYS
                .iter()
                .find(|(bound, wanted, _)| bound == key && *wanted == chord)
                .map(|(_, _, command)| Input::View(*command));
            view.or_else(|| command_for(*key, *modifiers).map(Input::Command))
        }
        Event::Copy => Some(Input::Command(EditorCommand::Copy)),
        Event::Cut => Some(Input::Command(EditorCommand::Cut)),
        Event::Paste(text) => Some(Input::Command(EditorCommand::Paste(text.clone()))),
        _ => None,
    }
}
