//! Removing runs in [`FakeCore`], and what has to do with them: nothing until a test says so
//! ([`FakeRunRemoval`]).

use super::{FakeCore, state::not_found};
use crate::{
    CoreFailure, CoreMethod, LeftThere, ProjectInfo, RunId, RunRemoval, RunState, RunUse,
    TaskContext,
};

/// What [`FakeCore`] says of runs that are removed, whichever they are. By default nothing has
/// to do with them, their files hold nothing, and all of them go.
///
/// - Loading: [`FakeCore::hold`] with [`CoreMethod::RunUse`] or [`CoreMethod::RemoveRun`].
/// - Failure, such as a file that is not of a run: [`FakeCore::set_failure`]. A run that
///   computes, here or on another machine, is refused as the core refuses it.
#[derive(Debug, Clone, Default)]
pub struct FakeRunRemoval {
    /// What has to do with the runs. Its bytes are those of each run.
    pub used: RunUse,
    /// What stays for now of each run that is removed.
    pub left: Vec<String>,
}

impl FakeCore {
    pub(super) fn answer_run_use(
        &self,
        project: &ProjectInfo,
        runs: &[RunId],
        task: &TaskContext,
    ) -> Result<RunUse, CoreFailure> {
        self.enter(CoreMethod::RunUse, Some(task))?;
        for run in runs {
            self.refuse_used_run(project, run)?;
        }
        let mut used = self.planned().run_removal.used.clone();
        used.bytes = used.bytes.saturating_mul(runs.len() as u64);
        Ok(used)
    }

    pub(super) fn answer_remove_run(
        &self,
        project: &ProjectInfo,
        run: &RunId,
        task: &TaskContext,
    ) -> Result<RunRemoval, CoreFailure> {
        self.enter(CoreMethod::RemoveRun, Some(task))?;
        self.refuse_when_read_only(project)?;
        self.refuse_used_run(project, run)?;
        self.lock().project_mut(&project.folder)?.runs.remove(run);
        let mut planned = self.planned();
        // The groups forget it, and one that has no run any more goes with it.
        if let Some(groups) = &mut planned.seed_groups.groups {
            groups.retain_mut(|group| {
                let mut lost = false;
                for (_, member) in &mut group.members {
                    lost |= member.take_if(|known| *known == *run).is_some();
                }
                !lost || group.members.iter().any(|(_, member)| member.is_some())
            });
        }
        Ok(RunRemoval {
            bytes: planned.run_removal.used.bytes,
            left: planned.run_removal.left.clone(),
        })
    }

    /// Refuses a run that is not there, and one that computes: here, or for all anybody knows on
    /// another machine.
    fn refuse_used_run(&self, project: &ProjectInfo, run: &RunId) -> Result<(), CoreFailure> {
        let state = self.lock();
        let known = state.project(&project.folder)?.runs.get(run);
        let known = known.ok_or_else(|| not_found("run", run))?;
        let summary = known.summary(run, state.is_running(run));
        if summary.state == RunState::Running {
            return Err(CoreFailure::other(
                "EL-CORE-005",
                format!("the run \"{run}\" is in use by another job; wait until it ends"),
            ));
        }
        if summary
            .place
            .is_some_and(|place| place.left == LeftThere::Run)
        {
            return Err(CoreFailure::other(
                "EL-CORE-196",
                format!("the run \"{run}\" may still compute on another machine"),
            ));
        }
        Ok(())
    }
}
