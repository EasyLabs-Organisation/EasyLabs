//! The datasets of a project that nothing can be computed with and that are not of media: an
//! import or a split of text that was stopped, and a dataset whose description is damaged.
//!
//! Both hold the name of the dataset, so a list that left them out would leave a person with a
//! name that is taken by nothing they can see. Those of media are in
//! [`Core::media_datasets`]. What a stopped step left is removed by
//! [`Core::remove_media_leftovers`], which goes by the journal, whatever was taken in.

use crate::{
    Core, DatasetFailure, KnownFolders, Project, data_limits,
    datasets::{shown_failure, shown_nested},
    media::{existing_limits, is_media},
};
use easylabs_data::{DataError, DatasetRef, UnfinishedStep};

/// The datasets of a project that are there and cannot be used ([`Core::unusable_datasets`]).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct UnusableDatasets {
    /// Those whose description cannot be used, each with the reason, sorted by name.
    pub damaged: Vec<DamagedDataset>,
    /// The names of the imports and splits of text that were stopped before they were done,
    /// sorted. One that still runs, here or in another program, is not among them.
    pub unfinished: Vec<String>,
}

/// A dataset whose description cannot be used.
#[derive(Debug, Clone, PartialEq)]
pub struct DamagedDataset {
    /// Its name.
    pub name: String,
    /// Why it was refused.
    pub problem: DataError,
    /// Whether [`Core::remove_dataset_or_damaged`] can remove it. Not if its description only
    /// cannot be opened right now or is from a newer EasyLabs, and not if a journal nobody can
    /// trust holds its name.
    pub removable: bool,
}

impl Core {
    /// The datasets of `project` that are there and cannot be used, without those of media.
    /// Only manifests and journals are read.
    ///
    /// A folder or file in `data` that is no dataset of EasyLabs is not among them: it
    /// belongs to the user.
    pub fn unusable_datasets(&self, project: &Project) -> Result<UnusableDatasets, DatasetFailure> {
        let folders = self.inside(project);
        self.unusable_datasets_in(project, &folders)
            .map_err(|error| shown_failure(error, &folders))
    }

    fn unusable_datasets_in(
        &self,
        project: &Project,
        folders: &KnownFolders,
    ) -> Result<UnusableDatasets, DatasetFailure> {
        let project = self.open_project(&project.folder)?;
        let limits = data_limits(&project.limits);
        let mut found = UnusableDatasets::default();
        for listed in easylabs_data::list_datasets(&project.folder, &limits)?.datasets {
            let problem = match listed.manifest {
                Ok(_) | Err(DataError::Foreign { .. } | DataError::StillRuns { .. }) => continue,
                Err(DataError::Unfinished { .. }) => {
                    let dataset = DatasetRef {
                        project: &project.folder,
                        name: &listed.name,
                    };
                    let limits = existing_limits(&project, &listed.name);
                    match easylabs_data::unfinished_step(&dataset, &limits) {
                        Ok(UnfinishedStep::Other) => {
                            found.unfinished.push(listed.name);
                            continue;
                        }
                        Ok(UnfinishedStep::Media | UnfinishedStep::Running) => continue,
                        // Nobody knows what the step took in, and nothing can be removed.
                        Err(error) => error,
                    }
                }
                Err(_) if is_media(&project.folder, &listed.name, &project.limits) => continue,
                Err(error) => error,
            };
            found.damaged.push(DamagedDataset {
                name: listed.name,
                removable: problem.is_damaged_manifest(),
                problem: shown_nested(problem, folders),
            });
        }
        Ok(found)
    }
}
