//! Removing a dataset of text in [`FakeCore`], and what uses it: nothing until a test says so
//! ([`FakeCore::fake_dataset_use`]).

use super::{FakeCore, state::not_found};
use crate::{CoreFailure, CoreMethod, DatasetUse, ProjectInfo, TaskContext};

impl FakeCore {
    pub(super) fn answer_dataset_use(
        &self,
        project: &ProjectInfo,
        dataset: &str,
        task: &TaskContext,
    ) -> Result<DatasetUse, CoreFailure> {
        self.enter(CoreMethod::DatasetUse, Some(task))?;
        let known = self
            .lock()
            .project(&project.folder)?
            .datasets
            .iter()
            .any(|known| known.manifest.name == dataset);
        if !known && !self.is_damaged(dataset) {
            return Err(not_found("dataset", dataset));
        }
        Ok(self.planned().dataset_use.clone())
    }

    pub(super) fn answer_remove_dataset(
        &self,
        project: &ProjectInfo,
        dataset: &str,
        task: &TaskContext,
    ) -> Result<u64, CoreFailure> {
        self.enter(CoreMethod::RemoveDataset, Some(task))?;
        self.refuse_when_read_only(project)?;
        let used = self.planned().dataset_use.clone();
        if let Some(run) = used.running.first() {
            let message = format!("the run \"{run}\" computes with the dataset \"{dataset}\" now");
            return Err(CoreFailure::other("EL-CORE-030", message));
        }
        // One whose description is damaged: only that counts here.
        if self.drop_damaged(dataset) {
            return Ok(1);
        }
        let mut state = self.lock();
        let datasets = &mut state.project_mut(&project.folder)?.datasets;
        let Some(index) = datasets
            .iter()
            .position(|known| known.manifest.name == dataset)
        else {
            return Ok(0);
        };
        // The files in its folder and its description.
        let files = datasets.remove(index).manifest.splits.len();
        Ok(files.saturating_sub(used.kept.len()) as u64 + 1)
    }
}
