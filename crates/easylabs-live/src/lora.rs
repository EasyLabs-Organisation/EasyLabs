//! What a recipe trains, for the window: how many numbers change, how many stay, and the
//! matrices its adapter is added to.

use crate::LiveCore;
use easylabs_core::protocol::CheckSummary;
use easylabs_ir::Recipe;
use easylabs_workbench::{
    AdapterMatrix, CoreFailure, ProjectInfo, RecipeCheck, TaskContext, WbError,
};

/// The result of a check as the window sees it.
fn recipe_check(summary: CheckSummary) -> RecipeCheck {
    RecipeCheck {
        trainable: summary.parameter_count,
        frozen: summary.frozen_parameter_count.unwrap_or(0),
        adapter_matrices: summary
            .adapter_matrices
            .into_iter()
            .map(|matrix| AdapterMatrix {
                parameter: matrix.parameter,
                rows: matrix.rows,
                cols: matrix.cols,
            })
            .collect(),
    }
}

impl LiveCore {
    /// Checks `recipe` as a start of it would, with a worker that loads the weights it starts
    /// from and attaches its adapter; a cancelled task ends that worker at once.
    pub(crate) fn checked_recipe(
        &self,
        project: &ProjectInfo,
        recipe: &Recipe,
        task: &TaskContext,
    ) -> Result<RecipeCheck, CoreFailure> {
        let opened = self.open_for(&project.folder, task)?;
        let checked = self
            .core
            .check_cancellable(&opened, recipe, &|| task.is_cancelled());
        if task.is_cancelled() {
            return Err(WbError::Cancelled.into());
        }
        checked
            .map(recipe_check)
            .map_err(|error| self.fail(&error, &opened.folder))
    }
}
