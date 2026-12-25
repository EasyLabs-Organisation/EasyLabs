//! Groups of runs that differ only in their seed.
//!
//! The core makes a group from a recipe file, the window has a recipe that may be changed
//! since it was read. A recipe the project has as a file is used from there; any other is
//! written to a file beside the groups first (`groups/recipe-<number>.recipe`), and goes
//! again if no group was made from it.

use crate::{
    LiveCore,
    convert::{failure, run_summary},
    jobs::follow,
    shown::Shown,
};
use easylabs_core::{CoreError, GROUPS_FOLDER, Project, RunOptions, RunState, SeedGroup};
use easylabs_ir::{
    JsonFile, OwnFile, OwnRemoval, Recipe, RetryLimits, TrustError, WriteError, WriteOptions,
    remove_own, resolve_in_project, write_atomic,
};
use easylabs_workbench::{
    CoreFailure, JobKind, ProjectInfo, SeedGroupId, SeedGroupInfo, SeedGroupRun, SeedMember,
    TaskContext, WbError,
};
use std::{fs, io, path::PathBuf};

/// How many names for the recipe file of a group are tried.
const NAME_TRIES: usize = 1000;

/// The recipe file a group is made from.
struct RecipeFile {
    /// Its path inside the project.
    relative: String,
    /// The file on disk, if it was written for this group.
    made: Option<(PathBuf, OwnFile)>,
}

/// `recipe` without its seed, which does not count for a group.
fn without_seed(recipe: &Recipe) -> Recipe {
    Recipe {
        seed: 0,
        ..recipe.clone()
    }
}

/// The group as the window sees it.
fn group_info(group: &SeedGroup, shown: &Shown) -> SeedGroupInfo {
    SeedGroupInfo {
        group: SeedGroupId::new(&group.group_id),
        graph: group.graph.clone(),
        steps: group.steps,
        members: group
            .members
            .iter()
            .map(|member| SeedMember {
                seed: member.seed,
                run: member.run.as_ref().map(|run| {
                    run_summary(run, Some(group.graph.clone()), Some(member.seed), shown)
                }),
                finished: member
                    .run
                    .as_ref()
                    .is_some_and(|run| run.state == RunState::Finished),
            })
            .collect(),
    }
}

impl LiveCore {
    /// Reads seeds as a person writes them.
    pub(crate) fn seeds(&self, text: &str) -> Result<Vec<u64>, CoreFailure> {
        easylabs_core::parse_seeds(text)
            .map_err(|error| failure(&CoreError::from(error), &self.shown))
    }

    /// Makes a group of `recipe` with `seeds`. A call that fails, or whose task was
    /// cancelled before the group was made, leaves nothing in the project.
    pub(crate) fn make_group(
        &self,
        project: &ProjectInfo,
        recipe: &Recipe,
        seeds: &[u64],
        task: &TaskContext,
    ) -> Result<SeedGroupInfo, CoreFailure> {
        let opened = self.open_for(&project.folder, task)?;
        let before = self.core.seed_groups(&opened).ok();
        let file = self
            .recipe_file(&opened, recipe)
            .map_err(|error| self.fail(&error, &opened.folder))?;
        let made: Result<SeedGroup, CoreFailure> = if task.is_cancelled() {
            Err(WbError::Cancelled.into())
        } else {
            self.core
                .create_seed_group(&opened, &file.relative, seeds)
                .map_err(|error| {
                    self.left
                        .note(error.left_over(), &self.inside(&opened.folder));
                    self.fail(&error, &opened.folder)
                })
        };
        let shown = self.inside(&opened.folder);
        match made {
            Ok(group) => {
                self.left.note(&group.left_over, &shown);
                Ok(group_info(&group, &shown))
            }
            Err(failure) => {
                // A group file that was written all the same names its recipe: then the recipe
                // stays.
                if before.is_some() && before == self.core.seed_groups(&opened).ok() {
                    take_back(file);
                }
                Err(failure)
            }
        }
    }

    /// A file of the project that holds `recipe`, but for its seed: one it has, or a new one.
    fn recipe_file(&self, opened: &Project, recipe: &Recipe) -> Result<RecipeFile, CoreError> {
        opened.effective.profile().ok_or(TrustError::ReadOnly)?;
        let wanted = without_seed(recipe);
        let known = opened.recipes.iter().find(|file| {
            self.core
                .load_recipe(opened, file)
                .is_ok_and(|known| without_seed(&known) == wanted)
        });
        if let Some(relative) = known {
            return Ok(RecipeFile {
                relative: relative.clone(),
                made: None,
            });
        }
        let bytes = recipe.to_json()?;
        let most = opened.limits.graph.max_text_bytes;
        let folder = resolve_in_project(&opened.folder, GROUPS_FOLDER, most)?;
        if let Err(error) = fs::create_dir(&folder)
            && error.kind() != io::ErrorKind::AlreadyExists
        {
            return Err(CoreError::Io {
                operation: "creating the folder",
                path: GROUPS_FOLDER.to_owned(),
                detail: error.to_string(),
            });
        }
        for number in 1..=NAME_TRIES {
            let relative = format!("{GROUPS_FOLDER}/recipe-{number}.recipe");
            let path = resolve_in_project(&opened.folder, &relative, most)?;
            if path.symlink_metadata().is_ok() {
                continue;
            }
            let shown = self.inside(&opened.folder);
            match write_atomic(&path, &bytes, WriteOptions { overwrite: false }) {
                Ok(written) => {
                    let left = written.left_over.map(|left| left.beside(&relative));
                    self.left.note(&left, &shown);
                    // Without its identity the file could not be told from another one, so it
                    // would stay: a recipe nothing names, which does no harm.
                    let made = OwnFile::of_name(&path).ok().map(|own| (path, own));
                    return Ok(RecipeFile { relative, made });
                }
                // Another program took the name meanwhile.
                Err(error @ WriteError::Exists { .. }) => {
                    let left = error.left_over().cloned();
                    self.left
                        .note(&left.map(|left| left.beside(&relative)), &shown);
                }
                Err(error) => return Err(error.into()),
            }
        }
        Err(CoreError::Io {
            operation: "finding a free name for a recipe in",
            path: GROUPS_FOLDER.to_owned(),
            detail: "every name tried is taken".to_owned(),
        })
    }

    /// Starts or continues the next run of `group`.
    pub(crate) fn next_group_run(
        &self,
        project: &ProjectInfo,
        group: &SeedGroupId,
        options: RunOptions,
    ) -> Result<Option<SeedGroupRun>, CoreFailure> {
        let opened = self.open(&project.folder)?;
        let next = self
            .core
            .next_seed_group_run(&opened, group.as_str(), options)
            .map_err(|error| self.fail(&error, &opened.folder))?;
        Ok(next.map(|(seed, handle)| SeedGroupRun {
            seed,
            ticket: follow(
                handle,
                JobKind::Run,
                &self.board,
                &self.left,
                self.inside(&opened.folder),
            ),
        }))
    }

    /// The names of the groups of the project, sorted.
    pub(crate) fn group_names(
        &self,
        project: &ProjectInfo,
        task: &TaskContext,
    ) -> Result<Vec<SeedGroupId>, CoreFailure> {
        let opened = self.open_for(&project.folder, task)?;
        let groups = self
            .core
            .seed_groups(&opened)
            .map_err(|error| self.fail(&error, &opened.folder))?;
        if task.is_cancelled() {
            return Err(WbError::Cancelled.into());
        }
        Ok(groups.into_iter().map(SeedGroupId::new).collect())
    }

    /// Everything about one group.
    pub(crate) fn group(
        &self,
        project: &ProjectInfo,
        group: &SeedGroupId,
        task: &TaskContext,
    ) -> Result<SeedGroupInfo, CoreFailure> {
        let opened = self.open_for(&project.folder, task)?;
        let read = self
            .core
            .seed_group(&opened, group.as_str())
            .map_err(|error| self.fail(&error, &opened.folder))?;
        if task.is_cancelled() {
            return Err(WbError::Cancelled.into());
        }
        Ok(group_info(&read, &self.inside(&opened.folder)))
    }
}

/// Removes the recipe file again that was written for a group which was not made, and the
/// folder of the groups if nothing else is in it.
fn take_back(file: RecipeFile) {
    let Some((path, own)) = file.made else {
        return;
    };
    let removed = remove_own(&path, own, &RetryLimits::default());
    if matches!(removed, Ok(OwnRemoval::Removed | OwnRemoval::Gone))
        && let Some(folder) = path.parent()
    {
        // Refused by the system while anything is in the folder.
        let _ = fs::remove_dir(folder);
    }
}
