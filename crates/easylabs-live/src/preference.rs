//! Datasets of preference pairs, for the window: which datasets hold pairs, and what is in
//! them.

use crate::{LiveCore, media::tell, unless_cancelled};
use easylabs_core::{Project, data_limits};
use easylabs_data::{AnyManifest, Content, DataError, DatasetRef, Progress};
use easylabs_ir::DatasetFormat;
use easylabs_workbench::{CoreFailure, PreferenceInfo, ProjectInfo, TaskContext, WbError};
use std::ops::ControlFlow;

impl LiveCore {
    /// The names of the datasets that hold preference pairs: every part is a file of JSON Lines
    /// whose first entry is a whole pair. A dataset whose files are not those of its manifest
    /// is left out.
    pub(crate) fn datasets_of_pairs(
        &self,
        project: &ProjectInfo,
        task: &TaskContext,
    ) -> Result<Vec<String>, CoreFailure> {
        let opened = self.open_for(&project.folder, task)?;
        let limits = data_limits(&opened.limits);
        let listed = easylabs_data::list_datasets(&opened.folder, &limits)
            .map_err(|error| self.pairs_failure(error, &opened, task))?;
        let mut names = Vec::new();
        for dataset in listed.datasets {
            let Ok(AnyManifest::Text(manifest)) = &dataset.manifest else {
                continue;
            };
            if manifest.format != DatasetFormat::JsonLines {
                continue;
            }
            let of = DatasetRef {
                project: &opened.folder,
                name: &dataset.name,
            };
            let holds = manifest.splits.iter().all(|split| {
                let go_on = &mut |_: Progress| stop_once_cancelled(task);
                easylabs_data::preview(&of, &split.name, &Content::Preferences, 1, &limits, go_on)
                    .is_ok_and(|preview| !preview.entries.is_empty())
            });
            if task.is_cancelled() {
                return Err(WbError::Cancelled.into());
            }
            if holds {
                names.push(dataset.name);
            }
        }
        names.sort();
        Ok(names)
    }

    /// Reads every part of the dataset `dataset` once and describes its pairs.
    pub(crate) fn describe_pairs(
        &self,
        project: &ProjectInfo,
        dataset: &str,
        task: &TaskContext,
    ) -> Result<PreferenceInfo, CoreFailure> {
        let opened = self.open_for(&project.folder, task)?;
        let limits = data_limits(&opened.limits);
        let of = DatasetRef {
            project: &opened.folder,
            name: dataset,
        };
        let failed = |error| self.pairs_failure(error, &opened, task);
        let manifest = easylabs_data::load_manifest(&of, &limits).map_err(failed)?;
        let splits = manifest
            .splits
            .iter()
            .map(|split| {
                easylabs_data::describe_preferences(&of, &split.name, &limits, &mut |progress| {
                    tell(task, progress)
                })
            })
            .collect::<Result<Vec<_>, _>>()
            .map_err(failed)?;
        Ok(PreferenceInfo {
            dataset: manifest.name,
            splits,
        })
    }

    /// The failure of the window for `error`, or that `task` was cancelled.
    fn pairs_failure(&self, error: DataError, opened: &Project, task: &TaskContext) -> CoreFailure {
        let shown = self.inside(&opened.folder);
        unless_cancelled(task, crate::convert::other_failure(&error, &shown))
    }
}

fn stop_once_cancelled(task: &TaskContext) -> ControlFlow<()> {
    if task.is_cancelled() {
        ControlFlow::Break(())
    } else {
        ControlFlow::Continue(())
    }
}
