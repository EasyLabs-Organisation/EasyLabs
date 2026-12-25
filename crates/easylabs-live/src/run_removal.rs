//! Removing a run for the window, and what has to do with it.

use crate::{LiveCore, unless_cancelled};
use easylabs_workbench::{
    CoreFailure, ProjectInfo, RunId, RunRemoval, RunUse, TaskContext, WbError,
};

impl LiveCore {
    /// What in the project has to do with `runs`, or why one of them cannot be removed.
    pub(crate) fn use_of_runs(
        &self,
        project: &ProjectInfo,
        runs: &[RunId],
        task: &TaskContext,
    ) -> Result<RunUse, CoreFailure> {
        let opened = self.open_for(&project.folder, task)?;
        let names: Vec<String> = runs.iter().map(RunId::to_string).collect();
        let used = self
            .core
            .run_use(&opened, &names, &|| task.is_cancelled())
            .map_err(|error| unless_cancelled(task, self.fail(&error, &opened.folder)))?;
        // Nobody decides by the half of an answer.
        if task.is_cancelled() {
            return Err(WbError::Cancelled.into());
        }
        Ok(RunUse {
            bytes: used.bytes,
            needed_by: used.needed_by,
            built_on_by: used.built_on_by,
            recipes: used.recipes,
            groups: used.groups,
            machines: used.machines,
        })
    }

    /// Removes a run. Once it began, a removal is not stopped: what it did would have happened.
    pub(crate) fn drop_run(
        &self,
        project: &ProjectInfo,
        run: &RunId,
        task: &TaskContext,
    ) -> Result<RunRemoval, CoreFailure> {
        let opened = self.open_for(&project.folder, task)?;
        self.core
            .remove_run(&opened, run.as_str())
            .map(|removal| RunRemoval {
                bytes: removal.bytes,
                left: removal.left,
            })
            .map_err(|error| self.fail(&error, &opened.folder))
    }
}
