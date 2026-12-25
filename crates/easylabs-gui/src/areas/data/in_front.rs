//! What is seen in a narrow window, where the list of the datasets and the details are tabs: what
//! a step in one of them leads to in the other comes to the front, and the keyboard goes along.

use super::DataArea;
use crate::{AreaContext, ShellRequest};
use easylabs_egui_kit::focus;
use easylabs_workbench::PaneKind;
use egui::{Id, Ui};

/// How often the details look whether the keyboard is free. A control that is gone keeps it until
/// the end of the first pass without it, so it is free in the second one.
const LOOKS: u8 = 2;

/// The id of the title of the details: where they cover the list, the keyboard goes on there.
pub(super) fn title_id() -> Id {
    Id::unique("easylabs.data.title")
}

/// Brings the details to the front.
pub(super) fn details(ctx: &mut AreaContext<'_>) {
    ctx.request(ShellRequest::ShowPane(PaneKind::DatasetDetail));
}

/// Brings the list to the front, with the file or folder on its way into the project and what went
/// wrong.
pub(super) fn list(ctx: &mut AreaContext<'_>) {
    ctx.request(ShellRequest::ShowPane(PaneKind::DatasetList));
}

/// What the area remembers of its two panes.
#[derive(Debug, Default)]
pub(super) struct Panes {
    /// The pass in which the list was drawn last.
    list_drawn: u64,
    /// How often the details still look whether the keyboard is free.
    looks: u8,
    /// The dataset whose details were drawn last.
    details_of: Option<String>,
}

impl Panes {
    /// The list is drawn in this pass.
    pub(super) fn list_is_drawn(&mut self, ui: &Ui) {
        self.list_drawn = ui.ctx().cumulative_pass_nr();
    }

    /// The control that has the keyboard goes away, or is off for a while: the keyboard goes on at
    /// the dataset.
    pub(super) fn keyboard_goes_on(&mut self) {
        self.looks = LOOKS;
    }

    /// The person went to another area: the keyboard stays where they are.
    pub(super) fn keyboard_stays(&mut self) {
        self.looks = 0;
    }

    /// Whether the details of the dataset `name` start at their top in this pass, because those of
    /// another one were drawn before.
    pub(super) fn starts_at_top(&mut self, name: &str) -> bool {
        let other = self.details_of.as_deref() != Some(name);
        if other {
            self.details_of = Some(name.to_owned());
        }
        other
    }
}

impl DataArea {
    /// The person chose a dataset in the list: its details come to the front, and whoever chose it
    /// with a key goes on there.
    pub(super) fn show_details(&mut self, ui: &Ui, ctx: &mut AreaContext<'_>) {
        details(ctx);
        if ui.memory(|memory| memory.focused().is_some()) {
            self.panes.keyboard_goes_on();
        }
    }

    /// Lets the keyboard go on at the dataset once the control that had it is gone: at its row in
    /// the list, or at the title of the details where they cover the list. A dataset of media has
    /// no such row, so there it is always the title. Comes before the details are drawn.
    pub(super) fn follow_keyboard(&mut self, ui: &Ui) {
        if self.panes.looks > 0 {
            self.panes.looks -= 1;
            // After a click everybody sees where they are; nothing has to jump there.
            let is_free = ui.memory(|memory| memory.focused().is_none());
            if is_free && focus::by_keyboard(ui.ctx()) {
                self.panes.looks = 0;
                self.focus_selected = true;
            }
            ui.ctx().request_repaint();
        }
        if !self.focus_selected {
            return;
        }
        let since = ui
            .ctx()
            .cumulative_pass_nr()
            .saturating_sub(self.panes.list_drawn);
        if since > 1 || self.selected.is_none() {
            self.focus_selected = false;
            ui.memory_mut(|memory| memory.request_focus(title_id()));
        } else {
            // The list takes it, or is seen to be covered in the next pass.
            ui.ctx().request_repaint();
        }
    }
}
