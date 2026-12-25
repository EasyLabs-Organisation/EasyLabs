//! The evaluation of runs, in [`FakeCore`].

use super::{FakeCore, planned::offered, state::not_found};
use crate::{
    CoreFailure, CoreMethod, EvaluationChoice, EvaluationInfo, ProjectInfo, RunId, TaskContext,
    WbError,
};
use easylabs_ir::{DeviceChoice, Recipe};

/// What [`FakeCore`] answers to [`Core::evaluate_run`](crate::Core::evaluate_run). The
/// default offers nothing.
///
/// - Loading: [`FakeCore::hold`] with [`CoreMethod::EvaluateRun`].
/// - Failure of every run: [`FakeCore::set_failure`]; of one run: leave it out of `results`
///   (`EL-WB-101`).
#[derive(Debug, Clone, Default)]
pub struct FakeEvaluate {
    /// The results, one per run that can be evaluated; the split and, if the choice names
    /// one, the step are those of the call.
    pub results: Option<Vec<EvaluationInfo>>,
    /// The evaluations asked for, in order.
    pub asked: Vec<(RunId, EvaluationChoice)>,
}

/// Whether a run of `recipe` computes on the graphics card, whose driver starts only in a
/// project the user approved.
pub(super) fn on_the_graphics_card(recipe: &Recipe) -> bool {
    recipe.device == DeviceChoice::Gpu
}

impl FakeCore {
    pub(super) fn answer_evaluate_run(
        &self,
        project: &ProjectInfo,
        run: &RunId,
        choice: &EvaluationChoice,
        task: &TaskContext,
    ) -> Result<EvaluationInfo, CoreFailure> {
        self.planned()
            .evaluate
            .asked
            .push((run.clone(), choice.clone()));
        self.enter(CoreMethod::EvaluateRun, Some(task))?;
        self.refuse_run_when_read_only(project, run, on_the_graphics_card)?;
        let result = offered(
            self.planned().evaluate.results.clone(),
            CoreMethod::EvaluateRun,
        )?
        .into_iter()
        .find(|result| result.run == *run)
        .ok_or_else(|| not_found("run", run))?;
        for done in [0, result.sequences] {
            if task.is_cancelled() {
                return Err(WbError::Cancelled.into());
            }
            task.report(done, Some(result.sequences), None);
        }
        Ok(EvaluationInfo {
            step: choice.step.unwrap_or(result.step),
            split: choice.split.clone(),
            ..result
        })
    }
}
