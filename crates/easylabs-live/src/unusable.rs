//! Datasets of text that are there and cannot be used, for the window: damaged ones with the
//! reason, and what stopped imports left.

use crate::{
    LiveCore,
    convert::{dataset_failure, other_failure},
    unless_cancelled,
};
use easylabs_workbench::{
    CoreFailure, DamagedDataset, ProjectInfo, TaskContext, UnusableDatasets, WbError,
};

impl LiveCore {
    pub(crate) fn list_unusable(
        &self,
        project: &ProjectInfo,
        task: &TaskContext,
    ) -> Result<UnusableDatasets, CoreFailure> {
        let opened = self.open_for(&project.folder, task)?;
        let shown = self.inside(&opened.folder);
        let found = self
            .core
            .unusable_datasets(&opened)
            .map_err(|error| unless_cancelled(task, dataset_failure(&error, &shown)))?;
        if task.is_cancelled() {
            return Err(WbError::Cancelled.into());
        }
        let damaged = found.damaged.into_iter().map(|dataset| DamagedDataset {
            problem: other_failure(&dataset.problem, &shown),
            name: dataset.name,
            removable: dataset.removable,
        });
        Ok(UnusableDatasets {
            damaged: damaged.collect(),
            unfinished: found.unfinished,
        })
    }
}
