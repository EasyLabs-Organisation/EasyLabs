//! The datasets of a project through `easylabs-data`: the list with the state of each
//! split, taking a file in as a new dataset, holding a part of one back for checking, and
//! the first entries of a split.
//!
//! Every bound comes from the profile in effect ([`data_limits`]); every file is read as a
//! stream, never whole, and every path stays inside the project folder without passing
//! through a link. An import never replaces anything and leaves nothing behind when it
//! fails or is cancelled, except a temporary file another program holds, which it names.

use crate::{
    Core, CoreError, KnownFolders, Project,
    text::{MAX_CODE_BYTES, MAX_SHOWN_BYTES, clean_text},
};
use easylabs_data::{
    AnyManifest, Content, DataError, DataLimits, DatasetRef, EntryContent, HeldOut, HoldOut,
    ImportRequest, MediaLimits, Progress, TRAIN_SPLIT, VALIDATION_SPLIT, file_extension,
};
use easylabs_ir::{DatasetFormat, DatasetManifest, LeftOver, Limits, resolve_in_project};
use std::{ops::ControlFlow, path::Path};

/// Why a step on the datasets of a project failed: a refusal of the core (the project, the
/// approval of the user) or of the dataset itself. Both keep their codes.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum DatasetFailure {
    /// The core refused.
    #[error(transparent)]
    Core(#[from] CoreError),
    /// The dataset or its files refused.
    #[error(transparent)]
    Data(#[from] DataError),
}

impl DatasetFailure {
    /// The stable code.
    pub fn code(&self) -> &str {
        match self {
            Self::Core(error) => error.code(),
            Self::Data(error) => error.code(),
        }
    }

    /// The temporary files that stay after this failure because they could not be removed;
    /// its message names them too. Usually empty.
    pub fn left_over(&self) -> Vec<&LeftOver> {
        match self {
            Self::Core(error) => error.left_over(),
            Self::Data(error) => error.left_over().iter().collect(),
        }
    }
}

impl From<DatasetFailure> for CoreError {
    fn from(failure: DatasetFailure) -> Self {
        match failure {
            DatasetFailure::Core(error) => error,
            DatasetFailure::Data(error) => Self::from(error),
        }
    }
}

/// Whether the file of a split still is what its manifest says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SplitState {
    /// Size and SHA-256 checksum agree with the manifest.
    Verified,
    /// The file is there but is not the file the manifest records. The size is compared
    /// first (`123 bytes`), then the checksum (`sha256 …`): each value says which it is.
    Changed {
        /// What the manifest records.
        expected: String,
        /// What the file has now.
        found: String,
    },
    /// The file is not there.
    Missing,
    /// The file is there and could not be checked to the end: the problem the dataset names, or
    /// one like it, kept the check from it.
    NotChecked,
}

/// A dataset that was taken into a project ([`Core::import_dataset`]) or made from another
/// one ([`Core::hold_out_part`]).
#[derive(Debug, Clone, PartialEq)]
pub struct DatasetImport {
    /// Its manifest.
    pub manifest: DatasetManifest,
    /// What became of the part to hold back, if one was asked for.
    pub held_out: Option<HeldOut>,
    /// The temporary files of the import that could not be removed. The dataset is complete;
    /// [`easylabs_data::remove_left_over`] removes them later. Usually empty.
    pub left_over: Vec<LeftOver>,
}

impl DatasetImport {
    /// The dataset as the core passes it on: its temporary files as [`shown_left_over`].
    fn shown(mut self, folders: &KnownFolders) -> Self {
        for left in &mut self.left_over {
            *left = shown_left_over(left, folders);
        }
        self
    }
}

/// A dataset of a project, as a list shows it.
#[derive(Debug, Clone, PartialEq)]
pub struct DatasetState {
    /// Its manifest inside the project, `data/<name>.json`.
    pub file: String,
    /// The name of the dataset.
    pub name: String,
    /// Its manifest, or why it was refused. A broken manifest is listed, not hidden.
    pub manifest: Result<AnyManifest, DataError>,
    /// The state of each split, in the order of the manifest. Empty for a dataset of media,
    /// which has no splits; its files are checked by [`Core::check_media`] only.
    pub splits: Vec<(String, SplitState)>,
    /// What else the check found, for example an entry that is not valid.
    pub problem: Option<DataError>,
}

/// The most entries of a split a preview shows ([`Core::preview_dataset`]).
pub const MAX_PREVIEW_ITEMS: usize = 256;

/// The most bytes of one entry a preview shows; a longer entry is cut.
pub const MAX_PREVIEW_ITEM_BYTES: usize = 1_024;

/// The first entries of a split.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DatasetSample {
    /// The entries as text: a line of a text file, the object of a JSON Lines file; each
    /// cleaned of characters that steer a terminal or hide text and cut to
    /// [`MAX_PREVIEW_ITEM_BYTES`]. The files themselves are never changed.
    pub items: Vec<String>,
    /// The number of entries of the split, when all of them were read.
    pub total: Option<u64>,
}

/// How many folders deep a file of a media dataset may lie below its source folder: a bound
/// of its own, since the limits of a project name none.
const MAX_MEDIA_DEPTH: usize = 32;

/// The limits for the datasets of a project with the project limits `limits`: a split may
/// be as large as a file read piece by piece, a line as large as a file read as a whole.
pub fn data_limits(limits: &Limits) -> DataLimits {
    DataLimits {
        project: *limits,
        max_file_bytes: limits.files.max_streamed_bytes.max(1),
        max_line_bytes: limits.files.max_file_bytes.max(1),
        max_entries: limits.files.max_streamed_bytes.max(1),
        max_listed: limits.files.max_entries.max(1),
        media: MediaLimits {
            max_files: limits.files.max_entries.max(1),
            max_file_bytes: limits.files.max_streamed_bytes.max(1),
            max_total_bytes: limits.files.max_streamed_bytes.max(1),
            max_source_entries: limits.files.max_entries.max(1),
            max_name_bytes: limits.graph.max_text_bytes.max(1),
            max_label_bytes: limits.graph.max_identifier_bytes.max(1),
            max_depth: MAX_MEDIA_DEPTH,
        },
    }
}

impl Core {
    /// The datasets of `project`, each with the state of its splits.
    ///
    /// Every split file is read to the end once to compare its size and checksum with the
    /// manifest; this takes as long as reading the files, so it belongs in a background
    /// task. A dataset whose manifest is broken is listed with the reason.
    pub fn datasets(&self, project: &Project) -> Result<Vec<DatasetState>, DatasetFailure> {
        self.datasets_cancellable(project, &crate::service::never)
    }

    /// [`Core::datasets`], stopped once `cancelled` says so: then the answer is
    /// [`DataError::Cancelled`].
    pub fn datasets_cancellable(
        &self,
        project: &Project,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<Vec<DatasetState>, DatasetFailure> {
        let folders = self.inside(project);
        self.datasets_in(project, cancelled, &folders)
            .map_err(|error| shown_failure(error, &folders))
    }

    fn datasets_in(
        &self,
        project: &Project,
        cancelled: &dyn Fn() -> bool,
        folders: &KnownFolders,
    ) -> Result<Vec<DatasetState>, DatasetFailure> {
        let project = self.open_project(&project.folder)?;
        let limits = data_limits(&project.limits);
        let list = easylabs_data::list_datasets(&project.folder, &limits)?;
        let mut states = Vec::with_capacity(list.datasets.len());
        for listed in list.datasets {
            if cancelled() {
                return Err(DataError::Cancelled.into());
            }
            let file = easylabs_data::manifest_file(&listed.name);
            let dataset = DatasetRef {
                project: &project.folder,
                name: &listed.name,
            };
            let (splits, problem) = match &listed.manifest {
                Ok(AnyManifest::Text(manifest)) => {
                    split_states(&dataset, manifest, &limits, cancelled)
                }
                Ok(AnyManifest::Media(_)) | Err(_) => (Vec::new(), None),
            };
            if matches!(problem, Some(DataError::Cancelled)) {
                return Err(DataError::Cancelled.into());
            }
            states.push(DatasetState {
                file,
                name: listed.name,
                manifest: listed
                    .manifest
                    .map_err(|error| shown_nested(error, folders)),
                splits,
                problem: problem.map(|error| shown_nested(error, folders)),
            });
        }
        Ok(states)
    }

    /// Takes the text (`.txt`) or JSON Lines (`.jsonl`) file `source` into `project` as the
    /// new dataset `name`: with the one split `train`, or with a part of it held back as the
    /// split `validation` if `hold_out` says so ([`easylabs_data::import_in_parts`]). A file
    /// that cannot be divided is taken in whole, and [`DatasetImport::held_out`] says why.
    ///
    /// The file is read as a stream, once, or three times to divide it; a dataset of that
    /// name is never replaced. `progress` hears how far each reading is and cancels the
    /// import by returning [`ControlFlow::Break`]; then nothing of it is left. A folder open
    /// for reading only is not changed.
    pub fn import_dataset(
        &self,
        project: &Project,
        source: &Path,
        name: &str,
        hold_out: Option<HoldOut>,
        progress: &mut dyn FnMut(Progress) -> ControlFlow<()>,
    ) -> Result<DatasetImport, DatasetFailure> {
        let folders = self.inside(project);
        self.import_dataset_in(project, source, name, hold_out, progress)
            .map(|made| made.shown(&folders))
            .map_err(|error| shown_failure(error, &folders))
    }

    fn import_dataset_in(
        &self,
        project: &Project,
        source: &Path,
        name: &str,
        hold_out: Option<HoldOut>,
        progress: &mut dyn FnMut(Progress) -> ControlFlow<()>,
    ) -> Result<DatasetImport, DatasetFailure> {
        let (project, limits) = self.writable(project)?;
        let format = format_of(source)?;
        let request = ImportRequest {
            source,
            project: &project.folder,
            name,
            split: TRAIN_SPLIT,
            format,
            content: &Content::Any,
        };
        let limits = data_limits(&limits);
        if let Some(hold_out) = hold_out {
            let report = easylabs_data::import_in_parts(&request, &hold_out, &limits, progress)?;
            return Ok(DatasetImport {
                manifest: report.manifest,
                held_out: Some(report.held_out),
                left_over: report.left_over,
            });
        }
        let report = easylabs_data::import_dataset(&request, &limits, progress)?;
        Ok(DatasetImport {
            manifest: report.manifest,
            held_out: None,
            left_over: report.left_over,
        })
    }

    /// Makes the new dataset `name` of the split `train` of `dataset`, with a part of it held
    /// back as the split `validation` ([`easylabs_data::hold_out_part`]). `dataset` stays as
    /// it is; one that has a split `validation` already is refused, since the new dataset
    /// would lack it.
    ///
    /// One that cannot be divided is refused, and no dataset is made, so
    /// [`DatasetImport::held_out`] always names both parts. `progress` works as for
    /// [`Core::import_dataset`].
    pub fn hold_out_part(
        &self,
        project: &Project,
        dataset: &str,
        name: &str,
        hold_out: HoldOut,
        progress: &mut dyn FnMut(Progress) -> ControlFlow<()>,
    ) -> Result<DatasetImport, DatasetFailure> {
        let folders = self.inside(project);
        self.hold_out_part_in(project, dataset, name, hold_out, progress)
            .map(|made| made.shown(&folders))
            .map_err(|error| shown_failure(error, &folders))
    }

    fn hold_out_part_in(
        &self,
        project: &Project,
        dataset: &str,
        name: &str,
        hold_out: HoldOut,
        progress: &mut dyn FnMut(Progress) -> ControlFlow<()>,
    ) -> Result<DatasetImport, DatasetFailure> {
        let (project, limits) = self.writable(project)?;
        let limits = data_limits(&limits);
        let source = DatasetRef {
            project: &project.folder,
            name: dataset,
        };
        let manifest = easylabs_data::load_manifest(&source, &limits)?;
        if manifest
            .splits
            .iter()
            .any(|split| split.name == VALIDATION_SPLIT)
        {
            return Err(CoreError::Invalid {
                what: format!("the dataset \"{dataset}\""),
                reason: format!("it has a part to check with already, \"{VALIDATION_SPLIT}\""),
            }
            .into());
        }
        let report =
            easylabs_data::hold_out_part(&source, TRAIN_SPLIT, name, &hold_out, &limits, progress)?;
        Ok(DatasetImport {
            manifest: report.manifest,
            held_out: Some(report.held_out),
            left_over: report.left_over,
        })
    }

    /// The first `count` entries of the split `split` of the dataset `dataset`, at most
    /// [`MAX_PREVIEW_ITEMS`], each as a preview shows it ([`DatasetSample::items`]).
    ///
    /// The whole file is read once, as a stream, so that a file that changed is refused and
    /// not shown; this belongs in a background task. Only the entries shown are kept, and the
    /// number of entries is known only when the whole split fits into them.
    pub fn preview_dataset(
        &self,
        project: &Project,
        dataset: &str,
        split: &str,
        count: usize,
    ) -> Result<DatasetSample, DatasetFailure> {
        let folders = self.inside(project);
        self.preview_dataset_in(project, dataset, split, count.min(MAX_PREVIEW_ITEMS))
            .map_err(|error| shown_failure(error, &folders))
    }

    fn preview_dataset_in(
        &self,
        project: &Project,
        dataset: &str,
        split: &str,
        count: usize,
    ) -> Result<DatasetSample, DatasetFailure> {
        let project = self.open_project(&project.folder)?;
        let preview = easylabs_data::preview(
            &DatasetRef {
                project: &project.folder,
                name: dataset,
            },
            split,
            &Content::Any,
            count,
            &data_limits(&project.limits),
            &mut |_| ControlFlow::Continue(()),
        )?;
        let items: Vec<String> = preview
            .entries
            .iter()
            .map(|entry| match &entry.content {
                EntryContent::Text(text) => clean_text(text, true, MAX_PREVIEW_ITEM_BYTES),
                EntryContent::Json(object) => clean_text(
                    &serde_json::Value::Object(object.clone()).to_string(),
                    true,
                    MAX_PREVIEW_ITEM_BYTES,
                ),
            })
            .collect();
        let total = preview
            .complete
            .then(|| u64::try_from(items.len()).unwrap_or(u64::MAX));
        Ok(DatasetSample { items, total })
    }
}

/// The format of the file `source` by its ending.
fn format_of(source: &Path) -> Result<DatasetFormat, CoreError> {
    let ending = source
        .extension()
        .and_then(|ending| ending.to_str())
        .map(str::to_ascii_lowercase);
    for format in [DatasetFormat::Text, DatasetFormat::JsonLines] {
        if ending.as_deref() == Some(file_extension(format)) {
            return Ok(format);
        }
    }
    Err(CoreError::Invalid {
        what: "the file to import".to_owned(),
        reason: "only text files (.txt) and JSON Lines files (.jsonl) can be imported".to_owned(),
    })
}

/// Whether a step that reports its progress goes on: until `cancelled` says so.
fn go_on(cancelled: &dyn Fn() -> bool) -> ControlFlow<()> {
    if cancelled() {
        ControlFlow::Break(())
    } else {
        ControlFlow::Continue(())
    }
}

/// The state of each split of `dataset`, each checked by itself, and the first problem the check
/// met that is no state. The check stops with [`DataError::Cancelled`] once `cancelled` says so.
fn split_states(
    dataset: &DatasetRef<'_>,
    manifest: &DatasetManifest,
    limits: &DataLimits,
    cancelled: &dyn Fn() -> bool,
) -> (Vec<(String, SplitState)>, Option<DataError>) {
    let mut states: Vec<(String, SplitState)> = manifest
        .splits
        .iter()
        .map(|split| {
            let missing = resolve_in_project(
                dataset.project,
                &split.file,
                limits.project.graph.max_text_bytes,
            )
            .is_ok_and(|path| path.symlink_metadata().is_err());
            let state = if missing {
                SplitState::Missing
            } else {
                SplitState::NotChecked
            };
            (split.name.clone(), state)
        })
        .collect();
    let checks =
        easylabs_data::check_each_split(dataset, &Content::Any, limits, &mut |_| go_on(cancelled));
    let checks = match checks {
        Ok(checks) => checks,
        Err(error) => return (states, Some(error)),
    };
    let mut problem = None;
    for ((_, state), check) in states.iter_mut().zip(checks) {
        // That a file is gone says its state.
        if *state == SplitState::Missing {
            continue;
        }
        match check {
            Ok(_) => *state = SplitState::Verified,
            Err(DataError::SizeMismatch {
                expected, found, ..
            }) => {
                *state = SplitState::Changed {
                    expected: format!("{expected} bytes"),
                    found: format!("{found} bytes"),
                };
            }
            Err(DataError::ChecksumMismatch {
                expected, found, ..
            }) => {
                *state = SplitState::Changed {
                    expected: format!("sha256 {expected}"),
                    found: format!("sha256 {found}"),
                };
            }
            Err(error) => problem = problem.or(Some(error)),
        }
    }
    (states, problem)
}

/// `error` as the core passes it on: with the folders of `folders` named, cleaned and
/// bounded like every error of the core ([`CoreError::bounded`]). An error of a dataset
/// that does that already is passed on as it is; one that does not becomes
/// [`CoreError::Shortened`] with its code and its whole message, named, cleaned and
/// shortened.
pub(crate) fn shown_failure(error: DatasetFailure, folders: &KnownFolders) -> DatasetFailure {
    match error {
        DatasetFailure::Core(error) => {
            DatasetFailure::Core(error.bounded(MAX_SHOWN_BYTES, folders))
        }
        DatasetFailure::Data(error) => {
            if passes(&error, folders) {
                DatasetFailure::Data(error)
            } else {
                let left_over = error
                    .left_over()
                    .iter()
                    .map(|left| shown_left_over(left, folders))
                    .collect();
                DatasetFailure::Core(CoreError::Shortened {
                    code: clean_text(&folders.name(error.code()), false, MAX_CODE_BYTES),
                    message: clean_text(&folders.name(&error.to_string()), true, MAX_SHOWN_BYTES),
                    node: None,
                    graph_problem: false,
                    left_over,
                })
            }
        }
    }
}

/// `left`, a temporary file that stayed, as the core passes it on: its full path for whoever
/// removes it, and the name and the reason a message shows named, cleaned and shortened.
pub(crate) fn shown_left_over(left: &LeftOver, folders: &KnownFolders) -> LeftOver {
    LeftOver {
        shown: clean_text(&folders.name(&left.shown), true, MAX_SHOWN_BYTES),
        reason: clean_text(&folders.name(&left.reason), true, MAX_SHOWN_BYTES),
        ..left.clone()
    }
}

/// `error`, the problem of one dataset of a list, as the core passes it on: as it is if it
/// [`passes`], otherwise as [`DataError::Unreadable`] whose detail holds its code and its
/// whole message, named, cleaned and shortened.
pub(crate) fn shown_nested(error: DataError, folders: &KnownFolders) -> DataError {
    if passes(&error, folders) {
        return error;
    }
    let code = clean_text(&folders.name(error.code()), false, MAX_CODE_BYTES);
    let room = MAX_SHOWN_BYTES / 2;
    DataError::Unreadable {
        what: "dataset",
        detail: format!(
            "{code}: {}",
            clean_text(&folders.name(&error.to_string()), true, room)
        ),
    }
}

/// Whether `error` may be passed on as it is: its message and code name none of `folders`,
/// hold no character that steers a terminal or hides text, and keep their bounds.
fn passes(error: &DataError, folders: &KnownFolders) -> bool {
    let code = error.code();
    let message = error.to_string();
    code.len() <= MAX_CODE_BYTES
        && clean_text(code, false, MAX_CODE_BYTES) == code
        && message.len() <= MAX_SHOWN_BYTES / 2
        && clean_text(&message, true, MAX_SHOWN_BYTES) == message
        && !folders.reveals(code)
        && !folders.reveals(&message)
}
