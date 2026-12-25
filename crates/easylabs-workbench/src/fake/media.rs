//! Media datasets, in [`FakeCore`]. It reads no folder and writes no file.

use super::{FakeCore, planned::offered, state::not_found};
use crate::{
    CoreFailure, CoreMethod, MediaCheckInfo, MediaChoice, MediaDatasets, MediaDescription,
    MediaFolder, MediaImportInfo, MediaStage, ProjectInfo, TaskContext, WbError,
};
use std::path::{Path, PathBuf};

/// What [`FakeCore`] knows of media datasets. The default offers nothing.
///
/// - Empty: `list: Some(MediaDatasets::default())`.
/// - Loading: [`FakeCore::hold`] with the [`CoreMethod`] in question.
/// - Failure: [`FakeCore::set_failure`]; one broken dataset in the list:
///   [`MediaDatasetInfo::problem`](crate::MediaDatasetInfo::problem).
#[derive(Debug, Clone, Default)]
pub struct FakeMedia {
    /// The datasets and stopped imports; imports and removals change it.
    pub list: Option<MediaDatasets>,
    /// What every folder holds.
    pub folder: Option<MediaFolder>,
    /// The answer to every import; its dataset gets the name of the call.
    pub import: Option<MediaImportInfo>,
    /// The answer to every description of a dataset in the list.
    pub description: Option<MediaDescription>,
    /// The imports asked for, in order.
    pub asked: Vec<(PathBuf, MediaChoice)>,
}

impl FakeCore {
    pub(super) fn answer_media_datasets(
        &self,
        task: &TaskContext,
    ) -> Result<MediaDatasets, CoreFailure> {
        self.enter(CoreMethod::MediaDatasets, Some(task))?;
        offered(self.planned().media.list.clone(), CoreMethod::MediaDatasets)
    }

    pub(super) fn answer_inspect_media(
        &self,
        project: &ProjectInfo,
        task: &TaskContext,
    ) -> Result<MediaFolder, CoreFailure> {
        self.enter(CoreMethod::InspectMedia, Some(task))?;
        self.refuse_when_read_only(project)?;
        offered(self.planned().media.folder, CoreMethod::InspectMedia)
    }

    pub(super) fn answer_import_media(
        &self,
        project: &ProjectInfo,
        folder: &Path,
        choice: &MediaChoice,
        task: &TaskContext,
    ) -> Result<MediaImportInfo, CoreFailure> {
        self.planned()
            .media
            .asked
            .push((folder.to_path_buf(), choice.clone()));
        self.enter(CoreMethod::ImportMedia, Some(task))?;
        self.refuse_when_read_only(project)?;
        let mut planned = self.planned();
        let mut answer = offered(planned.media.import.clone(), CoreMethod::ImportMedia)?;
        answer.dataset.name.clone_from(&choice.name);
        let list = planned.media.list.get_or_insert_default();
        if list.datasets.iter().any(|known| known.name == choice.name) {
            return Err(WbError::AlreadyExists {
                what: "dataset",
                name: choice.name.clone(),
            }
            .into());
        }
        for stage in [MediaStage::Collecting, MediaStage::Copying] {
            if task.is_cancelled() {
                return Err(WbError::Cancelled.into());
            }
            task.report(0, Some(answer.dataset.bytes), Some(stage.note()));
        }
        list.datasets.push(answer.dataset.clone());
        list.datasets.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(answer)
    }

    pub(super) fn answer_describe_media(
        &self,
        dataset: &str,
        task: &TaskContext,
    ) -> Result<MediaDescription, CoreFailure> {
        self.enter(CoreMethod::DescribeMedia, Some(task))?;
        self.known_media(dataset, CoreMethod::DescribeMedia)?;
        offered(
            self.planned().media.description.clone(),
            CoreMethod::DescribeMedia,
        )
    }

    pub(super) fn answer_check_media(
        &self,
        dataset: &str,
        task: &TaskContext,
    ) -> Result<MediaCheckInfo, CoreFailure> {
        self.enter(CoreMethod::CheckMedia, Some(task))?;
        self.known_media(dataset, CoreMethod::CheckMedia)
    }

    pub(super) fn answer_remove_media(
        &self,
        project: &ProjectInfo,
        dataset: &str,
        task: &TaskContext,
    ) -> Result<u64, CoreFailure> {
        self.enter(CoreMethod::RemoveMedia, Some(task))?;
        self.refuse_when_read_only(project)?;
        let known = self.known_media(dataset, CoreMethod::RemoveMedia)?;
        if let Some(list) = &mut self.planned().media.list {
            list.datasets.retain(|known| known.name != dataset);
        }
        // The copies and the manifest.
        Ok(known.files + 1)
    }

    pub(super) fn answer_remove_media_leftovers(
        &self,
        project: &ProjectInfo,
        dataset: &str,
        task: &TaskContext,
    ) -> Result<u64, CoreFailure> {
        self.enter(CoreMethod::RemoveMediaLeftovers, Some(task))?;
        self.refuse_when_read_only(project)?;
        if self.drop_unfinished(dataset) {
            return Ok(1);
        }
        let mut planned = self.planned();
        let list = offered(
            planned.media.list.as_mut(),
            CoreMethod::RemoveMediaLeftovers,
        )?;
        let index = list
            .unfinished
            .iter()
            .position(|name| name == dataset)
            .ok_or_else(|| not_found("dataset", dataset))?;
        list.unfinished.remove(index);
        Ok(1)
    }

    fn known_media(
        &self,
        dataset: &str,
        method: CoreMethod,
    ) -> Result<MediaCheckInfo, CoreFailure> {
        let known = offered(self.planned().media.list.clone(), method)?
            .datasets
            .into_iter()
            .find(|known| known.name == dataset)
            .ok_or_else(|| not_found("dataset", dataset))?;
        match known.problem {
            Some(problem) if known.beyond.is_none() => Err(problem),
            _ => Ok(MediaCheckInfo {
                files: known.files,
                bytes: known.bytes,
            }),
        }
    }
}
