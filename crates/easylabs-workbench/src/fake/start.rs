//! What a run can start from, in [`FakeCore`].

use super::{FakeCore, planned::offered};
use crate::{
    CoreFailure, CoreMethod, ModelInfo, ModelOffer, ProjectInfo, StartChoice, StartOrigin,
    TaskContext,
};

/// What [`FakeCore`] answers about the start of a run. The default offers nothing.
///
/// - Empty: `choices: Some(vec![])`.
/// - Loading: [`FakeCore::hold`] with [`CoreMethod::StartChoices`] or
///   [`CoreMethod::TakeModel`].
/// - Failure: [`FakeCore::set_failure`]; a choice that is there but closed:
///   [`StartChoice::blocked`].
#[derive(Debug, Clone, Default)]
pub struct FakeStart {
    /// The answer of [`Core::start_choices`](crate::Core::start_choices).
    pub choices: Option<Vec<StartChoice>>,
    /// The answer of [`Core::take_model`](crate::Core::take_model); the model is then among
    /// the choices too.
    pub taken: Option<ModelInfo>,
    /// The models asked for, in order.
    pub asked: Vec<ModelOffer>,
}

impl FakeCore {
    pub(super) fn answer_start_choices(
        &self,
        task: &TaskContext,
    ) -> Result<Vec<StartChoice>, CoreFailure> {
        self.enter(CoreMethod::StartChoices, Some(task))?;
        offered(
            self.planned().start.choices.clone(),
            CoreMethod::StartChoices,
        )
    }

    pub(super) fn answer_take_model(
        &self,
        project: &ProjectInfo,
        offer: &ModelOffer,
        task: &TaskContext,
    ) -> Result<ModelInfo, CoreFailure> {
        self.planned().start.asked.push(offer.clone());
        self.enter(CoreMethod::TakeModel, Some(task))?;
        self.refuse_when_read_only(project)?;
        let start = &mut self.planned().start;
        let model = offered(start.taken.clone(), CoreMethod::TakeModel)?;
        task.report(model.bytes, Some(model.bytes), None);
        let choices = start.choices.get_or_insert_default();
        let origin = StartOrigin::Model(model.clone());
        if !choices.iter().any(|choice| choice.origin == origin) {
            choices.push(StartChoice {
                origin,
                blocked: None,
            });
        }
        Ok(model)
    }
}
