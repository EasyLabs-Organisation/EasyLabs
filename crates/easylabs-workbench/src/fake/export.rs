//! The export of runs, in [`FakeCore`]. It writes no file.

use super::{FakeCore, planned::offered};
use crate::{CoreFailure, CoreMethod, ExportChoice, ExportInfo, ProjectInfo, RunId, TaskContext};
use std::path::{Path, PathBuf};

/// What [`FakeCore`] answers to [`Core::export_run`](crate::Core::export_run). The default
/// offers nothing.
///
/// - Loading: [`FakeCore::hold`] with [`CoreMethod::ExportRun`].
/// - Merging an adapter: `progress`, together with a hold.
/// - Failure: [`FakeCore::set_failure`].
#[derive(Debug, Clone, Default)]
pub struct FakeExport {
    /// The answer to every export; its folder and, if the choice names one, its step are
    /// those of the call.
    pub answer: Option<ExportInfo>,
    /// How far each export says it is while it goes on, as parts done and parts in all. Only
    /// the merging of an adapter says so.
    pub progress: Option<(u64, u64)>,
    /// The exports asked for, in order.
    pub asked: Vec<(RunId, PathBuf, ExportChoice)>,
}

impl FakeCore {
    pub(super) fn answer_export_run(
        &self,
        project: &ProjectInfo,
        run: &RunId,
        folder: &Path,
        choice: &ExportChoice,
        task: &TaskContext,
    ) -> Result<ExportInfo, CoreFailure> {
        self.planned()
            .export
            .asked
            .push((run.clone(), folder.to_path_buf(), *choice));
        let progress = self.planned().export.progress;
        if let Some((done, total)) = progress {
            task.report(done, Some(total), None);
        }
        self.enter(CoreMethod::ExportRun, Some(task))?;
        // Computing an adapter into its model writes into the folder of the run.
        self.refuse_run_when_read_only(project, run, |recipe| recipe.adapter.is_some())?;
        let answer = offered(self.planned().export.answer.clone(), CoreMethod::ExportRun)?;
        Ok(ExportInfo {
            folder: folder.to_path_buf(),
            step: choice.step.unwrap_or(answer.step),
            ..answer
        })
    }
}
