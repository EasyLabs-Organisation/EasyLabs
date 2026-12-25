//! The media datasets of a project through `easylabs-data`: folders of pictures, sounds and
//! videos, taken in, listed, checked, described and removed.
//!
//! Nothing trains on them yet, so a recipe that names one is refused with the reason
//! ([`refuse_media_data`]) instead of a complaint about the form of its manifest.
//!
//! The bounds of an import come from the profile in effect: how many entries a folder may
//! have from [`SafetyProfile::max_media_entries`], everything else from [`data_limits`].
//! Listing keeps the wider bounds the files of the project are read with, and names a dataset
//! beyond them as such. A dataset that is in the project already can always be checked,
//! described and removed, also if it was taken in under a freer profile
//! ([`existing_limits`]). A folder that is open for reading only is never changed.

use crate::{
    Core, CoreError, DatasetFailure, KnownFolders, Project, data_limits,
    datasets::{shown_failure, shown_left_over, shown_nested},
};
use easylabs_data::{
    AnyManifest, DATA_FOLDER, DataError, DataLimits, DatasetRef, MediaCheckReport,
    MediaDescription, MediaImportReport, MediaImportRequest, MediaLabels, MediaManifest, Progress,
    UnfinishedStep,
};
use easylabs_ir::{Limits, SafetyProfile, TrustError, resolve_in_project};
use std::{ops::ControlFlow, path::Path};

/// How many entries of a folder [`Core::inspect_media`] counts at least before it stops, so
/// that it can say how far a folder is beyond what a profile allows.
const COUNTED_ENTRIES: u64 = 100_000;

/// The longest label a dataset in the project may have in bytes, whatever the profile: a label
/// is the name of a folder, which no file system lets be longer.
const FOLDER_NAME_BYTES: usize = 1_024;

/// How a folder is taken in as a media dataset ([`Core::import_media`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MediaImportChoice {
    /// The name of the new dataset.
    pub name: String,
    /// Where the labels of the files come from.
    pub labels: MediaLabels,
    /// How many folders deep the source is looked through, 0 for the files directly in it
    /// only; as deep as the limits allow if none is given, and never deeper.
    pub depth: Option<usize>,
}

/// How much a folder holds and how much of it may be taken in ([`Core::inspect_media`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MediaFolderState {
    /// The files in the folder and the subfolders looked into, whatever they hold.
    pub files: u64,
    /// Everything an import looks at: files, subfolders and links.
    pub entries: u64,
    /// Whether everything was counted; `false` if there is more.
    pub complete: bool,
    /// The most entries the profile in effect lets an import look at; none if it sets no
    /// bound.
    pub most: Option<u64>,
}

/// The media datasets of a project ([`Core::media_datasets`]).
#[derive(Debug, Clone, PartialEq)]
pub struct MediaDatasetList {
    /// The datasets, sorted by name.
    pub datasets: Vec<MediaDatasetState>,
    /// The names of the imports of media that were stopped before they were done. None is
    /// usable; [`Core::remove_media_leftovers`] removes what is left. An import that still
    /// runs, here or in another program, is not among them, and neither is a stopped step on
    /// text.
    pub unfinished: Vec<String>,
}

/// A media dataset of a project, as a list shows it.
#[derive(Debug, Clone, PartialEq)]
pub struct MediaDatasetState {
    /// Its name.
    pub name: String,
    /// Its manifest, or why it was refused. A broken manifest is listed, not hidden. One of a
    /// dataset larger than the profile allows is [`DataError::MediaBeyondLimits`]; such a
    /// dataset can be checked, described and removed all the same.
    pub manifest: Result<MediaManifest, DataError>,
}

impl Core {
    /// The media datasets of `project` and the imports that were stopped. Only manifests are
    /// read; whether the files still are what they say is for [`Core::check_media`].
    pub fn media_datasets(&self, project: &Project) -> Result<MediaDatasetList, DatasetFailure> {
        let folders = self.inside(project);
        self.media_datasets_in(project, &folders)
            .map_err(|error| shown_failure(error, &folders))
    }

    fn media_datasets_in(
        &self,
        project: &Project,
        folders: &KnownFolders,
    ) -> Result<MediaDatasetList, DatasetFailure> {
        let project = self.open_project(&project.folder)?;
        let mut limits = data_limits(&project.limits);
        limits.media.max_label_bytes = limits.media.max_label_bytes.max(FOLDER_NAME_BYTES);
        let mut found = MediaDatasetList {
            datasets: Vec::new(),
            unfinished: Vec::new(),
        };
        for listed in easylabs_data::list_datasets(&project.folder, &limits)?.datasets {
            let manifest = match listed.manifest {
                Ok(AnyManifest::Text(_)) | Err(DataError::StillRuns { .. }) => continue,
                Ok(AnyManifest::Media(manifest)) => Ok(manifest),
                Err(DataError::Unfinished { .. }) => {
                    let step = easylabs_data::unfinished_step(
                        &dataset(&project, &listed.name),
                        &existing_limits(&project, &listed.name),
                    );
                    // Whose journal cannot be trusted is not known, so nothing is claimed.
                    if matches!(step, Ok(UnfinishedStep::Media)) {
                        found.unfinished.push(listed.name);
                    }
                    continue;
                }
                Err(_) if !is_media(&project.folder, &listed.name, &project.limits) => continue,
                Err(error) => Err(shown_nested(error, folders)),
            };
            found.datasets.push(MediaDatasetState {
                name: listed.name,
                manifest,
            });
        }
        Ok(found)
    }

    /// Counts what an import of the folder `source` into `project` would look at, `depth`
    /// folders deep like [`MediaImportChoice::depth`], and says how much the profile in effect
    /// allows. No file is opened and nothing is written. `progress` can cancel it.
    pub fn inspect_media(
        &self,
        project: &Project,
        source: &Path,
        depth: Option<usize>,
        progress: &mut dyn FnMut(Progress) -> ControlFlow<()>,
    ) -> Result<MediaFolderState, DatasetFailure> {
        let folders = self.inside(project);
        self.inspect_media_in(project, source, depth, progress)
            .map_err(|error| shown_failure(error, &folders))
    }

    fn inspect_media_in(
        &self,
        project: &Project,
        source: &Path,
        depth: Option<usize>,
        progress: &mut dyn FnMut(Progress) -> ControlFlow<()>,
    ) -> Result<MediaFolderState, DatasetFailure> {
        let (_, limits, most) = self.media_writable(project, depth)?;
        let counted = most.unwrap_or(0).max(COUNTED_ENTRIES);
        let count = easylabs_data::count_media_folder(source, &limits, counted, progress)?;
        Ok(MediaFolderState {
            files: count.files,
            entries: count.entries,
            complete: count.complete,
            most,
        })
    }

    /// `project` read again, the limits an import of media `depth` folders deep keeps to in
    /// it, and the most entries its profile allows, if it sets a bound.
    fn media_writable(
        &self,
        project: &Project,
        depth: Option<usize>,
    ) -> Result<(Project, DataLimits, Option<u64>), CoreError> {
        let (project, limits) = self.writable(project)?;
        let Some(profile) = project.effective.profile() else {
            return Err(CoreError::Trust(TrustError::ReadOnly));
        };
        let entries = profile.max_media_entries();
        let mut limits = data_limits(&limits);
        limits.media.max_files = entries;
        limits.media.max_source_entries = entries;
        if let Some(depth) = depth {
            limits.media.max_depth = limits.media.max_depth.min(depth);
        }
        let most = (entries < usize::MAX).then(|| u64::try_from(entries).unwrap_or(u64::MAX));
        Ok((project, limits, most))
    }

    /// Takes the pictures, sounds and videos in the folder `source` into `project` as the new
    /// media dataset `choice.name`, as [`easylabs_data::import_media`] describes.
    ///
    /// `progress` hears how far the import is, first while the folder is looked through, then
    /// while the files are copied, and cancels it by returning [`ControlFlow::Break`]; then no
    /// dataset is made. If the program is ended on the way, what is left is among
    /// [`MediaDatasetList::unfinished`].
    pub fn import_media(
        &self,
        project: &Project,
        source: &Path,
        choice: &MediaImportChoice,
        progress: &mut dyn FnMut(Progress) -> ControlFlow<()>,
    ) -> Result<MediaImportReport, DatasetFailure> {
        let folders = self.inside(project);
        self.import_media_in(project, source, choice, progress)
            .map(|mut report| {
                for left in &mut report.left_over {
                    *left = shown_left_over(left, &folders);
                }
                report
            })
            .map_err(|error| shown_failure(error, &folders))
    }

    fn import_media_in(
        &self,
        project: &Project,
        source: &Path,
        choice: &MediaImportChoice,
        progress: &mut dyn FnMut(Progress) -> ControlFlow<()>,
    ) -> Result<MediaImportReport, DatasetFailure> {
        let (project, limits, _) = self.media_writable(project, choice.depth)?;
        let report = easylabs_data::import_media(
            &MediaImportRequest {
                source,
                project: &project.folder,
                name: &choice.name,
                labels: choice.labels,
            },
            &limits,
            progress,
        )?;
        Ok(report)
    }

    /// Checks every file of the media dataset `name` of `project` against its manifest. Every
    /// file is read to its end; `progress` hears how far the check is and can cancel it.
    pub fn check_media(
        &self,
        project: &Project,
        name: &str,
        progress: &mut dyn FnMut(Progress) -> ControlFlow<()>,
    ) -> Result<MediaCheckReport, DatasetFailure> {
        let folders = self.inside(project);
        self.open_project(&project.folder)
            .map_err(DatasetFailure::from)
            .and_then(|project| {
                let limits = existing_limits(&project, name);
                easylabs_data::check_media(&dataset(&project, name), &limits, progress)
                    .map_err(DatasetFailure::from)
            })
            .map_err(|error| shown_failure(error, &folders))
    }

    /// Describes the media dataset `name` of `project`, after checking every file of it as
    /// [`Core::check_media`] does.
    pub fn describe_media(
        &self,
        project: &Project,
        name: &str,
        progress: &mut dyn FnMut(Progress) -> ControlFlow<()>,
    ) -> Result<MediaDescription, DatasetFailure> {
        let folders = self.inside(project);
        self.open_project(&project.folder)
            .map_err(DatasetFailure::from)
            .and_then(|project| {
                let limits = existing_limits(&project, name);
                easylabs_data::describe_media(&dataset(&project, name), &limits, progress)
                    .map_err(DatasetFailure::from)
            })
            .map_err(|error| shown_failure(error, &folders))
    }

    /// Removes the media dataset `name` of `project` with its copies, and returns how many
    /// files that were. The files it was made from stay. If anything in its folder is not
    /// what the import made, nothing is removed.
    pub fn remove_media(&self, project: &Project, name: &str) -> Result<u64, DatasetFailure> {
        let folders = self.inside(project);
        self.writable(project)
            .map_err(DatasetFailure::from)
            .and_then(|(project, _)| {
                let limits = existing_limits(&project, name);
                easylabs_data::remove_media(&dataset(&project, name), &limits)
                    .map_err(DatasetFailure::from)
            })
            .map_err(|error| shown_failure(error, &folders))
    }

    /// Removes what is left of an import called `name` in `project`, and returns how many
    /// files that were: all of an import that was stopped, or the temporary files a finished
    /// one could not remove, whose dataset stays. Only what its journal proves it made is
    /// removed.
    pub fn remove_media_leftovers(
        &self,
        project: &Project,
        name: &str,
    ) -> Result<u64, DatasetFailure> {
        let folders = self.inside(project);
        self.writable(project)
            .map_err(DatasetFailure::from)
            .and_then(|(project, _)| {
                let limits = existing_limits(&project, name);
                let dataset = dataset(&project, name);
                let removed = match easylabs_data::remove_unfinished(&dataset, &limits) {
                    Err(DataError::Exists { .. }) => {
                        easylabs_data::remove_left_over(&dataset, &limits)
                    }
                    done => done,
                };
                removed.map_err(DatasetFailure::from)
            })
            .map_err(|error| shown_failure(error, &folders))
    }
}

/// The dataset `name` of `project`.
fn dataset<'a>(project: &'a Project, name: &'a str) -> DatasetRef<'a> {
    DatasetRef {
        project: &project.folder,
        name,
    }
}

/// The limits of a step on the dataset `name` that is in `project` already, or on what a
/// stopped import left of it.
///
/// The files are on the disk, so how many there are and how large they are is not bounded
/// again: refusing them would leave a dataset nobody can check or remove once the profile
/// became stricter. What has to fit the memory stays bounded: the manifest and the journal may
/// be as long as a list of the datasets reads a manifest, else the limits of the project hold.
pub(crate) fn existing_limits(project: &Project, name: &str) -> DataLimits {
    let mut limits = data_limits(&project.limits);
    let most = limits.media.max_manifest_bytes(&limits.project);
    let is_short = |file: &str| {
        let longest = project.limits.graph.max_text_bytes;
        // A file that is not there is short enough.
        resolve_in_project(&project.folder, file, longest).is_ok_and(|path| {
            !path
                .symlink_metadata()
                .is_ok_and(|found| found.len() > most)
        })
    };
    if is_short(&format!("{DATA_FOLDER}/{name}.json"))
        && is_short(&format!("{DATA_FOLDER}/.{name}.journal"))
    {
        limits.media.max_files = usize::MAX;
        limits.media.max_file_bytes = u64::MAX;
        limits.media.max_total_bytes = u64::MAX;
        limits.media.max_label_bytes = limits.media.max_label_bytes.max(FOLDER_NAME_BYTES);
    }
    limits
}

/// Whether the manifest of the dataset `name` in the folder `project` says that it holds
/// media, also if it is broken otherwise or larger than `limits` allow.
pub(crate) fn is_media(project: &Path, name: &str, limits: &Limits) -> bool {
    let dataset = DatasetRef { project, name };
    let mut limits = data_limits(limits);
    limits.media.max_files = limits
        .media
        .max_files
        .max(SafetyProfile::Standard.max_media_entries());
    matches!(
        easylabs_data::load_manifest(&dataset, &limits),
        Err(DataError::NotText { .. })
    )
}

/// Refuses the dataset manifest `file` of the folder `project` if it is that of a media
/// dataset, as [`DataError::NotText`]: nothing computes with media yet. Everything else
/// passes; whoever reads the manifest judges it.
pub(crate) fn refuse_media_data(
    project: &Path,
    file: &str,
    limits: &Limits,
) -> Result<(), CoreError> {
    let name = file
        .strip_prefix(DATA_FOLDER)
        .and_then(|rest| rest.strip_prefix('/'))
        .and_then(|rest| rest.strip_suffix(".json"));
    match name {
        Some(name) if is_media(project, name, limits) => Err(DataError::NotText {
            dataset: name.to_owned(),
        }
        .into()),
        _ => Ok(()),
    }
}
