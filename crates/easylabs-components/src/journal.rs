//! The journal of a change of an installed entry, and how a change is carried to its end.
//!
//! Replacing a version and removing an entry each take several steps on disk. Before the
//! first step, `journal/<id>.json` records what goes and what comes; every step is then
//! done so that doing it again does nothing more. If the program stops in the middle
//! (crash, power failure, an error of the disk), the journal is still there: the entry is
//! shown as [`Damage::Unfinished`](crate::Damage::Unfinished), and the next
//! [`Components::open`](crate::Components::open), install or removal of that entry carries
//! the change to its end before anything else happens to it. The last step deletes the
//! journal.
//!
//! Every deletion is of a file the journal lists, and only while that file still has the
//! listed size and checksum; a new file never replaces anything (see `owned.rs`).

use crate::{
    CatalogLimits, FileSpec, Layout,
    catalog::{check_file_list, is_sha256},
    json,
    layout::{
        FILES_FOLDER, RECEIPT_FILE, id_of_staging, join_relative, remove_emptied_folders,
        remove_empty_tree, remove_if_empty,
    },
    owned::{Held, delete_if_own, delete_receipt_if, receipt_checksum},
};
use easylabs_ir::{LeftOver, WriteError, WriteOptions, write_atomic};
use place::{place, place_new};
use serde::{Deserialize, Serialize};
use std::{
    fs, io,
    path::{Path, PathBuf},
};

/// The version of the journal format.
const JOURNAL_SCHEMA_VERSION: u32 = 1;

/// What a journal changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Kind {
    /// An installed folder gets a new version (an update or a repair).
    Replace,
    /// An entry is removed.
    Remove,
}

/// A change that has begun.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Journal {
    pub(crate) schema_version: u32,
    pub(crate) id: String,
    pub(crate) kind: Kind,
    /// The name, in `staging`, of the folder that holds the new version (replace only).
    pub(crate) staging: Option<String>,
    /// The checksum of the receipt that goes, if the folder had a valid one.
    pub(crate) old_receipt: Option<String>,
    /// The checksum of the receipt that comes (replace only).
    pub(crate) new_receipt: Option<String>,
    /// The files that go: provably EasyLabs's when the change was planned.
    pub(crate) old: Vec<FileSpec>,
    /// The files that come (replace only).
    pub(crate) new: Vec<FileSpec>,
}

/// Why a change could not be carried on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ChangeError {
    /// A step on disk failed.
    Io {
        operation: &'static str,
        path: String,
        detail: String,
    },
    /// A file that is not EasyLabs's is where a new file has to go; nothing replaced it.
    Conflict { paths: Vec<String> },
    /// The journal cannot be read or is not valid.
    Invalid { detail: String },
}

/// What a finished change deleted.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Finished {
    /// Listed files that were deleted.
    pub(crate) removed: usize,
    /// Listed files that were kept because their content changed, as paths below the
    /// folder of the entry.
    pub(crate) changed: Vec<String>,
}

/// A path for messages: below the root, so that no folder of the person shows. The root
/// itself, and anything that is not below it, is shown as "." without its name, which is
/// chosen freely.
pub(crate) fn shown(layout: &Layout, path: &Path) -> String {
    let parts: Vec<String> = match path.strip_prefix(layout.root()) {
        Ok(relative) => relative
            .components()
            .map(|part| part.as_os_str().to_string_lossy().into_owned())
            .collect(),
        Err(_) => Vec::new(),
    };
    if parts.is_empty() {
        crate::components::ROOT_SHOWN.to_owned()
    } else {
        parts.join("/")
    }
}

fn io_error<'a>(
    layout: &'a Layout,
    operation: &'static str,
    path: &'a Path,
) -> impl Fn(io::Error) -> ChangeError + 'a {
    move |error| ChangeError::Io {
        operation,
        path: shown(layout, path),
        detail: error.to_string(),
    }
}

/// The journal file of the entry `id` (a checked id).
pub(crate) fn path(layout: &Layout, id: &str) -> PathBuf {
    layout.journal().join(format!("{id}.json"))
}

/// The most bytes a journal may have: it holds two lists of files, each no larger than a
/// receipt, which is bound by `max_catalog_bytes`, and a few names.
fn max_bytes(limits: &CatalogLimits) -> u64 {
    limits.max_catalog_bytes.saturating_mul(3)
}

/// Whether a journal of the entry `id` exists.
pub(crate) fn exists(layout: &Layout, id: &str) -> bool {
    fs::symlink_metadata(path(layout, id)).is_ok()
}

/// The ids of the entries that have a journal.
pub(crate) fn pending_ids(layout: &Layout) -> io::Result<Vec<String>> {
    Ok(crate::layout::names_in(&layout.journal())?
        .into_iter()
        .filter_map(|(name, _)| {
            let id = name.strip_suffix(".json")?;
            crate::check_entry_id(id, usize::MAX).ok()?;
            Some(id.to_owned())
        })
        .collect())
}

/// Writes the journal of a change before its first step. It is checked to be readable
/// under the same limits before anything is written. Returns the temporary file of the
/// write if it could not be removed, named by its path below the root; a failed write
/// names it in its message.
pub(crate) fn begin(
    layout: &Layout,
    limits: &CatalogLimits,
    journal: &Journal,
) -> Result<Option<LeftOver>, ChangeError> {
    let target = path(layout, &journal.id);
    let bytes = serde_json::to_vec(journal).map_err(|error| ChangeError::Invalid {
        detail: error.to_string(),
    })?;
    if u64::try_from(bytes.len()).map_or(true, |length| length > max_bytes(limits)) {
        return Err(ChangeError::Invalid {
            detail: format!(
                "the journal would be larger than {} bytes",
                max_bytes(limits)
            ),
        });
    }
    check(journal, &journal.id, limits)?;
    fs::create_dir_all(layout.journal()).map_err(io_error(
        layout,
        "creating",
        &layout.journal(),
    ))?;
    let target_shown = shown(layout, &target);
    write_atomic(&target, &bytes, WriteOptions { overwrite: false })
        .map(|written| written.left_over.map(|left| left.beside(&target_shown)))
        .map_err(|error| ChangeError::Io {
            operation: "writing",
            detail: match (&error, error.left_over()) {
                (WriteError::Io { detail, .. }, None) => detail.clone(),
                (WriteError::Io { detail, .. }, Some(left)) => format!("{detail}; {left}"),
                _ => error.to_string(),
            },
            path: target_shown.clone(),
        })
}

/// Checks the values of a journal of the entry `id`.
fn check(journal: &Journal, id: &str, limits: &CatalogLimits) -> Result<(), ChangeError> {
    let invalid = |detail: String| ChangeError::Invalid { detail };
    if journal.id != id {
        return Err(invalid(format!("it is for \"{}\"", journal.id)));
    }
    for (field, files) in [("old", &journal.old), ("new", &journal.new)] {
        check_file_list(field, id, files, limits).map_err(|error| invalid(error.to_string()))?;
    }
    let sums = [&journal.old_receipt, &journal.new_receipt];
    if sums
        .iter()
        .any(|sum| sum.as_deref().is_some_and(|sum| !is_sha256(sum)))
    {
        return Err(invalid("a receipt checksum is not valid".to_owned()));
    }
    let staging_ok = match (journal.kind, &journal.staging) {
        (Kind::Replace, Some(name)) => {
            id_of_staging(name) == Some(id) && journal.new_receipt.is_some()
        }
        (Kind::Remove, None) => journal.new.is_empty() && journal.new_receipt.is_none(),
        _ => false,
    };
    if staging_ok {
        Ok(())
    } else {
        Err(invalid("its parts do not fit its kind".to_owned()))
    }
}

/// Reads and checks the journal of the entry `id`.
pub(crate) fn read(
    layout: &Layout,
    id: &str,
    limits: &CatalogLimits,
) -> Result<Journal, ChangeError> {
    let file = path(layout, id);
    let invalid = |detail: String| ChangeError::Invalid { detail };
    let bytes = crate::pin::read_bounded(layout, &file, max_bytes(limits))
        .map_err(io_error(layout, "reading", &file))?
        .ok_or_else(|| invalid(format!("it is larger than {} bytes", max_bytes(limits))))?;
    let journal: Journal = json::decode(&bytes, JOURNAL_SCHEMA_VERSION).map_err(|fault| {
        invalid(match fault {
            json::Fault::Syntax(detail) | json::Fault::Format(detail) => detail,
            json::Fault::Version(found) => format!("schema version {found}"),
        })
    })?;
    check(&journal, id, limits)?;
    Ok(journal)
}

/// A new journal with the current schema version.
pub(crate) fn new(id: &str, kind: Kind) -> Journal {
    Journal {
        schema_version: JOURNAL_SCHEMA_VERSION,
        id: id.to_owned(),
        kind,
        staging: None,
        old_receipt: None,
        new_receipt: None,
        old: Vec::new(),
        new: Vec::new(),
    }
}

/// Carries the change of `journal` to its end and deletes the journal. The caller holds
/// the lock of the entry. Doing it again after an interruption is safe.
pub(crate) fn finish(
    layout: &Layout,
    limits: &CatalogLimits,
    journal: &Journal,
) -> Result<Finished, ChangeError> {
    let entry = layout.installed().join(&journal.id);
    let files = entry.join(FILES_FOLDER);
    let staging = journal
        .staging
        .as_ref()
        .map(|name| layout.staging().join(name));
    let new_files = staging.as_ref().map(|folder| folder.join(FILES_FOLDER));
    let new_receipt = staging.as_ref().map(|folder| folder.join(RECEIPT_FILE));
    let receipt = entry.join(RECEIPT_FILE);
    let pending = |path: &Path| fs::symlink_metadata(path).is_ok();

    // The old receipt goes first, so that a stop after this shows the entry as incomplete.
    let new_receipt_pending = new_receipt.as_deref().is_none_or(pending);
    if let Some(sum) = &journal.old_receipt
        && new_receipt_pending
    {
        step()?;
        delete_receipt_if(layout, &receipt, sum, limits.max_catalog_bytes)
            .map_err(io_error(layout, "deleting", &receipt))?;
    }
    let mut finished = Finished::default();
    for spec in &journal.old {
        // A path the new version also has holds the new file once its staging copy is
        // gone; then it is not the old one any more.
        let placed = journal.new.iter().any(|new| new.path == spec.path)
            && new_files
                .as_ref()
                .is_some_and(|folder| !pending(&join_relative(folder, &spec.path)));
        if placed {
            continue;
        }
        let place = join_relative(&files, &spec.path);
        step()?;
        match delete_if_own(layout, &files, spec, limits)
            .map_err(io_error(layout, "deleting", &place))?
        {
            Held::Own => finished.removed += 1,
            Held::Changed => finished
                .changed
                .push(format!("{FILES_FOLDER}/{}", spec.path)),
            Held::Missing => {}
        }
    }
    step()?;
    remove_emptied_folders(&files, journal.old.iter().map(|spec| spec.path.as_str()))
        .map_err(io_error(layout, "deleting an empty folder in", &files))?;
    if let (Some(new_files), Some(new_receipt), Some(sum)) =
        (&new_files, &new_receipt, &journal.new_receipt)
    {
        place_new(layout, limits, journal, new_files, &files)?;
        if pending(new_receipt) {
            step()?;
            place(layout, new_receipt, &receipt, || {
                Ok(
                    receipt_checksum(layout, &receipt, limits.max_catalog_bytes)?.as_deref()
                        == Some(sum.as_str()),
                )
            })
            .map_err(|error| match error {
                ChangeError::Conflict { .. } => ChangeError::Conflict {
                    paths: vec![RECEIPT_FILE.to_owned()],
                },
                other => other,
            })?;
        }
    }
    if let Some(folder) = &staging {
        step()?;
        remove_empty_tree(folder).map_err(io_error(layout, "deleting", folder))?;
    }
    if journal.kind == Kind::Remove {
        step()?;
        remove_if_empty(&files).map_err(io_error(layout, "deleting", &files))?;
        remove_if_empty(&entry).map_err(io_error(layout, "deleting", &entry))?;
    }
    let file = path(layout, &journal.id);
    step()?;
    match fs::remove_file(&file) {
        Err(error) if !easylabs_ir::nothing_at(&file, &error) => {
            Err(io_error(layout, "deleting", &file)(error))
        }
        _ => Ok(finished),
    }
}

#[cfg(test)]
thread_local! {
    /// For tests: after how many more steps a change stops as if the program had died.
    pub(crate) static STOP_AFTER: std::cell::Cell<Option<usize>> =
        const { std::cell::Cell::new(None) };
}

/// The boundary before each step of a change. In tests it can stop the change there, as a
/// crash would, leaving the disk as it is.
fn step() -> Result<(), ChangeError> {
    #[cfg(test)]
    if let Some(left) = STOP_AFTER.with(std::cell::Cell::get) {
        if left == 0 {
            return Err(ChangeError::Invalid {
                detail: "stopped by a test".to_owned(),
            });
        }
        STOP_AFTER.with(|cell| cell.set(Some(left - 1)));
    }
    Ok(())
}

#[cfg(test)]
#[path = "journal_tests.rs"]
mod tests;

#[path = "journal_place.rs"]
mod place;
