//! Datasets of text that are there and cannot be used, in [`FakeCore`]: none until a test sets
//! them ([`FakeCore::fake_unusable`]).

use super::FakeCore;
use crate::{CoreFailure, CoreMethod, ProjectInfo, TaskContext, UnusableDatasets, WbError};
use easylabs_data::DataError;

impl FakeCore {
    pub(super) fn answer_unusable_datasets(
        &self,
        project: &ProjectInfo,
        task: &TaskContext,
    ) -> Result<UnusableDatasets, CoreFailure> {
        self.enter(CoreMethod::UnusableDatasets, Some(task))?;
        self.lock().project(&project.folder)?;
        Ok(self.planned().unusable.clone())
    }

    /// Refuses `name` for a new dataset if one that cannot be used holds it, as the core does.
    pub(super) fn refuse_held_name(&self, name: &str) -> Result<(), CoreFailure> {
        let held = self.planned().unusable.clone();
        let same = |other: &String| other.eq_ignore_ascii_case(name);
        if held.unfinished.iter().any(same) {
            let error = DataError::Unfinished {
                dataset: name.to_owned(),
            };
            return Err(CoreFailure::other(error.code(), error.to_string()));
        }
        if held.has(name) {
            return Err(WbError::AlreadyExists {
                what: "dataset",
                name: name.to_owned(),
            }
            .into());
        }
        Ok(())
    }

    /// Whether a dataset with a damaged description is called `name`.
    pub(super) fn is_damaged(&self, name: &str) -> bool {
        let planned = self.planned();
        let mut damaged = planned.unusable.damaged.iter();
        damaged.any(|dataset| dataset.name == name)
    }

    /// Forgets the dataset with a damaged description called `name`; `false` if there is none.
    pub(super) fn drop_damaged(&self, name: &str) -> bool {
        let mut planned = self.planned();
        let damaged = &mut planned.unusable.damaged;
        let before = damaged.len();
        damaged.retain(|dataset| dataset.name != name);
        damaged.len() < before
    }

    /// Forgets the stopped step on text called `name`; `false` if there is none.
    pub(super) fn drop_unfinished(&self, name: &str) -> bool {
        let mut planned = self.planned();
        let unfinished = &mut planned.unusable.unfinished;
        let before = unfinished.len();
        unfinished.retain(|other| other != name);
        unfinished.len() < before
    }
}
