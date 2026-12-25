//! Writing the recipe files of a project, `recipes/<name>.json`.

use crate::{Core, CoreError, GraphBase, Project, project_write::name_in, saved_file::NamedFile};
use easylabs_ir::{JsonFile, LeftOver, Recipe};

/// The folder of a project that holds its recipes.
pub const RECIPES_FOLDER: &str = "recipes";

/// The end of the name of a recipe file.
pub(crate) const RECIPE_SUFFIX: &str = ".json";

/// A recipe that was saved.
#[derive(Debug, Clone, PartialEq)]
pub struct RecipeSaved {
    /// What identifies the content of the recipe file now, for the next save.
    pub fingerprint: String,
    /// The temporary file of the write that could not be removed, if one stays.
    /// [`easylabs_ir::remove_left_over`] removes it later.
    pub left_over: Option<LeftOver>,
}

impl Core {
    /// Writes `recipe` to the recipe file `relative` of `project`, `recipes/<name>.json`.
    ///
    /// The project has to be approved by the user, as for [`Core::save_graph`]. The values
    /// of the recipe are not checked: also unfinished work can be saved, and the start of a
    /// run checks every value again. The file is written in one step, so a reader sees the
    /// old or the new recipe, never a part.
    ///
    /// `base` says what the recipe was made from ([`Recipe::fingerprint`] of what was read).
    /// A file that someone else changed or made meanwhile is not replaced
    /// ([`CoreError::RecipeChanged`]); one that already holds `recipe` is no conflict.
    ///
    /// [`Recipe::fingerprint`]: easylabs_ir::JsonFile::fingerprint
    pub fn save_recipe(
        &self,
        project: &Project,
        relative: &str,
        recipe: &Recipe,
        base: &GraphBase,
    ) -> Result<RecipeSaved, CoreError> {
        self.save_recipe_in(project, relative, recipe, base)
            .map_err(self.within(project))
    }

    fn save_recipe_in(
        &self,
        project: &Project,
        relative: &str,
        recipe: &Recipe,
        base: &GraphBase,
    ) -> Result<RecipeSaved, CoreError> {
        let (project, limits) = self.writable(project)?;
        name_in(relative, RECIPES_FOLDER, RECIPE_SUFFIX, &limits)?;
        let file = NamedFile {
            root: &project.folder,
            folder: RECIPES_FOLDER,
            relative,
            limits: &limits,
            identity: |bytes| Ok(Recipe::from_json(bytes)?.fingerprint()?),
        };
        let (fingerprint, left_over) =
            file.save(&recipe.to_json()?, base, || CoreError::RecipeChanged {
                file: relative.to_owned(),
            })?;
        Ok(RecipeSaved {
            fingerprint,
            left_over,
        })
    }
}
