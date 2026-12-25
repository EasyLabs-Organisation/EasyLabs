//! What a change of an installed entry will do to the files in its folder, worked out
//! before the person agrees.
//!
//! EasyLabs deletes or replaces only files it wrote itself and that are unchanged: the
//! files its receipt lists with their size and SHA-256 checksum. Everything else in the
//! folder stays. The preview lists each file of the folder in one of three groups: files
//! of EasyLabs (they go), files EasyLabs did not write or that changed (they stay), and,
//! where the receipt of the installed version is not known here, files whose fate the
//! receipt decides.

use super::error::LibraryError;
use easylabs_components::{Components, FileSpec};
use std::{fs, io, path::Path};

/// What a change is going to be.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Purpose {
    /// Installing a newer version over the installed one.
    Update,
    /// Installing the listed version again over a damaged folder.
    Repair,
    /// Removing the entry.
    Remove,
}

/// The files of an entry's folder, grouped by what the change does to them. Paths are
/// below the folder of the entry, written with `/`, sorted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Preview {
    /// The entry.
    pub(crate) id: String,
    /// The change.
    pub(crate) purpose: Purpose,
    /// Files of EasyLabs, unchanged: they are deleted or replaced.
    pub(crate) own: Vec<String>,
    /// Files EasyLabs did not write, or that changed since: they stay.
    pub(crate) kept: Vec<String>,
    /// Files whose fate the receipt of the installed version decides, because that
    /// receipt is not known here.
    pub(crate) undecided: Vec<String>,
}

/// The name of the receipt below the folder of an entry. It is EasyLabs's own and is not
/// listed.
const RECEIPT: &str = "receipt.json";

/// Every file and link below `folder`, as paths below it with `/`. Links are listed, never
/// followed.
fn files_below(folder: &Path) -> io::Result<Vec<String>> {
    let mut found = Vec::new();
    let mut open = vec![(folder.to_owned(), String::new())];
    while let Some((current, prefix)) = open.pop() {
        let entries = match fs::read_dir(&current) {
            Ok(entries) => entries,
            Err(error) if easylabs_ir::nothing_at(&current, &error) => continue,
            Err(error) => return Err(error),
        };
        for entry in entries {
            let entry = entry?;
            let name = entry.file_name().to_string_lossy().into_owned();
            let path = if prefix.is_empty() {
                name
            } else {
                format!("{prefix}/{name}")
            };
            if entry.file_type()?.is_dir() {
                open.push((entry.path(), path));
            } else {
                found.push(path);
            }
        }
    }
    found.sort();
    Ok(found)
}

/// Works out what `purpose` does to the folder of `id`.
///
/// `receipt` is the file list of the installed version where it is known: it is when the
/// entry shows as installed and up to date, and then it is the list of the catalog. A
/// file counts as EasyLabs's only with the listed size and checksum, read from disk here;
/// the check reads each file once, so it takes as long as reading the files.
pub(crate) fn preview(
    components: &Components,
    id: &str,
    purpose: Purpose,
    receipt: Option<&[FileSpec]>,
) -> Result<Preview, LibraryError> {
    let failed = |error: io::Error| LibraryError::PreviewFailed {
        id: id.to_owned(),
        detail: error.to_string(),
    };
    let folder =
        components
            .layout()
            .entry_folder(id)
            .map_err(|fault| LibraryError::PreviewFailed {
                id: id.to_owned(),
                detail: fault.to_string(),
            })?;
    let max_bytes = components.limits().max_file_bytes;
    let unchanged = |path: &str, spec: &FileSpec| {
        let mut on_disk = folder.join("files");
        on_disk.extend(spec.path.split('/'));
        path.strip_prefix("files/") == Some(spec.path.as_str())
            && easylabs_ir::verify_file(&on_disk, &spec.sha256, Some(spec.bytes), max_bytes).is_ok()
    };
    let mut result = Preview {
        id: id.to_owned(),
        purpose,
        own: Vec::new(),
        kept: Vec::new(),
        undecided: Vec::new(),
    };
    for path in files_below(&folder).map_err(failed)? {
        if path == RECEIPT {
            continue;
        }
        match receipt {
            Some(files) if files.iter().any(|spec| unchanged(&path, spec)) => {
                result.own.push(path);
            }
            Some(_) => result.kept.push(path),
            None => result.undecided.push(path),
        }
    }
    Ok(result)
}
