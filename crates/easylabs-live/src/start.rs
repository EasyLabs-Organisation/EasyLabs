//! What a run can start from, for the window: the runs of the project and the models taken
//! into it, and taking a model the library installed.

use crate::LiveCore;
use easylabs_ir::LockedModel;
use easylabs_workbench::{
    CoreFailure, LearnedIds, ModelInfo, ModelOffer, ProjectInfo, RunId, StartChoice, StartOrigin,
    TaskContext, WbError,
};

/// A model of the project as the window sees it.
fn model_info(model: &LockedModel) -> ModelInfo {
    ModelInfo {
        name: model.name.clone(),
        source: model.source.clone(),
        revision: model.revision.clone(),
        bytes: model
            .files
            .iter()
            .fold(0, |sum: u64, file| sum.saturating_add(file.bytes)),
    }
}

impl LiveCore {
    /// The runs of the project, the newest first, and then its models, each with why it
    /// cannot be chosen now, if it cannot.
    pub(crate) fn choices(
        &self,
        project: &ProjectInfo,
        task: &TaskContext,
    ) -> Result<Vec<StartChoice>, CoreFailure> {
        let opened = self.open_for(&project.folder, task)?;
        let offers = self
            .core
            .start_offers(&opened, &|| task.is_cancelled())
            .map_err(|error| self.fail(&error, &opened.folder))?;
        if task.is_cancelled() {
            return Err(WbError::Cancelled.into());
        }
        let runs = offers.runs.into_iter().rev().map(|run| StartChoice {
            origin: StartOrigin::Run {
                run: RunId::new(run.run_id),
                created_utc: run.created_utc,
                graph: run.graph,
                steps: run.steps,
                last_loss: run.last_loss,
                token_ids: run.token_ids.map(|learned| LearnedIds {
                    run: RunId::new(learned.run_id),
                    dataset: learned.dataset,
                }),
            },
            blocked: run.blocked.map(|error| self.fail(&error, &opened.folder)),
        });
        let models = offers.models.into_iter().map(|offer| StartChoice {
            origin: StartOrigin::Model(model_info(&offer.model)),
            blocked: offer.blocked.map(|error| self.fail(&error, &opened.folder)),
        });
        Ok(runs.chain(models).collect())
    }

    /// Takes the installed model `offer` into the project, which calls it by the id of its
    /// entry. A task cancelled before the core begins changes nothing; from then on the call
    /// goes on to its end. The answer names the revision that is installed and was taken.
    pub(crate) fn take(
        &self,
        project: &ProjectInfo,
        offer: &ModelOffer,
        task: &TaskContext,
    ) -> Result<ModelInfo, CoreFailure> {
        let opened = self.open_for(&project.folder, task)?;
        if task.is_cancelled() {
            return Err(WbError::Cancelled.into());
        }
        let shown = self.inside(&opened.folder);
        let taken = self
            .core
            .take_installed_model(&opened, &offer.folder, Some(&offer.entry))
            .map_err(|error| {
                self.left.note(error.left_over(), &shown);
                self.fail(&error, &opened.folder)
            })?;
        self.left.note(&taken.left_over, &shown);
        let model = model_info(&taken.model);
        task.report(model.bytes, Some(model.bytes), None);
        Ok(model)
    }
}
