//! Measuring a trained run on data, for the window.

use crate::{LiveCore, unless_cancelled};
use easylabs_core::EvaluateOptions;
use easylabs_workbench::{
    CoreFailure, EvaluationChoice, EvaluationInfo, PairsInfo, ProjectInfo, RunId, TaskContext,
    WbError,
};

impl LiveCore {
    /// Evaluates a checkpoint of `run` as `choice` says. The task reports the batches done and
    /// the batches there are; a cancel ends the worker at once.
    pub(crate) fn evaluate_for(
        &self,
        project: &ProjectInfo,
        run: &RunId,
        choice: &EvaluationChoice,
        task: &TaskContext,
    ) -> Result<EvaluationInfo, CoreFailure> {
        let opened = self.open_for(&project.folder, task)?;
        let options = EvaluateOptions {
            step: choice.step,
            dataset: choice.dataset_file.clone(),
            split: choice.split.clone(),
        };
        let report = self
            .core
            .evaluate_run_cancellable(
                &opened,
                run.as_str(),
                &options,
                &mut |progress| {
                    task.report(progress.done_batches, Some(progress.total_batches), None);
                },
                &|| task.is_cancelled(),
            )
            .map_err(|error| unless_cancelled(task, self.fail(&error, &opened.folder)))?;
        if task.is_cancelled() {
            return Err(WbError::Cancelled.into());
        }
        Ok(EvaluationInfo {
            run: run.clone(),
            step: report.step,
            dataset: report.dataset,
            split: report.split,
            loss: report.loss,
            correct: report.correct,
            positions: report.positions,
            sequences: report.sequences,
            trained_on: report.trained_on,
            other_data: report.other_data,
            start_unknown: report.start_unknown,
            pairs: report.pairs.map(|pairs| PairsInfo {
                chosen_share: pairs.chosen_share,
                mean_margin: pairs.mean_margin,
            }),
            measure: report.measure,
        })
    }
}
