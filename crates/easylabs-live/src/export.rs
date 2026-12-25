//! Exporting the model of a run to a folder other programs read.

use crate::{LiveCore, convert::plain_folder, unless_cancelled};
use easylabs_core::{
    EXPORT_DESCRIPTION_FILE, ExportNaming as CoreNaming, ExportOptions, ExportReport,
};
use easylabs_workbench::{
    CoreFailure, ExportChoice, ExportInfo, ExportNaming, ExportedAdapter, ExportedFile,
    ProjectInfo, RunId, TaskContext, WbError,
};
use std::{fs, path::Path};

impl LiveCore {
    /// Writes the model of `run` to the new folder `folder`. A task cancelled before the
    /// core begins writes nothing, nor does one cancelled while a worker merges the adapter of
    /// the run, which the task reports the progress of; from then on the export goes on to its
    /// end.
    pub(crate) fn export(
        &self,
        project: &ProjectInfo,
        run: &RunId,
        folder: &Path,
        choice: &ExportChoice,
        task: &TaskContext,
    ) -> Result<ExportInfo, CoreFailure> {
        let opened = self.open_for(&project.folder, task)?;
        if task.is_cancelled() {
            return Err(WbError::Cancelled.into());
        }
        let options = ExportOptions {
            step: choice.step,
            record_time: choice.record_time,
        };
        // The core names the export folder by its own name already.
        let report = self
            .core()
            .export_run_cancellable(
                &opened,
                run.as_str(),
                folder,
                &options,
                &mut |progress| task.report(progress.done, Some(progress.total), None),
                &|| task.is_cancelled(),
            )
            .map_err(|error| unless_cancelled(task, self.fail(&error, &opened.folder)))?;
        Ok(export_info(folder, report))
    }
}

/// What the window shows of the export in `folder`.
fn export_info(folder: &Path, report: ExportReport) -> ExportInfo {
    let description = report.description;
    let mut files: Vec<ExportedFile> = description
        .files
        .into_iter()
        .map(|file| ExportedFile {
            name: file.name,
            bytes: file.bytes,
        })
        .collect();
    // The description lists every file but itself.
    if let Ok(metadata) = fs::metadata(folder.join(EXPORT_DESCRIPTION_FILE)) {
        files.push(ExportedFile {
            name: EXPORT_DESCRIPTION_FILE.to_owned(),
            bytes: metadata.len(),
        });
    }
    ExportInfo {
        // As a full path, so that it names the same folder whoever opens it.
        folder: fs::canonicalize(folder)
            .map_or_else(|_| folder.to_path_buf(), |folder| plain_folder(&folder)),
        step: description.training.step,
        finished: description.training.finished,
        naming: match description.weights.naming {
            CoreNaming::Easylabs => ExportNaming::Easylabs,
            CoreNaming::Transformers => ExportNaming::Transformers,
        },
        files,
        adapter: description.adapter.map(|adapter| ExportedAdapter {
            rank: adapter.rank,
            file: adapter.file,
        }),
    }
}
