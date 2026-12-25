//! Removing a dataset of text for the window, and what uses it.

use crate::{LiveCore, convert::dataset_failure, unless_cancelled};
use easylabs_workbench::{CoreFailure, DatasetUse, ProjectInfo, TaskContext};

impl LiveCore {
    /// What in the project uses `dataset`.
    pub(crate) fn users_of(
        &self,
        project: &ProjectInfo,
        dataset: &str,
        task: &TaskContext,
    ) -> Result<DatasetUse, CoreFailure> {
        let opened = self.open_for(&project.folder, task)?;
        let shown = self.inside(&opened.folder);
        let used = self
            .core
            .dataset_use(&opened, dataset, &|| task.is_cancelled())
            .map_err(|error| unless_cancelled(task, dataset_failure(&error, &shown)))?;
        Ok(DatasetUse {
            running: used.running,
            unfinished: used.unfinished,
            finished: used.finished,
            recipes: used.recipes,
            kept: used.kept,
        })
    }

    /// Removes a dataset of text, also one whose description is damaged: the window asks about
    /// such a one in words of its own. Once it began, a removal is not stopped: what it did
    /// would have happened.
    pub(crate) fn drop_dataset(
        &self,
        project: &ProjectInfo,
        dataset: &str,
        task: &TaskContext,
    ) -> Result<u64, CoreFailure> {
        let opened = self.open_for(&project.folder, task)?;
        self.core
            .remove_dataset_or_damaged(&opened, dataset)
            .map(|removal| removal.files)
            .map_err(|error| dataset_failure(&error, &self.inside(&opened.folder)))
    }
}
