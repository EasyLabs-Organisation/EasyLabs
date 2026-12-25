//! What the last check of the checksums of an installed entry found, kept in
//! `checks/<id>.json` and bound to the receipt it checked.
//!
//! - A check that found a file with other content (or another size) marks the entry as
//!   damaged ([`Damage::Changed`](crate::Damage::Changed)) for every reader of the folder,
//!   in this and every other process, until a later check passes, the entry is installed
//!   again, or it is removed. A new receipt has another checksum, so an old finding never
//!   holds for it.
//! - A check that passed, and an install, which checks every file while it is written,
//!   note the size and the time of the last change of each file. As long as they are the
//!   same, the state of the entry says so ([`Checked::Unchanged`]); that is cheap to look at,
//!   and it is not a check: the checksums are checked again before every use.
//! - A finding that cannot be written (the disk is full, the file is write-protected) is
//!   kept for the rest of the process and counts there as noted, so that a damage a check
//!   found never vanishes from the state while the program runs; the check reports the
//!   failure to note it.

use crate::{
    CatalogLimits, FileSpec, Layout,
    layout::{FILES_FOLDER, join_relative},
    pin,
};
use easylabs_ir::{WriteOptions, write_atomic};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs, io,
    path::{Path, PathBuf},
    sync::{Mutex, MutexGuard, PoisonError},
    time::UNIX_EPOCH,
};

/// The version of the format of a finding.
const SCHEMA_VERSION: u32 = 1;

/// How fresh the proof is that the files of an installed entry are the installed ones.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Checked {
    /// Every file has the size and the time of its last change it had when its checksum
    /// last matched, at the install or at a check since. That is looked up cheaply, without
    /// reading the files; their checksums are checked again before every use.
    Unchanged,
    /// A file changed in size or time since its checksum last matched, or no check is
    /// noted (for example for an entry installed by an earlier build). The entry is not
    /// known to be damaged; its checksums are checked before it is used.
    NotSince,
}

/// One file as it was when its checksum matched.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Stamp {
    path: String,
    bytes: u64,
    /// The time of the last change, as the system tells it; missing if it tells none.
    changed: Option<String>,
}

/// What the check found.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "result", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum Finding {
    /// Every file matched; each as it was then.
    Passed {
        /// The files.
        files: Vec<Stamp>,
    },
    /// These files (paths below `files`) did not match.
    Failed {
        /// The paths.
        paths: Vec<String>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Record {
    schema_version: u32,
    id: String,
    /// The checksum of the receipt that was checked.
    receipt_sha256: String,
    finding: Finding,
}

fn path(layout: &Layout, id: &str) -> PathBuf {
    layout.checks().join(format!("{id}.json"))
}

/// The time of the last change of the file `metadata` describes, as text; on Unix with the
/// time its status last changed, which no program can set back.
fn changed(metadata: &fs::Metadata) -> Option<String> {
    let modified = metadata.modified().ok()?.duration_since(UNIX_EPOCH).ok()?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        Some(format!(
            "{}.{:09} {}.{:09}",
            modified.as_secs(),
            modified.subsec_nanos(),
            metadata.ctime(),
            metadata.ctime_nsec()
        ))
    }
    #[cfg(not(unix))]
    Some(format!(
        "{}.{:09}",
        modified.as_secs(),
        modified.subsec_nanos()
    ))
}

/// The stamps of the files `specs` below the folder `files`, as they are now. A file that
/// is not a regular file gets no stamp, so it never matches one.
pub(crate) fn stamps(files: &Path, specs: &[FileSpec]) -> Vec<Stamp> {
    specs
        .iter()
        .map(|spec| {
            let metadata = fs::symlink_metadata(join_relative(files, &spec.path))
                .ok()
                .filter(fs::Metadata::is_file);
            Stamp {
                path: spec.path.clone(),
                bytes: metadata.as_ref().map_or(u64::MAX, fs::Metadata::len),
                changed: metadata.as_ref().and_then(changed),
            }
        })
        .collect()
}

/// Whether the files with the stamps `placed` are those with the stamps `staged`, each moved
/// to its place since: the same names below their folder, sizes and times of the last change.
/// On Unix moving a file changes the time its status last changed, so that time says nothing
/// here; from now on the one in `placed` counts.
pub(crate) fn only_moved(staged: &[Stamp], placed: &[Stamp]) -> bool {
    /// The time of the last change of the content, without the one of the status.
    fn modified(stamp: &Stamp) -> Option<&str> {
        let changed = stamp.changed.as_deref()?;
        Some(changed.split_once(' ').map_or(changed, |(first, _)| first))
    }
    staged.len() == placed.len()
        && staged.iter().zip(placed).all(|(before, now)| {
            before.path == now.path
                && before.bytes == now.bytes
                && modified(before) == modified(now)
        })
}

/// The findings that could not be written, by root and id, with the checksum of the
/// receipt they are of. They count as noted in this process.
type Unwritten = BTreeMap<(PathBuf, String), (String, Finding)>;

static UNWRITTEN: Mutex<Unwritten> = Mutex::new(BTreeMap::new());

fn unwritten() -> MutexGuard<'static, Unwritten> {
    UNWRITTEN.lock().unwrap_or_else(PoisonError::into_inner)
}

fn key(layout: &Layout, id: &str) -> (PathBuf, String) {
    (layout.root().to_path_buf(), id.to_owned())
}

/// Notes what a check of the receipt with checksum `receipt_sha256` found. If it cannot be
/// written, it is kept for the rest of the process and counts as noted there, and the
/// error says why it was not written.
pub(crate) fn note(
    layout: &Layout,
    id: &str,
    receipt_sha256: &str,
    finding: Finding,
) -> io::Result<()> {
    let record = Record {
        schema_version: SCHEMA_VERSION,
        id: id.to_owned(),
        receipt_sha256: receipt_sha256.to_owned(),
        finding,
    };
    let written = write(layout, id, &record);
    let mut kept = unwritten();
    match written {
        Ok(()) => {
            kept.remove(&key(layout, id));
            Ok(())
        }
        Err(error) => {
            kept.insert(key(layout, id), (receipt_sha256.to_owned(), record.finding));
            Err(error)
        }
    }
}

fn write(layout: &Layout, id: &str, record: &Record) -> io::Result<()> {
    let bytes = crate::json::encode(record).map_err(io::Error::other)?;
    let file = path(layout, id);
    let _pins = pin::parent(layout, &file)?;
    // A write that replaces renames its temporary file; it never leaves one behind, and the
    // message of a failed one names the one that stays.
    write_atomic(&file, &bytes, WriteOptions { overwrite: true })
        .map(|_written| ())
        .map_err(|error| io::Error::other(error.to_string()))
}

/// Forgets what the checks of the entry `id` found, after it was removed.
pub(crate) fn forget(layout: &Layout, id: &str) -> io::Result<()> {
    unwritten().remove(&key(layout, id));
    let file = path(layout, id);
    let _pins = pin::parent(layout, &file)?;
    match fs::remove_file(&file) {
        Err(error) if !easylabs_ir::nothing_at(&file, &error) => Err(error),
        _ => Ok(()),
    }
}

/// What the last check of the receipt with checksum `receipt_sha256` of the entry `id`
/// found, if it is noted and readable: a finding this process could not write first.
pub(crate) fn found(
    layout: &Layout,
    id: &str,
    receipt_sha256: &str,
    limits: &CatalogLimits,
) -> Option<Finding> {
    if let Some((sum, finding)) = unwritten().get(&key(layout, id))
        && sum == receipt_sha256
    {
        return Some(finding.clone());
    }
    let bytes = pin::read_bounded(layout, &path(layout, id), limits.max_catalog_bytes)
        .ok()
        .flatten()?;
    let record: Record = crate::json::decode(&bytes, SCHEMA_VERSION).ok()?;
    (record.id == id && record.receipt_sha256 == receipt_sha256).then_some(record.finding)
}

/// Adds `paths` to the files the last check of the receipt with checksum `receipt_sha256`
/// found changed, for a change an install came upon. Its error says why it was not
/// written; it is kept for the process then.
pub(crate) fn note_changed(
    layout: &Layout,
    id: &str,
    receipt_sha256: &str,
    paths: Vec<String>,
    limits: &CatalogLimits,
) -> io::Result<()> {
    let mut all = match found(layout, id, receipt_sha256, limits) {
        Some(Finding::Failed { paths: earlier }) => earlier,
        _ => Vec::new(),
    };
    for path in paths {
        if !all.contains(&path) {
            all.push(path);
        }
    }
    note(layout, id, receipt_sha256, Finding::Failed { paths: all })
}

/// Whether the files `specs` of the entry `id`, whose receipt has the checksum
/// `receipt_sha256`, are as they were when their checksums last matched.
pub(crate) fn freshness(
    layout: &Layout,
    id: &str,
    receipt_sha256: &str,
    specs: &[FileSpec],
    limits: &CatalogLimits,
) -> Checked {
    match found(layout, id, receipt_sha256, limits) {
        Some(Finding::Passed { files }) => {
            let entry_files = layout.installed().join(id).join(FILES_FOLDER);
            let now = stamps(&entry_files, specs);
            if now == files && now.iter().all(|stamp| stamp.changed.is_some()) {
                Checked::Unchanged
            } else {
                Checked::NotSince
            }
        }
        _ => Checked::NotSince,
    }
}
