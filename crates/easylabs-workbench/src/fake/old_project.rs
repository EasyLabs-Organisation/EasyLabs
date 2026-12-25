//! Old projects that are taken over, in [`FakeCore`]. It reads no file and writes none.

use super::{
    FakeCore, agents::FakeAgents, core_impl::project_limits, planned::offered, state::FakeProject,
};
use crate::{
    CoreFailure, CoreMethod, Migration, NewFolder, NoProject, OldProject, OldProjectStage,
    OldProjectTaken, ProjectInfo, TaskContext, WbError,
};
use easylabs_ir::{EffectiveProfile, ProjectFile, ProjectTrust};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

/// What [`FakeCore`] knows of old projects. By default none is offered.
///
/// - Nothing recognized, no room, any other failure: [`FakeCore::set_failure`].
/// - Loading: [`FakeCore::hold`] with [`CoreMethod::LookAtOldProject`] or
///   [`CoreMethod::TakeOverProject`]. A take-over that is held reported the first of its files
///   as copied.
/// - Stopped part way: a take-over that is cancelled or fails leaves the new folder
///   [`NewFolder::Unfinished`], and the next one goes on there.
#[derive(Debug, Clone, Default)]
pub struct FakeOldProject {
    /// What is in the old folder, whichever is chosen.
    pub found: Option<OldProject>,
    /// What a take-over does with it.
    pub migration: Option<Migration>,
    /// What a folder is that does not open as a project.
    pub no_project: Option<NoProject>,
    /// The new folders that hold a take-over that stopped.
    pub unfinished: Vec<PathBuf>,
    /// The folders the new project cannot go into, and why.
    pub refused: Vec<(PathBuf, CoreFailure)>,
    /// The old folders looked at, in order.
    pub looked_at: Vec<PathBuf>,
    /// The take-overs asked for, in order: the old folder, the new one and the name.
    pub taken: Vec<(PathBuf, PathBuf, String)>,
}

impl FakeCore {
    pub(super) fn answer_look_at_old_project(
        &self,
        folder: &Path,
        task: &TaskContext,
    ) -> Result<OldProject, CoreFailure> {
        self.planned().old_project.looked_at.push(folder.into());
        task.report(0, None, Some(OldProjectStage::Looking.note()));
        self.enter(CoreMethod::LookAtOldProject, Some(task))?;
        let found = self.planned().old_project.found.clone();
        let found = offered(found, CoreMethod::LookAtOldProject)?;
        Ok(OldProject {
            folder: folder.into(),
            ..found
        })
    }

    pub(super) fn answer_check_new_folder(&self, new: &Path) -> Result<NewFolder, CoreFailure> {
        self.enter(CoreMethod::CheckNewFolder, None)?;
        let known = &self.planned().old_project;
        if let Some((_, why)) = known.refused.iter().find(|(folder, _)| folder == new) {
            return Err(why.clone());
        }
        let state = if known.unfinished.iter().any(|folder| folder == new) {
            NewFolder::Unfinished
        } else {
            NewFolder::Free
        };
        let set = known.found.as_ref().map(|_| state);
        offered(set, CoreMethod::CheckNewFolder)
    }

    pub(super) fn answer_take_over_project(
        &self,
        old: &OldProject,
        new: &Path,
        name: &str,
        task: &TaskContext,
    ) -> Result<OldProjectTaken, CoreFailure> {
        let asked = (old.folder.clone(), new.to_path_buf(), name.to_owned());
        self.planned().old_project.taken.push(asked);
        let total = u64::try_from(old.plan.files).ok();
        task.report(1, total, Some(OldProjectStage::Copying.note()));
        let entered = self.enter(CoreMethod::TakeOverProject, Some(task));
        let mut planned = self.planned();
        planned.old_project.unfinished.retain(|known| known != new);
        if let Err(failure) = entered {
            planned.old_project.unfinished.push(new.to_path_buf());
            return Err(failure);
        }
        let migration = planned.old_project.migration.clone();
        drop(planned);
        let migration = offered(migration, CoreMethod::TakeOverProject)?;
        let project = self.add_foreign_project(new, name)?;
        Ok(OldProjectTaken { migration, project })
    }

    pub(super) fn answer_why_no_project(&self) -> Result<NoProject, CoreFailure> {
        self.enter(CoreMethod::WhyNoProject, None)?;
        let known = self.planned().old_project.no_project;
        offered(known, CoreMethod::WhyNoProject)
    }

    /// Adds the project `name` in `folder` with the graphs and recipes of the fake, open for
    /// reading only.
    fn add_foreign_project(&self, folder: &Path, name: &str) -> Result<ProjectInfo, CoreFailure> {
        let file = ProjectFile::new(name.to_owned());
        let profile = EffectiveProfile::decide(file.safety_profile, ProjectTrust::ReadOnly);
        let info = ProjectInfo {
            folder: folder.into(),
            file,
            profile,
            limits: project_limits(&profile, &self.setup.hardware),
            graphs: self.setup.graphs.keys().cloned().collect(),
            recipes: self.setup.recipes.keys().cloned().collect(),
        };
        let project = FakeProject {
            info: info.clone(),
            profile,
            graphs: self.setup.graphs.clone(),
            recipes: self.setup.recipes.clone(),
            layouts: BTreeMap::new(),
            variants: Vec::new(),
            edited: Vec::new(),
            blocks_mark: 0,
            datasets: self.setup.datasets.clone(),
            runs: BTreeMap::new(),
            agents: FakeAgents::default(),
        };
        let mut state = self.lock();
        if state.projects.contains_key(folder) {
            return Err(WbError::AlreadyExists {
                what: "project",
                name: folder.display().to_string(),
            }
            .into());
        }
        state.projects.insert(folder.into(), project);
        Ok(info)
    }
}
