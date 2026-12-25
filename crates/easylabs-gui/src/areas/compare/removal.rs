//! Deleting the chosen runs: when the entry in the menu above the table may be used, and what the
//! area forgets once runs are gone. What follows from it is looked up, asked and done by the
//! window ([`ShellRequest::RemoveRuns`](crate::ShellRequest::RemoveRuns)).

use super::{CompareArea, List};
use crate::{AreaContext, ShellRequest};
use easylabs_workbench::{ActionFacts, Area, LeftThere, RunId, RunRow, RunState};

impl CompareArea {
    /// Why the chosen runs stay, as far as the table knows: the key of the reason; none if they can
    /// go. The core looks at their files itself before anything is deleted.
    fn keeps_chosen(&self) -> Option<&'static str> {
        if self.chosen.is_empty() {
            return Some("remove_runs.blocked.tick");
        }
        let any = |is_so: fn(&RunRow) -> bool| {
            let mut rows = self.table.rows().iter();
            rows.any(|row| self.chosen.contains(&row.run) && is_so(row))
        };
        if any(|row| row.state == RunState::Running) {
            return Some("remove_runs.blocked.one_running");
        }
        let may_compute = any(|row| {
            let mut place = row.place.iter();
            place.any(|place| place.left == LeftThere::Run)
        });
        may_compute.then_some("remove_runs.blocked.one_elsewhere")
    }

    /// Why the chosen runs cannot be deleted now, as the key of the reason; none if they can.
    pub(super) fn removal_blocked(&self, ctx: &AreaContext<'_>) -> Option<&'static str> {
        let project = ctx.state.project.as_ref()?;
        if project.info.profile.profile().is_none() {
            return Some("remove_runs.blocked.read_only");
        }
        self.keeps_chosen()
    }

    /// Says how many runs can be deleted now: all that are chosen, or none.
    pub(super) fn removal_facts(&self, facts: &mut ActionFacts) {
        let blocked = self.keeps_chosen().is_some();
        facts.removable_runs = Some(if blocked { 0 } else { self.chosen.len() });
    }

    /// Asks the window to delete the chosen runs, or says why that is not possible now.
    pub(super) fn ask_to_remove(&mut self, ctx: &mut AreaContext<'_>) {
        if let Some(reason) = self.removal_blocked(ctx) {
            ctx.request(ShellRequest::Announce(ctx.texts.text(reason)));
            return;
        }
        // The choice is the person's from now on: no other runs take the place of these.
        self.own_choice = true;
        let named = |run: &RunId| self.names.named(run, ctx.texts);
        let runs = self.chosen.iter().map(named).collect();
        ctx.request(ShellRequest::RemoveRuns(runs));
    }

    /// Forgets the runs `gone`, which were deleted. With none, none of those asked for could go,
    /// and what the table says of them may be old.
    pub(super) fn forget_runs(&mut self, gone: &[RunId], ctx: &mut AreaContext<'_>) {
        if !gone.is_empty() {
            self.table.remove(gone);
            self.table_list += 1;
            self.evaluate_only.take_if(|run| gone.contains(run));
            self.cache.retain(|run, _| !gone.contains(run));
            if let Some(task) = self.loading.take() {
                task.cancel();
            }
            let before = self.chosen.len();
            self.chosen.retain(|run| !gone.contains(run));
            if self.chosen.len() < before {
                // What stopped for the choice before starts again, as with every other change.
                self.load_stopped = None;
                self.prepare_stopped = None;
            }
        }
        self.with_parts(|parts, area| {
            for part in parts.all_mut() {
                part.runs_removed(gone, area, ctx);
            }
        });
        // A list that is being read may still have them.
        let is_read = self.again.is_some() || matches!(self.list, List::Loading(_));
        let is_old = gone.is_empty() && ctx.state.area == Area::Compare;
        if is_read || is_old {
            self.refresh(ctx, false);
        }
    }
}
