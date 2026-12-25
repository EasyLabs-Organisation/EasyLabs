//! Where "Undo" and "Redo" go: to the document in front.
//!
//! A text field with the keyboard focus undoes its own typing (egui does that). Otherwise
//! the window the user worked in last, if it is open: the settings or "Try it". Otherwise
//! the area shown.

use easylabs_workbench::Area;

/// A window over the areas that can be in front.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrontWindow {
    /// The settings.
    Settings,
    /// "Try it".
    TryOut,
}

/// The document "Undo" goes to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UndoRoute {
    /// The text field with the focus; the window leaves the key to it.
    TextField,
    /// The settings.
    Settings,
    /// "Try it".
    TryOut,
    /// The area shown.
    Area(Area),
}

/// What decides where "Undo" goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UndoFacts {
    /// A text field has the keyboard focus.
    pub text_field_focused: bool,
    /// The window the user worked in last, if it is still open.
    pub front: Option<FrontWindow>,
    /// The area shown.
    pub area: Area,
}

/// Where "Undo" goes with `facts`.
pub fn route(facts: UndoFacts) -> UndoRoute {
    if facts.text_field_focused {
        return UndoRoute::TextField;
    }
    match facts.front {
        Some(FrontWindow::Settings) => UndoRoute::Settings,
        Some(FrontWindow::TryOut) => UndoRoute::TryOut,
        None => UndoRoute::Area(facts.area),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_text_field_first_then_the_window_in_front_then_the_area() {
        let mut facts = UndoFacts {
            text_field_focused: true,
            front: Some(FrontWindow::Settings),
            area: Area::Design,
        };
        assert_eq!(route(facts), UndoRoute::TextField);
        facts.text_field_focused = false;
        assert_eq!(route(facts), UndoRoute::Settings);
        facts.front = Some(FrontWindow::TryOut);
        assert_eq!(route(facts), UndoRoute::TryOut);
        facts.front = None;
        assert_eq!(route(facts), UndoRoute::Area(Area::Design));
    }
}
