//! Files taken in as datasets, and parts of datasets held back for checking, for the window.

use crate::{LiveCore, convert::dataset_failure};
use easylabs_core::{DatasetFailure, DatasetImport, Project};
use easylabs_data::{HoldOut, Progress, Stage, manifest_file};
use easylabs_workbench::{
    CoreFailure, DatasetAdded, DatasetInfo, ProjectInfo, SplitIntegrity, TaskContext, dataset_name,
};
use std::{ops::ControlFlow, path::Path};

/// How often a file is read that is divided: to see what is in it, to decide what is held
/// back, and to write the parts.
const READINGS: u64 = 3;

impl LiveCore {
    pub(crate) fn take_file(
        &self,
        project: &ProjectInfo,
        file: &Path,
        hold_out: Option<HoldOut>,
        task: &TaskContext,
    ) -> Result<DatasetAdded, CoreFailure> {
        let opened = self.open_for(&project.folder, task)?;
        let name = dataset_name(file);
        let made = self
            .core
            .import_dataset(&opened, file, &name, hold_out, &mut |progress| {
                tell(task, progress, hold_out.is_some())
            });
        self.added(made, &opened)
    }

    pub(crate) fn make_parts(
        &self,
        project: &ProjectInfo,
        dataset: &str,
        name: &str,
        hold_out: HoldOut,
        task: &TaskContext,
    ) -> Result<DatasetAdded, CoreFailure> {
        let opened = self.open_for(&project.folder, task)?;
        let made = self
            .core
            .hold_out_part(&opened, dataset, name, hold_out, &mut |progress| {
                tell(task, progress, true)
            });
        self.added(made, &opened)
    }

    /// The new dataset for the window, whose files were just written and checked. Temporary
    /// files that stay are noted.
    fn added(
        &self,
        made: Result<DatasetImport, DatasetFailure>,
        opened: &Project,
    ) -> Result<DatasetAdded, CoreFailure> {
        let shown = self.inside(&opened.folder);
        let made = made.map_err(|error| dataset_failure(&error, &shown))?;
        self.left.note(&made.left_over, &shown);
        let manifest = made.manifest;
        let splits = manifest
            .splits
            .iter()
            .map(|split| (split.name.clone(), SplitIntegrity::Verified))
            .collect();
        Ok(DatasetAdded {
            dataset: DatasetInfo {
                file: manifest_file(&manifest.name),
                manifest,
                splits,
            },
            held_out: made.held_out,
        })
    }
}

/// Reports `progress` to the window and says whether the step goes on. The readings of a file
/// that is divided count as one way, so that the window shows one bar that only grows.
fn tell(task: &TaskContext, progress: Progress, divides: bool) -> ControlFlow<()> {
    let (done, total) = way(progress, divides);
    task.report(done, Some(total), None);
    if task.is_cancelled() {
        ControlFlow::Break(())
    } else {
        ControlFlow::Continue(())
    }
}

/// How far a step is, and how far it goes.
fn way(progress: Progress, divides: bool) -> (u64, u64) {
    let bytes = progress.total_bytes;
    if !divides {
        return (progress.done_bytes, bytes);
    }
    let before = match progress.stage {
        Stage::Describing => 0,
        Stage::Grouping => 1,
        // A file that cannot be divided is copied instead: the last reading as well.
        _ => READINGS - 1,
    };
    (
        bytes
            .saturating_mul(before)
            .saturating_add(progress.done_bytes),
        bytes.saturating_mul(READINGS),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_readings_of_a_divided_file_are_one_way() {
        let at = |stage, done_bytes| {
            let progress = Progress {
                stage,
                done_bytes,
                total_bytes: 100,
            };
            way(progress, true)
        };
        assert_eq!(at(Stage::Describing, 0), (0, 300));
        assert_eq!(at(Stage::Describing, 100), (100, 300));
        assert_eq!(at(Stage::Grouping, 0), (100, 300));
        assert_eq!(at(Stage::Writing, 50), (250, 300));
        assert_eq!(at(Stage::Copying, 100), (300, 300));
        let alone = Progress {
            stage: Stage::Copying,
            done_bytes: 40,
            total_bytes: 100,
        };
        assert_eq!(way(alone, false), (40, 100));
    }
}
