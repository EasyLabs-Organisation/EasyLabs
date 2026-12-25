//! Listing the datasets of a project and showing the first entries of one.

use crate::{
    Content, DataError, DataLimits, DatasetRef, Entry,
    content::EntryChecker,
    dataset::{DATA_FOLDER, check_name, find_split, owner_of, resolve, takes_in_other_case},
    media::{AnyManifest, judge_any},
    progress::{ProgressFn, Stage},
    scan::{self, Expected, Source},
    unfinished::{State, state_as_spelled},
};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
};

/// The datasets of a project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DatasetList {
    /// The datasets by name, at most `limits.project.files.max_entries`.
    pub datasets: Vec<DatasetListing>,
    /// Whether there are more than are listed.
    pub more: bool,
}

/// One dataset of a project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DatasetListing {
    /// The name of the dataset.
    pub name: String,
    /// Its manifest, of text or of media, or why it was refused. A broken manifest is listed,
    /// not hidden.
    pub manifest: Result<AnyManifest, DataError>,
}

/// Lists the datasets of `project`: every name that an entry of `data` belongs to (its
/// manifest `<name>.json`, its journal `.<name>.journal`, or anything named `<name>`; the
/// endings count without regard to case) and that can name a dataset, sorted by name, at
/// most `limits.project.files.max_entries`. Each is judged as [`load_manifest`] judges it, or
/// for a media dataset [`load_media_manifest`](crate::load_media_manifest), for the same
/// state of `data` with the same result: names that differ only in upper and lower case
/// from an entry of another name are [`DataError::NameCase`], also when that other name is
/// not among those listed; a journal without a manifest is [`DataError::Unfinished`] (an
/// import or a split of that name was stopped); a folder or file of the name without either
/// is [`DataError::Foreign`] (it is not a dataset, and it takes the name). A project
/// without a `data` folder has none; a `data` folder that is a link is
/// [`DataError::OutsideProject`]. Files are not read; [`check_dataset`] does that.
///
/// `data` is listed twice: once for the names and once for the entries that take one of
/// the listed names in other case. Nothing is kept per entry but the listed names.
///
/// [`check_dataset`]: crate::check_dataset
/// [`load_manifest`]: crate::load_manifest
pub fn list_datasets(
    project: &std::path::Path,
    limits: &DataLimits,
) -> Result<DatasetList, DataError> {
    limits.check()?;
    let folder = resolve(project, DATA_FOLDER, limits)?;
    let Some(entries) = entries_of(&folder)? else {
        return Ok(DatasetList {
            datasets: Vec::new(),
            more: false,
        });
    };
    let most = limits.project.files.max_entries;
    let mut names = BTreeSet::new();
    let mut more = false;
    for file_name in entries {
        let file_name = file_name?;
        let name = owner_of(&file_name);
        if check_name(name, limits).is_err() {
            continue;
        }
        names.insert(name.to_owned());
        if names.len() > most {
            names.pop_last();
            more = true;
        }
    }
    // The listed names by their letters without case, and for each the first entry of
    // `data` that takes it in other case, in the order `check_spelling` finds it.
    let mut by_case: BTreeMap<String, Vec<&str>> = BTreeMap::new();
    for name in &names {
        by_case
            .entry(name.to_ascii_lowercase())
            .or_default()
            .push(name);
    }
    let mut taken: BTreeMap<&str, String> = BTreeMap::new();
    for file_name in entries_of(&folder)?.into_iter().flatten() {
        let file_name = file_name?;
        let Some(listed) = by_case.get(&owner_of(&file_name).to_ascii_lowercase()) else {
            continue;
        };
        for name in listed {
            if !taken.contains_key(*name) && takes_in_other_case(name, &file_name) {
                taken.insert(*name, file_name.clone());
            }
        }
    }
    let datasets = names
        .iter()
        .filter_map(|name| {
            let dataset = DatasetRef {
                project,
                name: name.as_str(),
            };
            let manifest = match taken.get(name.as_str()) {
                Some(file_name) => Err(DataError::NameCase {
                    name: name.clone(),
                    path: format!("{DATA_FOLDER}/{file_name}"),
                }),
                None => match state_as_spelled(project, name, limits) {
                    // It went away while the folder was listed.
                    Ok(State::Missing) => return None,
                    Ok(state) => judge_any(state, &dataset, limits),
                    Err(error) => Err(error),
                },
            };
            Some(DatasetListing {
                name: name.clone(),
                manifest,
            })
        })
        .collect();
    Ok(DatasetList { datasets, more })
}

/// The names of the entries of the folder `data` at `folder`, one by one, or `None` if
/// there is no such folder. A name that is no text is left out: it cannot be the name of
/// a dataset or take one.
fn entries_of(
    folder: &std::path::Path,
) -> Result<Option<impl Iterator<Item = Result<String, DataError>>>, DataError> {
    let entries = match fs::read_dir(folder) {
        Ok(entries) => entries,
        Err(error) if easylabs_ir::nothing_at(folder, &error) => return Ok(None),
        Err(error) => return Err(DataError::io_at(DATA_FOLDER, "listing the folder", &error)),
    };
    Ok(Some(entries.filter_map(|entry| match entry {
        Ok(entry) => entry.file_name().into_string().ok().map(Ok),
        Err(error) => Some(Err(DataError::io_at(
            DATA_FOLDER,
            "listing the folder",
            &error,
        ))),
    })))
}

/// The first entries of a split.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Preview {
    /// The first entries, blank lines of a text file included, at most as many as asked
    /// and at most `limits.max_listed`.
    pub entries: Vec<Entry>,
    /// Whether these are all entries of the file.
    pub complete: bool,
}

/// The first `count` entries of the split `split` of `dataset`, but at most
/// `limits.max_listed`, each checked against `content`.
///
/// Like every reader of a dataset, the preview refuses a file that does not match its
/// manifest: one of another size before anything is read
/// ([`DataError::SizeMismatch`]), one with other content once the rest of the file has
/// been read for its checksum ([`DataError::ChecksumMismatch`]). The whole file is
/// therefore read, as a stream, reporting to `progress`, which can cancel. A problem in a
/// shown entry is reported after the size and the checksum, so that a changed file is named
/// as changed; the entries that are not shown are not checked against `content`.
pub fn preview(
    dataset: &DatasetRef<'_>,
    split: &str,
    content: &Content,
    count: usize,
    limits: &DataLimits,
    progress: &mut ProgressFn<'_>,
) -> Result<Preview, DataError> {
    limits.check()?;
    let found = find_split(dataset, split, limits)?;
    let shown = found.split.file.as_str();
    let mut checker = EntryChecker::new(found.format, content, limits.max_line_bytes)?;
    let (entries, complete) = scan::head(
        Source {
            file: scan::open(&found.path, shown)?,
            shown,
            expected: Some(Expected {
                bytes: found.split.bytes,
                sha256: &found.split.sha256,
            }),
            copy: None,
            stage: Stage::Previewing,
        },
        &mut checker,
        limits,
        progress,
        count.min(limits.max_listed),
    )?;
    Ok(Preview { entries, complete })
}
