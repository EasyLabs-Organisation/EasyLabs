//! Input to the editor as data: commands from keys and events from the pointer.
//!
//! The drawing layer maps keys to [`EditorCommand`]s (the defaults are kept as data in the
//! action registry) and pointer input to [`PointerEvent`]s in window coordinates.

use crate::{ScreenPoint, ScreenVec};

/// A direction of the arrow keys.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Direction {
    /// Left.
    Left,
    /// Right.
    Right,
    /// Up.
    Up,
    /// Down.
    Down,
}

impl Direction {
    /// The unit vector of the direction in canvas and window space (y grows downwards).
    pub fn unit(self) -> (f32, f32) {
        match self {
            Self::Left => (-1.0, 0.0),
            Self::Right => (1.0, 0.0),
            Self::Up => (0.0, -1.0),
            Self::Down => (0.0, 1.0),
        }
    }

    /// Whether this direction walks forward through a list: down or right.
    pub fn is_forward(self) -> bool {
        matches!(self, Self::Right | Self::Down)
    }

    /// A short name, used in keys of texts.
    pub fn name(self) -> &'static str {
        match self {
            Self::Left => "left",
            Self::Right => "right",
            Self::Up => "up",
            Self::Down => "down",
        }
    }
}

/// What a key asks of the editor. The default keys are in brackets.
#[derive(Debug, Clone, PartialEq)]
pub enum EditorCommand {
    /// (Arrows) Focus the next node in this direction; in the ports of a node the next or
    /// previous port; while connecting the next or previous candidate.
    Move(Direction),
    /// (Enter) On a node: go into its ports; on an output: start connecting; while
    /// connecting: connect to the candidate.
    Activate,
    /// (Esc) One level back: cancels connecting, a drag or a frame; leaves the ports;
    /// clears the selection.
    Back,
    /// (Space) Selects or deselects the node in focus.
    ToggleSelection,
    /// (Ctrl+A) Selects every node.
    SelectAll,
    /// (Delete, Backspace) Deletes the selection, or the wire, wired input or model output
    /// in focus.
    Delete,
    /// (Ctrl+arrow, with Shift `large`) Moves the selection by one grid step, or four.
    Nudge {
        /// Where to.
        direction: Direction,
        /// Four steps instead of one.
        large: bool,
    },
    /// (Alt+arrow) Moves the view to show more in this direction.
    PanView(Direction),
    /// (Ctrl+D) Duplicates the selection.
    Duplicate,
    /// (Ctrl+C) Copies the selection as a graph fragment to the clipboard.
    Copy,
    /// (Ctrl+X) Copies the selection to the clipboard and removes it, as one step.
    Cut,
    /// (Ctrl+V) Pastes the text of the clipboard.
    Paste(String),
    /// (F2) Renames the node in focus.
    Rename,
    /// (A, Ctrl+Shift+A) Opens the block search to add a node at the focus.
    AddNode,
    /// (F8) Goes to the next problem.
    NextProblem,
    /// (Shift+F8) Goes to the previous problem.
    PreviousProblem,
    /// (Ctrl+I) Opens the inspector of the node in focus.
    Inspect,
    /// (Ctrl+`=`) Zooms in about the middle.
    ZoomIn,
    /// (Ctrl+`-`) Zooms out about the middle.
    ZoomOut,
    /// (Ctrl+0) Zoom 100 %.
    ZoomReset,
    /// (Home) Fits the view to the content.
    FitView,
}

/// The keys held during a pointer event.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Modifiers {
    /// Ctrl (Cmd on macOS).
    pub ctrl: bool,
    /// Shift.
    pub shift: bool,
    /// Alt.
    pub alt: bool,
    /// The space bar: dragging with it held pans the view.
    pub space: bool,
}

/// A button of the pointer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PointerButton {
    /// The left button, or a touch.
    Primary,
    /// The right button.
    Secondary,
    /// The middle button or wheel.
    Middle,
}

/// What the pointer did, in window coordinates.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PointerEvent {
    /// A button went down.
    Press {
        /// Where.
        at: ScreenPoint,
        /// Which button.
        button: PointerButton,
        /// The keys held.
        modifiers: Modifiers,
    },
    /// The pointer moved, with or without a button held.
    Move {
        /// Where to.
        at: ScreenPoint,
        /// The keys held.
        modifiers: Modifiers,
    },
    /// A button went up.
    Release {
        /// Where.
        at: ScreenPoint,
        /// Which button.
        button: PointerButton,
        /// The keys held.
        modifiers: Modifiers,
    },
    /// The wheel or two fingers scrolled; `delta` in pixels, positive y when the content
    /// should move down.
    Scroll {
        /// Where the pointer is.
        at: ScreenPoint,
        /// How far.
        delta: ScreenVec,
        /// The keys held.
        modifiers: Modifiers,
    },
    /// A pinch zoomed by `factor` about `at`.
    Zoom {
        /// The centre of the gesture.
        at: ScreenPoint,
        /// The factor, larger than 1 to zoom in.
        factor: f32,
    },
    /// A double click.
    DoubleClick {
        /// Where.
        at: ScreenPoint,
        /// Which button.
        button: PointerButton,
    },
}
