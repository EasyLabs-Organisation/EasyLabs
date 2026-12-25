//! Where the datasets of a project live, and how their manifests and files are found
//! without leaving the project folder.
//!
//! Every path inside the project folder is resolved with
//! [`easylabs_ir::resolve_in_project`], which refuses a path that passes through a link or
//! leads out of the folder. The paths this crate names itself follow the strict path rules
//! of `easylabs-ir` ([`easylabs_ir::check_portable_path`]).
//!
//! # Names in upper and lower case
//!
//! A dataset name names one dataset on every system. Names are therefore compared without
//! regard to the case of their letters, which are ASCII ([`check_name`]): on Windows and
//! macOS `data/Poems` and `data/poems` are the same folder, so on Linux they cannot be two
//! datasets either. Every step that takes the name of a dataset refuses it with
//! [`DataError::NameCase`] when `data` holds a manifest, a journal or a folder whose name
//! differs from what the step would use only in case ([`check_spelling`]); a step on an
//! existing dataset needs its name as it is written there. [`list_datasets`] marks names
//! that differ only in case the same way.
//!
//! [`list_datasets`]: crate::list_datasets

use crate::{
    DataError, DataLimits,
    unfinished::{self, State},
};
use easylabs_ir::{
    DatasetFormat, DatasetManifest, DatasetSplit, JsonFile, PathError, SCHEMA_VERSION,
    check_file_identifier, check_portable_path, resolve_in_project,
};
use std::{
    fs, io,
    path::{Path, PathBuf},
};

/// The folder of the project that holds the datasets.
pub const DATA_FOLDER: &str = "data";

/// A dataset of a project: the manifest `data/<name>.json` and its files.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DatasetRef<'a> {
    /// The project folder.
    pub project: &'a Path,
    /// The name of the dataset; an identifier.
    pub name: &'a str,
}

/// The path of the manifest of the dataset `name` inside the project folder.
pub fn manifest_file(name: &str) -> String {
    format!("{DATA_FOLDER}/{name}.json")
}

/// The file extension of a dataset file of `format`.
pub fn file_extension(format: DatasetFormat) -> &'static str {
    match format {
        DatasetFormat::Text => "txt",
        DatasetFormat::JsonLines => "jsonl",
    }
}

/// The path of the file of split `split` of the dataset `name` inside the project folder,
/// as the import and the split write it.
pub fn split_file(name: &str, split: &str, format: DatasetFormat) -> String {
    format!("{DATA_FOLDER}/{name}/{split}.{}", file_extension(format))
}

/// `relative`, a path inside the project folder written with `/`, resolved below `project`
/// with [`resolve_in_project`]: the path may name something that does not exist yet, but no
/// existing part of it is a link, and it does not lead out of the project folder.
///
/// A path that passes through a link or leads out is [`DataError::OutsideProject`]; a
/// project folder that cannot be resolved, or a part that cannot be described, is
/// [`DataError::Io`].
pub(crate) fn resolve(
    project: &Path,
    relative: &str,
    limits: &DataLimits,
) -> Result<PathBuf, DataError> {
    let max_path_bytes = limits.project.graph.max_text_bytes;
    resolve_in_project(project, relative, max_path_bytes).map_err(|error| match error {
        PathError::Root { detail, .. } => DataError::Io {
            path: project.file_name().map_or_else(
                || "the project folder".to_owned(),
                |name| name.to_string_lossy().into_owned(),
            ),
            operation: "resolving the project folder",
            detail,
        },
        PathError::Io { detail, .. } => DataError::Io {
            path: relative.to_owned(),
            operation: "resolving the path",
            detail,
        },
        PathError::Invalid { .. } | PathError::Link { .. } | PathError::Outside { .. } => {
            DataError::OutsideProject {
                path: relative.to_owned(),
            }
        }
        other @ (PathError::Read(_) | PathError::Write(_)) => DataError::Io {
            path: relative.to_owned(),
            operation: "resolving the path",
            detail: other.to_string(),
        },
    })
}

/// Checks a manifest that is about to be written, with the rules of [`DatasetManifest::check`].
pub(crate) fn check_new_manifest(
    manifest: &DatasetManifest,
    limits: &DataLimits,
) -> Result<(), DataError> {
    manifest
        .check(&limits.project)
        .map_err(|error| DataError::request("name", error.to_string()))
}

/// A checksum that only fills a manifest that is checked before its files exist.
fn placeholder_checksum() -> String {
    "0".repeat(64)
}

/// Checks `path`, a path inside the project folder this crate names itself, with the strict
/// path rules of `easylabs-ir` ([`check_portable_path`]).
fn check_own_path(path: &str, limits: &DataLimits) -> Result<(), DataError> {
    check_portable_path(path, limits.project.graph.max_text_bytes).map_err(|fault| {
        DataError::request(
            "name",
            format!("\"{path}\" cannot be a file of the project: {fault}"),
        )
    })
}

/// Checks that `name` can name a dataset: an identifier that can be the name of a file or
/// folder ([`check_file_identifier`]: no device name, no dot at the end), so that
/// `data/<name>.json` follows the strict path rules.
pub(crate) fn check_name(name: &str, limits: &DataLimits) -> Result<(), DataError> {
    check_file_identifier(name, limits.project.graph.max_identifier_bytes).map_err(|fault| {
        DataError::request(
            "name",
            format!("it cannot be the name of a file or folder: {fault}"),
        )
    })?;
    // The folder of such a dataset would be taken for the manifest of another one.
    if strip_ending(name, MANIFEST_ENDING).is_some() {
        return Err(DataError::request(
            "name",
            format!("it ends in \"{MANIFEST_ENDING}\", the ending of a manifest"),
        ));
    }
    check_own_path(&manifest_file(name), limits)
}

/// Checks that `name` can name a dataset and each of `splits` one of its splits, with the
/// files they lead to: the rules of a manifest, and the strict path rules for the files.
pub(crate) fn check_names(
    name: &str,
    splits: &[&str],
    format: DatasetFormat,
    limits: &DataLimits,
) -> Result<(), DataError> {
    check_name(name, limits)?;
    let manifest = DatasetManifest {
        schema_version: SCHEMA_VERSION,
        name: name.to_owned(),
        title: None,
        format,
        vocabulary: Vec::new(),
        classes: Vec::new(),
        splits: splits
            .iter()
            .map(|split| DatasetSplit {
                name: (*split).to_owned(),
                file: split_file(name, split, format),
                sha256: placeholder_checksum(),
                bytes: 0,
            })
            .collect(),
    };
    check_new_manifest(&manifest, limits)?;
    splits
        .iter()
        .try_for_each(|split| check_own_path(&split_file(name, split, format), limits))
}

/// Fails with [`DataError::NotAFile`] unless `path`, the file `relative` of the project,
/// is a regular file.
pub(crate) fn regular_file(path: &Path, relative: &str) -> Result<(), DataError> {
    let metadata = fs::metadata(path)
        .map_err(|error| DataError::io_at(relative, "reading its metadata", &error))?;
    if metadata.is_file() {
        Ok(())
    } else {
        Err(DataError::NotAFile {
            path: relative.to_owned(),
        })
    }
}

/// The path of the file `relative` of the project, resolved with [`resolve`]: inside the
/// project folder, through no link, and a regular file.
pub(crate) fn project_file(
    project: &Path,
    relative: &str,
    limits: &DataLimits,
) -> Result<PathBuf, DataError> {
    let path = resolve(project, relative, limits)?;
    regular_file(&path, relative)?;
    Ok(path)
}

/// Makes sure the folder `relative` of the project exists inside the project folder and is
/// no link, and returns its path and whether it was created.
pub(crate) fn ensure_project_folder(
    project: &Path,
    relative: &str,
    limits: &DataLimits,
) -> Result<(PathBuf, bool), DataError> {
    let path = resolve(project, relative, limits)?;
    let created = match fs::create_dir(&path) {
        Ok(()) => true,
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => false,
        Err(error) => return Err(DataError::io_at(relative, "creating the folder", &error)),
    };
    // What is there now, made by this step or found, is checked again.
    let path = resolve(project, relative, limits)?;
    if path.is_dir() {
        Ok((path, created))
    } else {
        Err(DataError::NotAFolder {
            path: relative.to_owned(),
        })
    }
}

/// `FILE_ATTRIBUTE_REPARSE_POINT`: the entry redirects to something else. Symbolic links
/// and junctions carry it, and so do other kinds of redirection.
#[cfg(windows)]
const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;

/// Whether the entry described by `metadata` is a link of any kind, also a Windows reparse
/// point that is no symbolic link. `metadata` has to come from [`fs::symlink_metadata`],
/// which describes a link and not its target.
pub(crate) fn is_link(metadata: &fs::Metadata) -> bool {
    #[cfg(windows)]
    let redirects = {
        use std::os::windows::fs::MetadataExt;
        metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
    };
    #[cfg(not(windows))]
    let redirects = false;
    metadata.file_type().is_symlink() || redirects
}

/// Whether the entry described by `metadata`, from [`fs::symlink_metadata`], is a regular
/// file and no link of any kind.
pub(crate) fn is_regular(metadata: &fs::Metadata) -> bool {
    metadata.file_type().is_file() && !is_link(metadata)
}

/// Reads the manifest of `dataset` and checks it: its form, its values under the limits of
/// the project (names, and paths that stay inside the project folder), and that it names
/// the dataset its file name says. Whether the files match is checked where they are read.
///
/// The path of the manifest is resolved first: a manifest behind a link, or a link where
/// the manifest should be, is [`DataError::OutsideProject`].
///
/// A name that differs only in case from a dataset, journal or folder in `data` is
/// [`DataError::NameCase`] (see the rule above). Like [`list_datasets`], it tells a stopped
/// import or split ([`DataError::Unfinished`]), one that still runs ([`DataError::StillRuns`])
/// and something else of the name that is no dataset ([`DataError::Foreign`]) from a manifest
/// that is missing or broken.
///
/// [`list_datasets`]: crate::list_datasets
pub fn load_manifest(
    dataset: &DatasetRef<'_>,
    limits: &DataLimits,
) -> Result<DatasetManifest, DataError> {
    check_name(dataset.name, limits)?;
    let state = unfinished::state(dataset.project, dataset.name, limits)?;
    judge(state, dataset, limits)
}

/// [`load_manifest`] without the check of the spelling, for a caller that checked it.
pub(crate) fn read_manifest(
    dataset: &DatasetRef<'_>,
    limits: &DataLimits,
) -> Result<DatasetManifest, DataError> {
    let file = manifest_file(dataset.name);
    check_name(dataset.name, limits)?;
    let path = resolve(dataset.project, &file, limits)?;
    if path.symlink_metadata().is_ok() {
        regular_file(&path, &file)?;
    }
    let refused = |source| DataError::Manifest {
        file: file.clone(),
        source,
    };
    let manifest = match DatasetManifest::load(&path) {
        Ok(manifest) => manifest,
        // A media manifest is no manifest of text; it is named as what it is.
        Err(_) if crate::media::declares_media(&path, limits) => {
            return Err(DataError::NotText {
                dataset: dataset.name.to_owned(),
            });
        }
        Err(error) => return Err(refused(error)),
    };
    manifest.check(&limits.project).map_err(refused)?;
    if manifest.name != dataset.name {
        return Err(DataError::ManifestName {
            file,
            found: manifest.name,
        });
    }
    Ok(manifest)
}

/// One split of a dataset, found and checked to lie inside the project folder.
pub(crate) struct SplitFile {
    /// How the file of the dataset is read.
    pub(crate) format: DatasetFormat,
    /// The split as the manifest states it.
    pub(crate) split: DatasetSplit,
    /// The path of its file, resolved with [`resolve`].
    pub(crate) path: PathBuf,
}

/// Loads the manifest of `dataset` and finds the file of its split `split`.
pub(crate) fn find_split(
    dataset: &DatasetRef<'_>,
    split: &str,
    limits: &DataLimits,
) -> Result<SplitFile, DataError> {
    let manifest = load_manifest(dataset, limits)?;
    let Some(found) = manifest.splits.iter().find(|item| item.name == split) else {
        return Err(DataError::UnknownSplit {
            dataset: dataset.name.to_owned(),
            split: split.to_owned(),
        });
    };
    locate_split(dataset, manifest.format, found, limits)
}

/// Finds the file of `split`, a split of a dataset of `format` whose manifest is already
/// loaded.
pub(crate) fn locate_split(
    dataset: &DatasetRef<'_>,
    format: DatasetFormat,
    split: &DatasetSplit,
    limits: &DataLimits,
) -> Result<SplitFile, DataError> {
    let path = project_file(dataset.project, &split.file, limits)?;
    Ok(SplitFile {
        format,
        split: split.clone(),
        path,
    })
}

/// The names in `data` that belong to the dataset `name`: its manifest, its journal and its
/// folder.
fn own_names(name: &str) -> [String; 3] {
    [
        format!("{name}.json"),
        format!(".{name}.journal"),
        name.to_owned(),
    ]
}

/// The ending of a manifest.
const MANIFEST_ENDING: &str = ".json";
/// The ending of a journal, whose name also starts with a dot.
const JOURNAL_ENDING: &str = ".journal";

/// `text` without `ending`, compared without regard to upper and lower case.
fn strip_ending<'a>(text: &'a str, ending: &str) -> Option<&'a str> {
    let cut = text.len().checked_sub(ending.len())?;
    let rest = text.get(cut..)?;
    if rest.eq_ignore_ascii_case(ending) {
        text.get(..cut)
    } else {
        None
    }
}

/// The name of the dataset the entry `file_name` of `data` belongs to, spelled as in the
/// entry: `.<name>.journal` is its journal, `<name>.json` its manifest, and anything else
/// its folder (or something of the user where its folder would be). Endings count without
/// regard to case, like names. Every entry belongs to exactly one name, because a dataset
/// name cannot end in `.json` ([`check_name`]). Whether the result can name a dataset at
/// all is for [`check_name`] to say.
pub(crate) fn owner_of(file_name: &str) -> &str {
    if let Some(name) = file_name
        .strip_prefix('.')
        .and_then(|rest| strip_ending(rest, JOURNAL_ENDING))
    {
        return name;
    }
    strip_ending(file_name, MANIFEST_ENDING).unwrap_or(file_name)
}

/// Whether the entry `file_name` of `data` takes the dataset name `name` in other upper and
/// lower case: it belongs to the name ([`owner_of`]) without regard to case, but it is not
/// one of the names of the dataset `name` as they are spelled. This is the one place where
/// the rule at the top of this module is decided.
pub(crate) fn takes_in_other_case(name: &str, file_name: &str) -> bool {
    owner_of(file_name).eq_ignore_ascii_case(name)
        && !own_names(name).iter().any(|own| own == file_name)
}

/// What a name, spelled as `dataset` spells it and with its spelling checked, stands for in
/// `data`, given its `state`: the manifest of a finished dataset, checked with
/// [`read_manifest`], or why there is none. Listing the datasets and every step on one
/// dataset judge a name here.
pub(crate) fn judge(
    state: State,
    dataset: &DatasetRef<'_>,
    limits: &DataLimits,
) -> Result<DatasetManifest, DataError> {
    match state {
        State::Missing | State::Finished => read_manifest(dataset, limits),
        State::Unfinished => Err(unfinished::not_finished(
            dataset.project,
            dataset.name,
            limits,
        )),
        State::Foreign(path) => Err(DataError::Foreign { path }),
    }
}

/// Fails with [`DataError::NameCase`] if `data` in `project` holds a file or folder whose name
/// is one of the names of the dataset `name` (its manifest, its journal, its folder) in
/// other upper and lower case ([`takes_in_other_case`]). See the rule at the top of this
/// module.
///
/// The folder is listed once, entry by entry; nothing is kept but the entry at hand.
pub(crate) fn check_spelling(
    project: &Path,
    name: &str,
    limits: &DataLimits,
) -> Result<(), DataError> {
    let folder = resolve(project, DATA_FOLDER, limits)?;
    // Without a data folder no name is taken; a `data` that is no folder is refused where
    // it is used.
    if !folder.is_dir() {
        return Ok(());
    }
    let listing = match fs::read_dir(&folder) {
        Ok(listing) => listing,
        Err(error) if easylabs_ir::nothing_at(&folder, &error) => return Ok(()),
        Err(error) => return Err(DataError::io_at(DATA_FOLDER, "listing the folder", &error)),
    };
    for entry in listing {
        let entry =
            entry.map_err(|error| DataError::io_at(DATA_FOLDER, "listing the folder", &error))?;
        let file_name = entry.file_name();
        let Some(file_name) = file_name.to_str() else {
            continue;
        };
        if takes_in_other_case(name, file_name) {
            return Err(DataError::NameCase {
                name: name.to_owned(),
                path: format!("{DATA_FOLDER}/{file_name}"),
            });
        }
    }
    Ok(())
}
