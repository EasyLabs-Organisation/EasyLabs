//! A place of the recipe that is to be seen: a choice that may be folded away or scrolled out of
//! sight opens, comes into view and gets the keyboard.

use easylabs_workbench::{BlockSlot, RecipeField};
use egui::{Response, Ui};
use std::cell::Cell;

/// A place of the recipe.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Spot {
    /// The choice of the dataset.
    Data,
    /// This field.
    Field(RecipeField),
    /// The field of the learning rate.
    LearningRate,
    /// The choice of what a run starts from.
    Start,
    /// The choice of the kind of training.
    Kind,
    /// The switch that repeats the recipe.
    Seeds,
    /// The choice of the computer.
    Place,
    /// The choice of the block in this slot.
    Block(BlockSlot),
}

impl Spot {
    /// Whether it stands behind the line of the further settings ([`super::more`]).
    pub(super) fn is_further(self) -> bool {
        !matches!(self, Self::Data | Self::Field(RecipeField::Steps))
    }
}

/// The place that is wanted in view, until it is there. It is asked and answered while the pane
/// is drawn, where the state is only read.
#[derive(Debug, Default)]
pub(super) struct WantedSpot(Cell<Option<Spot>>);

impl WantedSpot {
    /// The next frame brings `spot` into view.
    pub(super) fn ask(&self, spot: Spot) {
        self.0.set(Some(spot));
    }

    /// The place that is wanted.
    pub(super) fn spot(&self) -> Option<Spot> {
        self.0.get()
    }

    /// Nothing is wanted any more.
    pub(super) fn forget(&self) {
        self.0.set(None);
    }

    /// `control` stands at `spot`. If that is wanted, it gets the keyboard and the pane scrolls to
    /// it. While a fold around it still opens it is not in view, and the next frame goes on.
    pub(super) fn at(&self, spot: Spot, ui: &Ui, control: &Response) {
        if self.spot() != Some(spot) {
            return;
        }
        control.request_focus();
        control.scroll_to_me(None);
        if ui.is_rect_visible(control.rect) {
            self.forget();
        }
    }
}
