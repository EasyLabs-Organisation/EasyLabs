//! Projects of the earlier application taken over into new ones, for the window.

use crate::{LiveCore, unless_cancelled};
use easylabs_core::{
    CoreError, OldProjectError,
    old_files::{Progress, Stage},
};
use easylabs_workbench::{
    CoreFailure, NewFolder, NoProject, OldProject, OldProjectStage, OldProjectTaken, TaskContext,
};
use std::{ops::ControlFlow, path::Path};

impl LiveCore {
    pub(crate) fn see_old_project(
        &self,
        folder: &Path,
        task: &TaskContext,
    ) -> Result<OldProject, CoreFailure> {
        let old = self
            .core
            .look_at_old_project(folder, &mut |progress| tell(task, progress))
            .map_err(|error| unless_cancelled(task, self.fail_outside(&error, folder)))?;
        Ok(OldProject {
            folder: old.folder,
            survey: old.survey,
            plan: old.plan,
        })
    }

    pub(crate) fn see_new_folder(
        &self,
        old: &OldProject,
        new: &Path,
    ) -> Result<NewFolder, CoreFailure> {
        self.core
            .check_new_folder(&of_core(old), new)
            .map(|state| match state {
                easylabs_core::NewFolder::Free => NewFolder::Free,
                easylabs_core::NewFolder::Unfinished => NewFolder::Unfinished,
            })
            .map_err(|error| self.fail_outside(&error, new))
    }

    pub(crate) fn take_over(
        &self,
        old: &OldProject,
        new: &Path,
        name: &str,
        task: &TaskContext,
    ) -> Result<OldProjectTaken, CoreFailure> {
        let taken = self
            .core
            .take_over_project(&of_core(old), new, name, &mut |progress| {
                tell(task, progress)
            })
            .map_err(|error| {
                let failure = self.fail_outside(&error, new);
                match error {
                    // It is taken over, also if the user cancelled too late to stop it.
                    CoreError::OldProject(OldProjectError::TakenNotOpened { .. }) => failure,
                    _ => unless_cancelled(task, failure),
                }
            })?;
        let shown = self.inside(&taken.project.folder);
        self.left.note(&taken.migration.left_over, &shown);
        self.left.note(&taken.project.left_over, &shown);
        Ok(OldProjectTaken {
            project: self.info(&taken.project),
            migration: taken.migration,
        })
    }

    pub(crate) fn kind_of_folder(&self, folder: &Path) -> NoProject {
        match self.core.why_no_project(folder) {
            easylabs_core::NoProject::OldProject => NoProject::OldProject,
            easylabs_core::NoProject::Unfinished => NoProject::Unfinished,
            easylabs_core::NoProject::Running => NoProject::Running,
            easylabs_core::NoProject::Unknown => NoProject::Unknown,
        }
    }
}

/// The old project as the core gave it.
fn of_core(old: &OldProject) -> easylabs_core::OldProject {
    easylabs_core::OldProject {
        folder: old.folder.clone(),
        survey: old.survey.clone(),
        plan: old.plan.clone(),
    }
}

/// Reports `progress` to the window and says whether the work goes on.
fn tell(task: &TaskContext, progress: Progress) -> ControlFlow<()> {
    let stage = match progress.stage {
        Stage::Survey => OldProjectStage::Looking,
        Stage::Copy => OldProjectStage::Copying,
        Stage::Convert => OldProjectStage::Converting,
        Stage::Finish => OldProjectStage::Finishing,
    };
    let count = |files: usize| u64::try_from(files).unwrap_or(u64::MAX);
    task.report(
        count(progress.files),
        progress.all_files.map(count),
        Some(stage.note()),
    );
    if task.is_cancelled() {
        ControlFlow::Break(())
    } else {
        ControlFlow::Continue(())
    }
}
