//! Removing a media dataset.

use crate::{
    DataError, DataLimits, DatasetRef,
    dataset::{check_name, is_regular, manifest_file, resolve},
    journal,
    media::{
        manifest::{by_stored_name, load_media_manifest},
        names::printable,
    },
    unfinished::{self, State, checksum, dataset_folder, remove_left_over},
};
use std::fs;

/// Removes the media dataset `dataset` from its project: its copies, its folder and last its
/// manifest. Returns the number of files removed, the manifest included.
///
/// Only what the import made is removed, and only while it is unchanged: every entry of the
/// folder `data/<name>` has to be a copy the manifest names, with the size and SHA-256
/// checksum it states. Anything else, also a copy that was changed, is named in
/// [`DataError::NotOwnFile`], and then nothing at all is removed: what changed may be work
/// of the user. Temporary files a finished import could not remove are removed first, as
/// [`remove_left_over`] does. The files outside the project the dataset was taken from are
/// never touched.
///
/// The manifest is removed last, so a removal that was stopped can be done again: copies
/// that are gone already are not missed. A name with nothing under it gives 0; an unfinished
/// import is [`DataError::Unfinished`] ([`remove_unfinished`](crate::remove_unfinished)
/// removes it); something EasyLabs did not make is [`DataError::Foreign`]; a dataset of text
/// is [`DataError::NotMedia`].
pub fn remove_media(dataset: &DatasetRef<'_>, limits: &DataLimits) -> Result<u64, DataError> {
    limits.check()?;
    let DatasetRef { project, name } = *dataset;
    check_name(name, limits)?;
    match unfinished::state(project, name, limits)? {
        State::Missing => return Ok(0),
        State::Unfinished => return Err(unfinished::not_finished(project, name, limits)),
        State::Foreign(path) => return Err(DataError::Foreign { path }),
        State::Finished => {}
    }
    let manifest = load_media_manifest(dataset, limits)?;
    let mut removed = 0;
    if journal::read(project, name, limits)?.is_some() {
        removed += remove_left_over(dataset, limits)?;
    }
    let folder_shown = dataset_folder(name);
    let folder = resolve(project, &folder_shown, limits)?;
    let in_folder = match folder.symlink_metadata() {
        Ok(found) if found.is_dir() && !crate::dataset::is_link(&found) => true,
        Ok(_) => return Err(DataError::NotOwnFile { path: folder_shown }),
        Err(error) if easylabs_ir::nothing_at(&folder, &error) => false,
        Err(error) => {
            return Err(DataError::io_at(
                &folder_shown,
                "reading its metadata",
                &error,
            ));
        }
    };
    let mut doomed = Vec::new();
    if in_folder {
        let copies = by_stored_name(&manifest);
        let most = limits.max_folder_entries();
        let listing = fs::read_dir(&folder)
            .map_err(|error| DataError::io_at(&folder_shown, "listing the folder", &error))?;
        for entry in listing {
            let entry = entry
                .map_err(|error| DataError::io_at(&folder_shown, "listing the folder", &error))?;
            let file_name = entry.file_name();
            let shown = format!("{folder_shown}/{}", printable(&file_name.to_string_lossy()));
            let refused = || DataError::NotOwnFile {
                path: shown.clone(),
            };
            if doomed.len() >= most {
                return Err(refused());
            }
            let Some(copy) = file_name.to_str().and_then(|name| copies.get(name)) else {
                return Err(refused());
            };
            let path = resolve(project, &copy.file, limits)?;
            let found = path
                .symlink_metadata()
                .map_err(|error| DataError::io_at(&copy.file, "reading its metadata", &error))?;
            let unchanged = is_regular(&found)
                && found.len() == copy.bytes
                && checksum(&path, &copy.file, copy.bytes)? == copy.sha256;
            if !unchanged {
                return Err(refused());
            }
            doomed.push((path, copy.file.clone()));
        }
    }
    for (path, shown) in &doomed {
        fs::remove_file(path)
            .map_err(|error| DataError::io_at(shown, "removing the file", &error))?;
        removed += 1;
    }
    if in_folder {
        fs::remove_dir(&folder)
            .map_err(|error| DataError::io_at(&folder_shown, "removing the folder", &error))?;
    }
    let manifest_shown = manifest_file(name);
    let manifest_path = resolve(project, &manifest_shown, limits)?;
    fs::remove_file(&manifest_path)
        .map_err(|error| DataError::io_at(&manifest_shown, "removing the file", &error))?;
    Ok(removed + 1)
}
