//! Deleting the chosen run: the button above the list of runs, and why it is off if it is. What
//! follows from it is looked up, asked and done by the window
//! ([`ShellRequest::RemoveRuns`](crate::ShellRequest::RemoveRuns)).

use super::chart::explained_button;
use super::source::RunPhase;
use super::state::{StartWhat, TrainState};
use crate::{AreaContext, ShellRequest};
use easylabs_egui_kit::{ActionButton, Icon};
use easylabs_workbench::LeftThere;
use egui::Ui;

impl TrainState {
    /// Why the chosen run stays, as far as the area knows: the key of the reason; none if it can
    /// go. The core looks at its files itself before anything is deleted.
    pub(super) fn keeps_chosen(&self) -> Option<&'static str> {
        let Some(run) = self.chosen_run() else {
            return Some("remove_runs.blocked.choose_run");
        };
        let goes_on = match self.starting.as_ref().map(|starting| &starting.what) {
            Some(StartWhat::Resume(wanted) | StartWhat::Reconnect(wanted)) => wanted == run,
            Some(StartWhat::New { .. }) | None => false,
        };
        if goes_on || self.job.as_ref().is_some_and(|job| job.run == *run) {
            return Some("remove_runs.blocked.running_here");
        }
        if self.parts.export.is_exporting(run) {
            return Some("remove_runs.blocked.exporting");
        }
        let mut listed = self.listed().unwrap_or_default().iter();
        let Some(entry) = listed.find(|entry| entry.run == *run) else {
            let unread = self.runs_unread();
            return Some(unread.unwrap_or("remove_runs.blocked.choose_run"));
        };
        if entry.phase == RunPhase::Running {
            return Some("remove_runs.blocked.running");
        }
        let left = entry.place.as_ref().map(|place| place.left);
        (left == Some(LeftThere::Run)).then_some("remove_runs.blocked.elsewhere")
    }

    /// Why the chosen run cannot be deleted now, as the key of the reason; none if it can.
    fn removal_blocked(&self, ctx: &AreaContext<'_>) -> Option<&'static str> {
        let project = ctx.state.project.as_ref()?;
        if project.info.profile.profile().is_none() {
            return Some("remove_runs.blocked.read_only");
        }
        self.keeps_chosen()
    }

    /// The button that deletes the chosen run, after a question. It never stands out, and what
    /// goes on with a run stands elsewhere: at the end of its line in the list.
    pub(super) fn removal_button(&self, ui: &mut Ui, ctx: &mut AreaContext<'_>) {
        if self.listed().is_none_or(|runs| runs.is_empty()) {
            return;
        }
        let reason = self.removal_blocked(ctx);
        let label = ctx.texts.text("action_title.remove_run");
        let hint = ctx.texts.text(reason.unwrap_or("remove_runs.hint"));
        let button = ActionButton::new(&label).icon(Icon::Delete).quiet();
        if explained_button(ui, reason.is_none(), button, &label, &hint) {
            self.ask_to_remove(ctx);
        }
    }

    /// Asks the window to delete the chosen run, or says why that is not possible now.
    pub(super) fn ask_to_remove(&self, ctx: &mut AreaContext<'_>) {
        if let Some(reason) = self.removal_blocked(ctx) {
            ctx.request(ShellRequest::Announce(ctx.texts.text(reason)));
        } else if let Some(run) = self.chosen_run() {
            let run = self.names.named(run, ctx.texts);
            ctx.request(ShellRequest::RemoveRuns(vec![run]));
        }
    }
}
