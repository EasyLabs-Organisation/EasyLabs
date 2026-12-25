//! Planning how a complete new version takes the place of what is in the folder of an
//! entry: which files there are provably EasyLabs's and go, which stay, and whether
//! anything that is not EasyLabs's stands where a new file has to go.

use crate::{
    CatalogLimits, Damage, FileSpec, Layout,
    journal::{ChangeError, shown},
    layout::{FILES_FOLDER, RECEIPT_FILE, list_below},
    names::path_key,
    owned::{Held, held, receipt_checksum},
    receipt::read_receipt,
};
use std::{collections::BTreeSet, fs, io, path::Path};

/// What replacing the folder of an entry will do.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Plan {
    /// Whether the folder of the entry exists.
    pub(crate) folder_exists: bool,
    /// The checksum of its receipt, if it has a valid one.
    pub(crate) old_receipt: Option<String>,
    /// The version that receipt names.
    pub(crate) old_version: Option<String>,
    /// The catalog revision that receipt names.
    pub(crate) old_revision: Option<u64>,
    /// The files that are provably EasyLabs's and go.
    pub(crate) old: Vec<FileSpec>,
    /// Everything else in the folder, as paths below it; it stays where it is.
    pub(crate) kept: Vec<String>,
}

/// Plans putting the files `new` into the folder of the entry `id`. Fails with
/// [`ChangeError::Conflict`] if something that is not EasyLabs's is in the way.
pub(crate) fn plan(
    layout: &Layout,
    limits: &CatalogLimits,
    id: &str,
    new: &[FileSpec],
) -> Result<Plan, ChangeError> {
    let folder = layout.installed().join(id);
    let failed = |operation: &'static str, path: &Path| {
        let path = shown(layout, path);
        move |error: io::Error| ChangeError::Io {
            operation,
            path,
            detail: error.to_string(),
        }
    };
    match fs::symlink_metadata(&folder) {
        Ok(metadata) if metadata.is_dir() => {}
        Ok(_) => {
            return Err(ChangeError::Conflict {
                paths: vec![".".to_owned()],
            });
        }
        Err(error) if easylabs_ir::nothing_at(&folder, &error) => return Ok(Plan::default()),
        Err(error) => return Err(failed("looking at", &folder)(error)),
    }
    let mut plan = Plan {
        folder_exists: true,
        ..Plan::default()
    };
    let mut conflicts = Vec::new();
    let files = folder.join(FILES_FOLDER);
    let receipt_path = folder.join(RECEIPT_FILE);
    let candidates = match read_receipt(layout, &folder, id, limits) {
        Ok(receipt) => {
            plan.old_receipt = receipt_checksum(layout, &receipt_path, limits.max_catalog_bytes)
                .map_err(failed("reading", &receipt_path))?;
            plan.old_version = Some(receipt.version);
            plan.old_revision = receipt.catalog_revision;
            receipt.files
        }
        Err(Damage::MissingReceipt) => {
            // No receipt proves anything; a file with exactly the content of a new file
            // can go, because nothing is lost when the same bytes take its place.
            new.to_vec()
        }
        Err(_) => {
            conflicts.push(RECEIPT_FILE.to_owned());
            new.to_vec()
        }
    };
    match fs::symlink_metadata(&files) {
        Ok(metadata) if !metadata.is_dir() => conflicts.push(FILES_FOLDER.to_owned()),
        _ => {
            for spec in candidates {
                let found =
                    held(layout, &files, &spec, limits).map_err(failed("reading", &files))?;
                if found == Held::Own {
                    plan.old.push(spec);
                }
            }
        }
    }
    let own: BTreeSet<String> = plan.old.iter().map(|spec| path_key(&spec.path)).collect();
    if conflicts.is_empty() {
        for spec in new {
            if !own.contains(&path_key(&spec.path))
                && !is_free(&files, &spec.path, &own).map_err(failed("looking at", &files))?
            {
                conflicts.push(format!("{FILES_FOLDER}/{}", spec.path));
            }
        }
    }
    if !conflicts.is_empty() {
        return Err(ChangeError::Conflict { paths: conflicts });
    }
    let going: BTreeSet<String> = plan
        .old
        .iter()
        .map(|spec| format!("{FILES_FOLDER}/{}", spec.path))
        .chain(plan.old_receipt.as_ref().map(|_| RECEIPT_FILE.to_owned()))
        .collect();
    plan.kept = list_below(&folder)
        .map_err(failed("listing", &folder))?
        .into_iter()
        .filter(|path| !going.contains(path))
        .collect();
    Ok(plan)
}

/// Whether the folder `path` (at `relative`) holds only files in `own` and folders on the
/// way to them, so that it is gone once they are. An empty folder or one with anything
/// else in it stays.
fn only_own(path: &Path, relative: &str, own: &BTreeSet<String>) -> io::Result<bool> {
    let prefix = path_key(&format!("{relative}/"));
    if !own.iter().any(|key| key.starts_with(&prefix)) {
        return Ok(false);
    }
    for item in fs::read_dir(path)? {
        let item = item?;
        let below = format!("{relative}/{}", item.file_name().to_string_lossy());
        let kind = item.file_type()?;
        let gone = if kind.is_dir() {
            only_own(&item.path(), &below, own)?
        } else {
            kind.is_file() && own.contains(&path_key(&below))
        };
        if !gone {
            return Ok(false);
        }
    }
    Ok(true)
}

/// Whether the place of `relative` below `files` is free once the files in `own` (keys of
/// [`path_key`]) are gone: nothing is there, or only files that go.
fn is_free(files: &Path, relative: &str, own: &BTreeSet<String>) -> io::Result<bool> {
    let parts: Vec<&str> = relative.split('/').collect();
    let mut path = files.to_path_buf();
    for (index, part) in parts.iter().enumerate() {
        path.push(part);
        let so_far = parts[..=index].join("/");
        let metadata = match fs::symlink_metadata(&path) {
            Ok(metadata) => metadata,
            Err(error) if easylabs_ir::nothing_at(&path, &error) => return Ok(true),
            Err(error) => return Err(error),
        };
        let last = index + 1 == parts.len();
        if metadata.is_file() {
            // A file of the old version on the way goes, and the rest is then free.
            return Ok(own.contains(&path_key(&so_far)));
        }
        if !metadata.is_dir() {
            return Ok(false);
        }
        if last {
            // A folder where the file goes: free only if it goes with the old files.
            return only_own(&path, &so_far, own);
        }
    }
    Ok(true)
}
