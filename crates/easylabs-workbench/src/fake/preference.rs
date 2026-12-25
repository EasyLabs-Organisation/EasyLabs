//! Datasets of preference pairs, in [`FakeCore`].

use super::{FakeCore, planned::offered, state::not_found};
use crate::{CoreFailure, CoreMethod, PreferenceInfo, TaskContext};

/// What [`FakeCore`] answers about preference pairs. The default offers nothing.
///
/// - Empty: `datasets: Some(vec![])`.
/// - Loading: [`FakeCore::hold`] with [`CoreMethod::PreferenceDatasets`] or
///   [`CoreMethod::DescribePreferences`].
/// - Failure: [`FakeCore::set_failure`].
///
/// A dataset named here also has to be among the datasets of the project
/// ([`FakeCoreBuilder::dataset`](super::FakeCoreBuilder::dataset)) to show in the list of
/// the area Data.
#[derive(Debug, Clone, Default)]
pub struct FakePreference {
    /// The datasets that hold pairs, with their descriptions.
    pub datasets: Option<Vec<PreferenceInfo>>,
}

impl FakeCore {
    pub(super) fn answer_preference_datasets(
        &self,
        task: &TaskContext,
    ) -> Result<Vec<String>, CoreFailure> {
        self.enter(CoreMethod::PreferenceDatasets, Some(task))?;
        let datasets = offered(
            self.planned().preference.datasets.clone(),
            CoreMethod::PreferenceDatasets,
        )?;
        let mut names: Vec<String> = datasets.into_iter().map(|info| info.dataset).collect();
        names.sort();
        Ok(names)
    }

    pub(super) fn answer_describe_preferences(
        &self,
        dataset: &str,
        task: &TaskContext,
    ) -> Result<PreferenceInfo, CoreFailure> {
        self.enter(CoreMethod::DescribePreferences, Some(task))?;
        offered(
            self.planned().preference.datasets.clone(),
            CoreMethod::DescribePreferences,
        )?
        .into_iter()
        .find(|info| info.dataset == dataset)
        .ok_or_else(|| not_found("dataset", dataset))
    }
}
