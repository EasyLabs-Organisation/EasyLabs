//! Removing a dataset of text from a project, and what in the project uses it.
//!
//! A run keeps copies of its recipe, its graph and the description of its data, so it stays
//! readable without the dataset: its curves, its model, what it says. Two things read the data
//! itself again: going on with a run that is not done, and measuring a model on the data. And
//! a recipe names the dataset it trains on. [`Core::dataset_use`] says which of these there
//! are, so that a person decides knowing them. [`Core::remove_dataset`] refuses only while a
//! run computes with the data: taking them away then would break work that goes on.

use crate::{
    Core, CoreError, DatasetFailure, Left, Project, RunState, datasets::shown_failure,
    media::existing_limits, run_folder, runs, seed_group,
};
use easylabs_data::{DATA_FOLDER, DataError, DataLimits, DatasetRef, manifest_file};
use easylabs_ir::{DatasetManifest, JsonFile as _, Recipe, read_in_project};

/// What in a project uses a dataset of text ([`Core::dataset_use`]). The runs are in the order
/// of their names, the oldest first.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DatasetUse {
    /// The runs, and the groups of runs, that compute with it now: here, in another program
    /// or on another machine. As long as there is one, the dataset is not removed.
    pub running: Vec<String>,
    /// The runs that are not done and could go on, and the groups in which a run is still to be
    /// made. Without the dataset they cannot go on.
    pub unfinished: Vec<String>,
    /// The runs that are done. They stay as they are; only measuring their models on these
    /// data needs the dataset.
    pub finished: Vec<String>,
    /// The recipe files that name it, `recipes/<name>.json`.
    pub recipes: Vec<String>,
    /// The files its description names outside of its own folder. No import put them there, so
    /// they stay when the dataset is removed.
    pub kept: Vec<String>,
}

/// What [`Core::remove_dataset`] did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DatasetRemoval {
    /// How many files were removed, the description of the dataset included; 0 if there was no
    /// dataset of this name.
    pub files: u64,
    /// What used the dataset, as [`Core::dataset_use`] told it right before.
    pub used: DatasetUse,
}

impl Core {
    /// What in `project` uses the dataset of text `name`, also if its description is damaged; then
    /// nobody knows which files it named elsewhere. Nothing is changed. The runs that use it are
    /// read, which takes its time with many long ones: once `cancelled` says so, the answer is
    /// [`DataError::Cancelled`].
    pub fn dataset_use(
        &self,
        project: &Project,
        name: &str,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<DatasetUse, DatasetFailure> {
        let folders = self.inside(project);
        self.open_project(&project.folder)
            .map_err(DatasetFailure::from)
            .and_then(|project| {
                let limits = removal_limits(&project, name);
                let kept = match easylabs_data::load_manifest(&dataset(&project, name), &limits) {
                    Ok(manifest) => files_elsewhere(name, &manifest),
                    // Runs and recipes name it all the same.
                    Err(error) if error.is_damaged_manifest() => Vec::new(),
                    Err(error) => return Err(error.into()),
                };
                let used = self.users_of(&project, name, cancelled)?;
                Ok(DatasetUse { kept, ..used })
            })
            .map_err(|error| shown_failure(error, &folders))
    }

    /// Removes the dataset of text `name` from `project` with its files. The file it was taken
    /// from, every run with its results, every recipe and every other dataset stay.
    ///
    /// While a run computes with it, here, in another program or on another machine, nothing
    /// is removed ([`CoreError::DatasetInUse`]), and neither if anything in its folder is not
    /// what the import made ([`DataError::NotOwnFile`]). A removal that is ended in between
    /// leaves the dataset whole, or what [`Core::remove_media_leftovers`] removes.
    pub fn remove_dataset(
        &self,
        project: &Project,
        name: &str,
    ) -> Result<DatasetRemoval, DatasetFailure> {
        self.remove_dataset_by(project, name, easylabs_data::remove_dataset)
    }

    /// Removes the dataset of text `name` as [`Core::remove_dataset`] does, and also if its
    /// description is damaged. Nobody can check then whether its files were changed, so ask the
    /// person first in words that say so. What no import names so stays, and keeps the whole
    /// dataset ([`DataError::NotOwnFile`]).
    pub fn remove_dataset_or_damaged(
        &self,
        project: &Project,
        name: &str,
    ) -> Result<DatasetRemoval, DatasetFailure> {
        self.remove_dataset_by(project, name, easylabs_data::remove_dataset_or_damaged)
    }

    /// Removes the dataset `name` with `remove`, unless a run computes with it.
    fn remove_dataset_by(
        &self,
        project: &Project,
        name: &str,
        remove: fn(&DatasetRef<'_>, &DataLimits) -> Result<u64, DataError>,
    ) -> Result<DatasetRemoval, DatasetFailure> {
        let folders = self.inside(project);
        self.writable(project)
            .map_err(DatasetFailure::from)
            .and_then(|(project, _)| {
                let limits = removal_limits(&project, name);
                let dataset = dataset(&project, name);
                let mut used = self.users_of(&project, name, &crate::service::never)?;
                if let Some(run) = used.running.first() {
                    return Err(CoreError::DatasetInUse {
                        dataset: name.to_owned(),
                        run: run.clone(),
                    }
                    .into());
                }
                // What is to be said of one that cannot be read is up to the removal.
                if let Ok(manifest) = easylabs_data::load_manifest(&dataset, &limits) {
                    used.kept = files_elsewhere(name, &manifest);
                }
                let files = remove(&dataset, &limits)?;
                Ok(DatasetRemoval { files, used })
            })
            .map_err(|error| shown_failure(error, &folders))
    }

    /// The runs, groups and recipes of `project` that use the dataset `name`.
    fn users_of(
        &self,
        project: &Project,
        name: &str,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<DatasetUse, DatasetFailure> {
        let go_on = || {
            if cancelled() {
                Err(DataError::Cancelled)
            } else {
                Ok(())
            }
        };
        let mut used = DatasetUse::default();
        for run_id in runs::run_names(&project.folder, &project.limits)? {
            go_on()?;
            match self.use_by_run(project, &run_id, name)? {
                Some(UseByRun::Running) => used.running.push(run_id),
                Some(UseByRun::Unfinished) => used.unfinished.push(run_id),
                Some(UseByRun::Finished) => used.finished.push(run_id),
                None => {}
            }
        }
        for group in seed_group::groups_at_a_glance(project)? {
            go_on()?;
            if !names_dataset(&group.data, name) {
                continue;
            }
            if group.busy {
                used.running.push(group.group_id);
            } else if group.waiting {
                used.unfinished.push(group.group_id);
            }
        }
        for file in &project.recipes {
            go_on()?;
            // A recipe that cannot be read trains nothing.
            let recipe = self.load_recipe(project, file);
            if recipe.is_ok_and(|recipe| names_dataset(&recipe.data, name)) {
                used.recipes.push(file.clone());
            }
        }
        Ok(used)
    }

    /// What the run `run_id` of `project` does with the dataset `name`; none if it does nothing
    /// with it.
    fn use_by_run(
        &self,
        project: &Project,
        run_id: &str,
        name: &str,
    ) -> Result<Option<UseByRun>, CoreError> {
        let held = run_folder::in_use(&project.folder, run_id, &project.limits)?;
        match run_names_dataset(project, run_id, name) {
            Some(true) => {}
            // A job that is just making its run has not written its copies yet, so nobody can
            // say what it is going to read.
            None if held => return Ok(Some(UseByRun::Running)),
            Some(false) | None => return Ok(None),
        }
        let summary = runs::summary(project, run_id, &self.config().hardware);
        let state = summary.as_ref().map(|summary| summary.state);
        let elsewhere = summary
            .and_then(|summary| summary.remote)
            .is_some_and(|place| place.left == Left::Run);
        let running = held || elsewhere || state == Some(RunState::Running);
        Ok(match state {
            // Whoever looks at a run that is done, to export it for example, may hold its lock.
            Some(RunState::Finished) => Some(UseByRun::Finished),
            _ if running => Some(UseByRun::Running),
            // Nothing goes on from a damaged run, and a folder without a run holds nothing.
            Some(RunState::Damaged) | None => None,
            Some(_) => Some(UseByRun::Unfinished),
        })
    }
}

/// What a run does with a dataset.
enum UseByRun {
    /// It computes with it now, or may do so.
    Running,
    /// It could go on with it.
    Unfinished,
    /// It is done.
    Finished,
}

/// The dataset `name` of `project`.
fn dataset<'a>(project: &'a Project, name: &'a str) -> DatasetRef<'a> {
    DatasetRef {
        project: &project.folder,
        name,
    }
}

/// The limits the dataset `name` of `project` is removed with. Its files are there already and
/// are only read to compare them with their checksums, so their size is not bounded: a dataset
/// that was taken in under a freer profile could not be removed otherwise.
fn removal_limits(project: &Project, name: &str) -> DataLimits {
    let mut limits = existing_limits(project, name);
    limits.project.files.max_streamed_bytes = u64::MAX;
    limits.max_file_bytes = u64::MAX;
    limits
}

/// Whether `data`, the description of a dataset a recipe names, is that of the dataset `name`.
/// Names that differ only in case are one dataset on every system.
fn names_dataset(data: &str, name: &str) -> bool {
    data.eq_ignore_ascii_case(&manifest_file(name))
}

/// Whether `file`, a path inside the project folder, is in the folder of the dataset `name`.
fn is_in_folder(file: &str, name: &str) -> bool {
    let folder = format!("{DATA_FOLDER}/{name}/");
    file.get(..folder.len())
        .is_some_and(|start| start.eq_ignore_ascii_case(&folder))
}

/// The files `manifest`, the description of the dataset `name`, names outside of its folder.
fn files_elsewhere(name: &str, manifest: &DatasetManifest) -> Vec<String> {
    let files = manifest.splits.iter().map(|split| &split.file);
    files
        .filter(|file| !is_in_folder(file, name))
        .cloned()
        .collect()
}

/// Whether the copies in the folder of the run `run_id` name the dataset `name`: its recipe by
/// its description, or the copy of the description by a file in its folder. None if neither
/// copy can be read.
fn run_names_dataset(project: &Project, run_id: &str, name: &str) -> Option<bool> {
    let read = |file: &str| {
        read_in_project(
            &project.folder,
            &format!("{}/{file}", run_folder::run_folder(run_id)),
            project.limits.graph.max_text_bytes,
            crate::project_write::json_bytes(&project.limits),
        )
        .ok()
    };
    let recipe = read("recipe.json").and_then(|bytes| Recipe::from_json(&bytes).ok());
    let data = read("dataset.json").and_then(|bytes| DatasetManifest::from_json(&bytes).ok());
    if recipe.is_none() && data.is_none() {
        return None;
    }
    let by_recipe = recipe.is_some_and(|recipe| names_dataset(&recipe.data, name));
    let by_file = || {
        data.is_some_and(|data| {
            let mut files = data.splits.iter();
            files.any(|split| is_in_folder(&split.file, name))
        })
    };
    Some(by_recipe || by_file())
}
