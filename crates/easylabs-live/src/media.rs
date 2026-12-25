//! Media datasets, between the words of the window and those of the core: folders of
//! pictures, sounds and videos, taken in, listed, described, checked and removed.

use crate::{
    LiveCore,
    convert::{dataset_failure, other_failure},
    unless_cancelled,
};
use easylabs_core::{DatasetFailure, MediaDatasetState, MediaImportChoice, Project};
use easylabs_data::{DataError, MediaKind, MediaManifest, Progress, Stage};
use easylabs_workbench::{
    CoreFailure, MediaBounds, MediaCheckInfo, MediaChoice, MediaDatasetInfo, MediaDatasets,
    MediaDescription, MediaFolder, MediaImportInfo, MediaStage, ProjectInfo, TaskContext, WbError,
};
use std::{ops::ControlFlow, path::Path};

impl LiveCore {
    pub(crate) fn list_media(
        &self,
        project: &ProjectInfo,
        task: &TaskContext,
    ) -> Result<MediaDatasets, CoreFailure> {
        let opened = self.open_for(&project.folder, task)?;
        let list = self
            .core
            .media_datasets(&opened)
            .map_err(|error| self.media_failure(&error, &opened, task))?;
        if task.is_cancelled() {
            return Err(WbError::Cancelled.into());
        }
        let shown = self.inside(&opened.folder);
        let datasets = list
            .datasets
            .into_iter()
            .map(|MediaDatasetState { name, manifest }| match manifest {
                Ok(manifest) => info(&manifest),
                Err(error) => {
                    let problem = Some(other_failure(&error, &shown));
                    let (files, bytes, beyond) = match error {
                        DataError::MediaBeyondLimits {
                            files,
                            bytes,
                            max_files,
                            max_bytes,
                            ..
                        } => {
                            let most = MediaBounds {
                                files: max_files,
                                bytes: max_bytes,
                            };
                            (files, bytes, Some(most))
                        }
                        _ => (0, 0, None),
                    };
                    MediaDatasetInfo {
                        name,
                        files,
                        bytes,
                        kinds: Vec::new(),
                        problem,
                        beyond,
                    }
                }
            })
            .collect();
        Ok(MediaDatasets {
            datasets,
            unfinished: list.unfinished,
        })
    }

    pub(crate) fn media_folder(
        &self,
        project: &ProjectInfo,
        folder: &Path,
        depth: Option<usize>,
        task: &TaskContext,
    ) -> Result<MediaFolder, CoreFailure> {
        let opened = self.open_for(&project.folder, task)?;
        let found = self
            .core
            .inspect_media(&opened, folder, depth, &mut |progress| tell(task, progress))
            .map_err(|error| self.media_failure(&error, &opened, task))?;
        Ok(MediaFolder {
            files: found.files,
            entries: found.entries,
            more: !found.complete,
            most: found.most,
        })
    }

    pub(crate) fn take_media(
        &self,
        project: &ProjectInfo,
        folder: &Path,
        choice: &MediaChoice,
        task: &TaskContext,
    ) -> Result<MediaImportInfo, CoreFailure> {
        let opened = self.open_for(&project.folder, task)?;
        let choice = MediaImportChoice {
            name: choice.name.clone(),
            labels: choice.labels,
            depth: choice.depth,
        };
        let report = self
            .core
            .import_media(&opened, folder, &choice, &mut |progress| {
                tell(task, progress)
            })
            .map_err(|error| self.media_failure(&error, &opened, task))?;
        self.left
            .note(&report.left_over, &self.inside(&opened.folder));
        Ok(MediaImportInfo {
            dataset: info(&report.manifest),
            skipped: report.skipped,
            skipped_count: report.skipped_count,
            mismatched: report.mismatched,
            mismatched_count: report.mismatched_count,
            photo_details: report.photo_details,
            unlabeled: report.unlabeled,
        })
    }

    pub(crate) fn media_description(
        &self,
        project: &ProjectInfo,
        dataset: &str,
        task: &TaskContext,
    ) -> Result<MediaDescription, CoreFailure> {
        let opened = self.open_for(&project.folder, task)?;
        self.core
            .describe_media(&opened, dataset, &mut |progress| tell(task, progress))
            .map_err(|error| self.media_failure(&error, &opened, task))
    }

    pub(crate) fn media_check(
        &self,
        project: &ProjectInfo,
        dataset: &str,
        task: &TaskContext,
    ) -> Result<MediaCheckInfo, CoreFailure> {
        let opened = self.open_for(&project.folder, task)?;
        let report = self
            .core
            .check_media(&opened, dataset, &mut |progress| tell(task, progress))
            .map_err(|error| self.media_failure(&error, &opened, task))?;
        Ok(MediaCheckInfo {
            files: report.files,
            bytes: report.bytes,
        })
    }

    /// Removes a media dataset. Once it began, a removal is not stopped: what it did would
    /// have happened.
    pub(crate) fn drop_media(
        &self,
        project: &ProjectInfo,
        dataset: &str,
        task: &TaskContext,
    ) -> Result<u64, CoreFailure> {
        let opened = self.open_for(&project.folder, task)?;
        self.core
            .remove_media(&opened, dataset)
            .map_err(|error| dataset_failure(&error, &self.inside(&opened.folder)))
    }

    /// Removes what a stopped import left; like [`Self::drop_media`], it is not stopped once
    /// it began.
    pub(crate) fn drop_media_leftovers(
        &self,
        project: &ProjectInfo,
        dataset: &str,
        task: &TaskContext,
    ) -> Result<u64, CoreFailure> {
        let opened = self.open_for(&project.folder, task)?;
        self.core
            .remove_media_leftovers(&opened, dataset)
            .map_err(|error| dataset_failure(&error, &self.inside(&opened.folder)))
    }

    /// The failure of the window for `error`, or that `task` was cancelled. After a cancel
    /// nobody sees the message of `error`, so the files it says it left are noted.
    fn media_failure(
        &self,
        error: &DatasetFailure,
        opened: &Project,
        task: &TaskContext,
    ) -> CoreFailure {
        let shown = self.inside(&opened.folder);
        if task.is_cancelled() {
            self.left.note(error.left_over(), &shown);
        }
        unless_cancelled(task, dataset_failure(error, &shown))
    }
}

/// Reports `progress` to `task` with what is done now, and stops once the task is cancelled.
pub(crate) fn tell(task: &TaskContext, progress: Progress) -> ControlFlow<()> {
    task.report(
        progress.done_bytes,
        Some(progress.total_bytes),
        Some(stage(progress.stage).note()),
    );
    if task.is_cancelled() {
        ControlFlow::Break(())
    } else {
        ControlFlow::Continue(())
    }
}

/// What the window says a task does in `stage`. A description compares every file with the
/// manifest while it reads it, like a check.
fn stage(stage: Stage) -> MediaStage {
    match stage {
        Stage::Collecting => MediaStage::Collecting,
        Stage::Copying => MediaStage::Copying,
        _ => MediaStage::Checking,
    }
}

/// A media dataset as the window lists it.
fn info(manifest: &MediaManifest) -> MediaDatasetInfo {
    let count = |kind: MediaKind| {
        let files = manifest.files.iter().filter(|file| file.kind == kind);
        u64::try_from(files.count()).unwrap_or(u64::MAX)
    };
    MediaDatasetInfo {
        name: manifest.name.clone(),
        files: u64::try_from(manifest.files.len()).unwrap_or(u64::MAX),
        bytes: manifest.files.iter().map(|file| file.bytes).sum(),
        kinds: MediaKind::ALL
            .into_iter()
            .map(|kind| (kind, count(kind)))
            .filter(|(_, count)| *count > 0)
            .collect(),
        problem: None,
        beyond: None,
    }
}
