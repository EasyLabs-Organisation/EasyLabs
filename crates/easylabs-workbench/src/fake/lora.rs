//! The check of a recipe with its model, in [`FakeCore`].

use super::{FakeCore, planned::offered};
use crate::{CoreFailure, CoreMethod, ProjectInfo, RecipeCheck, TaskContext};
use easylabs_ir::{DeviceChoice, Recipe};
use std::{fmt, sync::Arc};

type Rule = Arc<dyn Fn(&Recipe) -> Result<RecipeCheck, CoreFailure> + Send + Sync>;

/// What [`FakeCore`] answers to [`Core::check_recipe`](crate::Core::check_recipe). The
/// default offers nothing.
///
/// - Loading: [`FakeCore::hold`] with [`CoreMethod::CheckRecipe`].
/// - Failure: a rule that fails, or [`FakeCore::set_failure`].
#[derive(Clone, Default)]
pub struct FakeLora {
    rule: Option<Rule>,
    /// The recipes checked, in order.
    pub asked: Vec<Recipe>,
}

impl FakeLora {
    /// Every check gives `check`.
    pub fn fixed(check: RecipeCheck) -> Self {
        Self::computed(move |_| Ok(check.clone()))
    }

    /// Works out the answer from the recipe, for tests where it depends on the rank or the
    /// targets.
    pub fn computed(
        rule: impl Fn(&Recipe) -> Result<RecipeCheck, CoreFailure> + Send + Sync + 'static,
    ) -> Self {
        Self {
            rule: Some(Arc::new(rule)),
            asked: Vec::new(),
        }
    }
}

impl fmt::Debug for FakeLora {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("FakeLora")
            .field("offered", &self.rule.is_some())
            .field("asked", &self.asked)
            .finish()
    }
}

impl FakeCore {
    pub(super) fn answer_check_recipe(
        &self,
        project: &ProjectInfo,
        recipe: &Recipe,
        task: &TaskContext,
    ) -> Result<RecipeCheck, CoreFailure> {
        self.planned().lora.asked.push(recipe.clone());
        self.enter(CoreMethod::CheckRecipe, Some(task))?;
        // A check on the graphics card starts its driver.
        if recipe.device == DeviceChoice::Gpu {
            self.refuse_when_read_only(project)?;
        }
        let rule = offered(self.planned().lora.rule.clone(), CoreMethod::CheckRecipe)?;
        rule(recipe)
    }
}
