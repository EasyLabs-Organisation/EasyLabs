//! What a migration left in a folder, whether another one may go into it, and how a migration
//! that stopped part way is rolled back before a second attempt.

use crate::{
    IMPORT_FOLDER, LegacyError, LegacyLimits,
    target::{
        JOURNAL, LOCK, PENDING, PROJECT, REPORT, TEMP, exists, inside, is_part_of, not_ours,
        read_attempt,
    },
};
use easylabs_ir::{OwnFile, RetryLimits, remove_own};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs::{self, File, TryLockError},
    io::{ErrorKind, Read},
    path::Path,
};

/// How far a migration into a folder came.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MigrationState {
    /// No migration wrote into the folder.
    Absent,
    /// A migration runs in the folder now, in this or another program.
    Running,
    /// A migration started and stopped part way. The files it wrote are not to be used;
    /// [`migrate`](crate::migrate) rolls them back and starts again.
    Incomplete,
    /// A migration finished; `legacy-import/report.json` says what it did.
    Complete,
}

/// How far a migration into the folder `new` came, by what it left in `legacy-import/`.
///
/// Complete is a migration that wrote its report and published the project file: the project
/// file `easylabs.toml` waits as `legacy-import/easylabs.toml` until the report is written and
/// is published last. So a folder gets one only once its migration is complete; a migration
/// that stopped before leaves a folder that is no project, and the next migration rolls it
/// back. A project file that another program put in place while the migration ran is not the
/// one the migration made: the migration could not publish its own and is not complete.
///
/// This looks at what the migration left and not at what the folder is used for: a finished
/// project whose report the user deleted is [`MigrationState::Incomplete`] here, or
/// [`MigrationState::Absent`] without the whole folder. Whether a migration may go into a
/// folder is asked with [`check_new_folder`].
///
/// A folder `legacy-import` alone is no sign of a migration: one that started left its journal
/// or the file it holds locked there, or stopped before it wrote any file.
///
/// A program that opens a migrated folder checks this first: only a complete migration
/// has every recipe and manifest checked against the files they name.
///
/// An error names no place or name of this machine: the folder `new` is named
/// `<new folder>`, the folders above it `<above the new folder>`.
pub fn migration_state(new: &Path) -> Result<MigrationState, LegacyError> {
    let _redaction = crate::redact::Redaction::install(&[(new, "<new folder>")]);
    let present = |relative: &str| -> Result<bool, LegacyError> {
        Ok(fs::symlink_metadata(inside(new, relative)?).is_ok())
    };
    let report = present(&format!("{IMPORT_FOLDER}/{REPORT}"))?;
    let pending = format!("{IMPORT_FOLDER}/{PENDING}");
    let waiting = present(&pending)?;
    // The waiting project file and the published one are one where the migration published
    // it and stopped before it removed the waiting one. A project file of another content
    // was put in place by someone else while the migration ran, and the migration could
    // not publish its own: it is not complete.
    let published = || -> Result<bool, LegacyError> {
        Ok(present(PROJECT)? && same_content(&inside(new, &pending)?, &inside(new, PROJECT)?))
    };
    Ok(if report && (!waiting || published()?) {
        MigrationState::Complete
    } else if is_running(new)? {
        MigrationState::Running
    } else if present(&format!("{IMPORT_FOLDER}/{LOCK}"))?
        || present(&format!("{IMPORT_FOLDER}/{JOURNAL}"))?
        || (present(IMPORT_FOLDER)? && !holds_a_file(&inside(new, IMPORT_FOLDER)?))
    {
        MigrationState::Incomplete
    } else {
        MigrationState::Absent
    })
}

/// Whether a migration holds its file in the folder `new` locked. The lock taken to find out
/// ends at once.
fn is_running(new: &Path) -> Result<bool, LegacyError> {
    let path = inside(new, &format!("{IMPORT_FOLDER}/{LOCK}"))?;
    let Ok(lock) = File::open(path) else {
        return Ok(false);
    };
    let held = matches!(lock.try_lock_shared(), Err(TryLockError::WouldBlock));
    // Closing the file would end it too, but perhaps only a moment later.
    let _ = lock.unlock();
    Ok(held)
}

/// Whether anything but folders lies in `folder`, also deeper, or it cannot be read.
fn holds_a_file(folder: &Path) -> bool {
    let mut open = vec![folder.to_path_buf()];
    while let Some(next) = open.pop() {
        let Ok(entries) = fs::read_dir(&next) else {
            return true;
        };
        for entry in entries {
            match entry.and_then(|entry| Ok((entry.file_type()?, entry.path()))) {
                Ok((kind, path)) if kind.is_dir() => open.push(path),
                _ => return true,
            }
        }
    }
    false
}

/// The state of a folder an old project may be carried into.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NewFolder {
    /// It is empty or does not exist yet.
    Free,
    /// It holds a migration that stopped part way. The next one clears away what that one
    /// wrote and starts again.
    Unfinished,
}

/// Whether an old project may be carried into the folder `new`, and whether an earlier
/// migration stopped there. Nothing is written.
///
/// [`migrate`](crate::migrate) keeps to this rule by itself. A caller asks first where more
/// depends on the answer, such as making a folder that does not exist yet.
///
/// Every other folder is refused:
///
/// - a project, also after the user deleted the report of its migration or the whole folder
///   `legacy-import`, because rolling that migration back would remove the project
///   ([`LegacyError::Exists`]);
/// - a folder with any other content ([`LegacyError::Exists`], which names some of it);
/// - a folder with a file beside what a stopped migration wrote, or with one changed since
///   ([`LegacyError::NotOurs`], see [`check_only_ours`]);
/// - a folder a migration writes into now ([`LegacyError::Busy`]).
///
/// Whether the new folder lies apart from the old one is asked with
/// [`check_apart`](crate::check_apart). As with [`migration_state`], an error names no place or
/// name of this machine.
pub fn check_new_folder(new: &Path, limits: &LegacyLimits) -> Result<NewFolder, LegacyError> {
    let _redaction = crate::redact::Redaction::install(&[(new, "<new folder>")]);
    let first = match fs::read_dir(new) {
        Ok(mut entries) => entries.next(),
        Err(error) if easylabs_ir::nothing_at(new, &error) => None,
        Err(error) => return Err(read_error("", &error)),
    };
    let Some(first) = first else {
        return Ok(NewFolder::Free);
    };
    let state = migration_state(new)?;
    if state == MigrationState::Running {
        return Err(LegacyError::Busy);
    }
    refuse_project(new)?;
    if state == MigrationState::Absent {
        let first = first.map_err(|error| read_error("", &error))?;
        return Err(exists(&first.file_name().to_string_lossy()));
    }
    check_only_ours(new, limits)?;
    Ok(NewFolder::Unfinished)
}

/// Refuses the folder `root` with [`LegacyError::Exists`] if it is a finished project.
///
/// The project file is published last, so a migration that stopped never leaves one: a folder
/// with one is a project, whatever is left of its migration.
pub(crate) fn refuse_project(root: &Path) -> Result<(), LegacyError> {
    if migration_state(root)? == MigrationState::Complete {
        return Err(exists(IMPORT_FOLDER));
    }
    // A link of that name counts too.
    if fs::symlink_metadata(root.join(PROJECT)).is_ok() {
        return Err(exists(PROJECT));
    }
    Ok(())
}

/// The error for the file or folder `relative` of the new folder that could not be read; the
/// new folder itself if it is empty.
fn read_error(relative: &str, error: &std::io::Error) -> LegacyError {
    LegacyError::Read {
        path: match relative {
            "" => crate::error::Place::described("(the new folder)"),
            _ => crate::error::Place::inside(relative),
        },
        detail: error.to_string().into(),
    }
}

/// Checks that every file in the folder `new`, where a migration stopped part way, is provably
/// one of that migration: named by its journal and with the content written, a part file that
/// bears its name, or its journal or lock file. The first other file, in the order of the
/// folders, is refused with [`LegacyError::NotOurs`], and so is a file changed since. Folders
/// without a file do not count.
///
/// A migration into the folder would remove only what passes this check, so nothing would be
/// lost without it; but the new project would lie among files that have nothing to do with it.
/// It is a part of [`check_new_folder`]. Nothing is written.
pub fn check_only_ours(new: &Path, limits: &LegacyLimits) -> Result<(), LegacyError> {
    let _redaction = crate::redact::Redaction::install(&[(new, "<new folder>")]);
    let journal = format!("{IMPORT_FOLDER}/{JOURNAL}");
    let lock = format!("{IMPORT_FOLDER}/{LOCK}");
    let temp = format!("{IMPORT_FOLDER}/{TEMP}");
    let published = match published(new, limits) {
        // A journal with other lines is none of a migration.
        Err(LegacyError::Write { .. }) => return Err(not_ours(&journal)),
        other => other?.unwrap_or_default(),
    };
    let lock_path = inside(new, &lock)?;
    let attempt = match File::open(&lock_path) {
        Ok(mut file) => read_attempt(&mut file, &lock)?,
        Err(error) if easylabs_ir::nothing_at(&lock_path, &error) => None,
        Err(error) => return Err(read_error(&lock, &error)),
    };
    let mut open = vec![(new.to_path_buf(), String::new())];
    while let Some((folder, shown)) = open.pop() {
        let failed = |error: std::io::Error| read_error(&shown, &error);
        let entries = fs::read_dir(&folder).map_err(failed)?;
        let mut entries: Vec<fs::DirEntry> = entries.collect::<Result<_, _>>().map_err(failed)?;
        entries.sort_by_key(fs::DirEntry::file_name);
        for entry in entries {
            let (path, name) = (entry.path(), entry.file_name());
            let relative = match shown.as_str() {
                "" => name.to_string_lossy().into_owned(),
                _ => format!("{shown}/{}", name.to_string_lossy()),
            };
            let found = fs::symlink_metadata(&path).map_err(failed)?;
            if found.is_dir() && !crate::source::is_link(&found) {
                open.push((path, relative));
                continue;
            }
            let is_part = shown == temp
                && attempt
                    .as_deref()
                    .is_some_and(|attempt| is_part_of(&name, attempt));
            let written = || {
                let written = published.get(&relative);
                written.is_some_and(|(sha256, bytes)| unchanged(&path, sha256, *bytes))
            };
            if relative != journal && relative != lock && !is_part && !written() {
                return Err(not_ours(&relative));
            }
        }
    }
    Ok(())
}

/// The most bytes of a project file that [`same_content`] compares; a project file is a few
/// lines.
const MAX_PROJECT_BYTES: u64 = 1 << 20;

/// Whether the plain files at `one` and `other` (no links) hold the same bytes, at most
/// [`MAX_PROJECT_BYTES`] each.
fn same_content(one: &Path, other: &Path) -> bool {
    let read = |path: &Path| -> Option<Vec<u8>> {
        let found = fs::symlink_metadata(path).ok()?;
        if !found.is_file() || crate::source::is_link(&found) || found.len() > MAX_PROJECT_BYTES {
            return None;
        }
        let mut bytes = Vec::new();
        File::open(path)
            .ok()?
            .take(MAX_PROJECT_BYTES.saturating_add(1))
            .read_to_end(&mut bytes)
            .ok()?;
        Some(bytes)
    };
    matches!((read(one), read(other)), (Some(one), Some(other)) if one == other)
}

/// Removes what a migration that stopped part way published into `root`, as its journal
/// names it, and then the journal. A file is removed only if it still has the content
/// written and its name still holds the file that was checked; a file changed or put in
/// its place since, and every file the journal does not name, stays.
///
/// The journal is read whole before anything is removed: a line that cannot be read stops
/// the rollback with nothing removed. A last line without its line break was cut off while
/// it was written; the file it would name was not published yet.
pub(crate) fn roll_back(root: &Path, limits: &LegacyLimits) -> Result<(), LegacyError> {
    let relative = format!("{IMPORT_FOLDER}/{JOURNAL}");
    let path = inside(root, &relative)?;
    let Some(published) = published(root, limits)? else {
        return Ok(());
    };
    for (file, (sha256, bytes)) in &published {
        let Ok(path) = inside(root, file) else {
            continue;
        };
        // Which file the name holds is noted before its content is checked; the name goes
        // only while it still holds that file, so a file put there after the check stays.
        let before = OwnFile::of_name(&path).ok();
        if !unchanged(&path, sha256, *bytes) {
            continue;
        }
        if let Some(own) = before {
            remove_own(&path, own, &RetryLimits::default()).map_err(|error| {
                LegacyError::Write {
                    path: crate::error::Place::inside(file),
                    detail: format!("it cannot be rolled back: {error}").into(),
                }
            })?;
        }
    }
    fs::remove_file(&path).map_err(|error| LegacyError::Write {
        path: crate::error::Place::inside(&relative),
        detail: error.to_string().into(),
    })
}

/// The checksum and size of every published file, by path.
type Published = BTreeMap<String, (String, u64)>;

/// What the journal in the folder `root` names as published, or `None` if there is no journal.
fn published(root: &Path, limits: &LegacyLimits) -> Result<Option<Published>, LegacyError> {
    let relative = format!("{IMPORT_FOLDER}/{JOURNAL}");
    let path = inside(root, &relative)?;
    let Some(text) = read_journal(&path, limits.max_file_bytes, &relative)? else {
        return Ok(None);
    };
    let complete = text
        .rfind('\n')
        .map_or("", |end| text.get(..end).unwrap_or_default());
    let mut published = Published::new();
    for (index, line) in complete.lines().enumerate() {
        let unreadable = || LegacyError::Write {
            path: crate::error::Place::inside(&relative),
            detail: format!("line {} cannot be read; nothing was rolled back", index + 1).into(),
        };
        let entry: Value = serde_json::from_str(line).map_err(|_| unreadable())?;
        if let Some(dropped) = entry.get("dropped").and_then(Value::as_str) {
            published.remove(dropped);
            continue;
        }
        let written = entry.get("write").and_then(Value::as_str);
        let sha256 = entry.get("sha256").and_then(Value::as_str);
        let bytes = entry.get("bytes").and_then(Value::as_u64);
        let (Some(written), Some(sha256), Some(bytes)) = (written, sha256, bytes) else {
            return Err(unreadable());
        };
        published.insert(written.to_owned(), (sha256.to_owned(), bytes));
    }
    Ok(Some(published))
}

/// The journal at `path` as text, or `None` if there is none.
fn read_journal(path: &Path, limit: u64, relative: &str) -> Result<Option<String>, LegacyError> {
    let file = match File::open(path) {
        Ok(file) => file,
        Err(error) if easylabs_ir::nothing_at(path, &error) => return Ok(None),
        Err(error) => {
            return Err(LegacyError::Read {
                path: crate::error::Place::inside(relative),
                detail: error.to_string().into(),
            });
        }
    };
    let mut bytes = Vec::new();
    file.take(limit.saturating_add(1))
        .read_to_end(&mut bytes)
        .map_err(|error| LegacyError::Read {
            path: crate::error::Place::inside(relative),
            detail: error.to_string().into(),
        })?;
    if u64::try_from(bytes.len()).unwrap_or(u64::MAX) > limit {
        return Err(LegacyError::TooLarge {
            path: crate::error::Place::inside(relative),
            limit,
        });
    }
    String::from_utf8(bytes)
        .map(Some)
        .map_err(|_| LegacyError::Write {
            path: crate::error::Place::inside(relative),
            detail: "it is not text; nothing was rolled back".into(),
        })
}

/// Whether the plain file at `path` (not a link) has exactly `bytes` bytes with the
/// checksum `sha256`.
fn unchanged(path: &Path, sha256: &str, bytes: u64) -> bool {
    let plain = fs::symlink_metadata(path).is_ok_and(|found| {
        found.is_file() && !crate::source::is_link(&found) && found.len() == bytes
    });
    if !plain {
        return false;
    }
    let Ok(file) = File::open(path) else {
        return false;
    };
    let mut hasher = Sha256::new();
    let mut reader = file.take(bytes.saturating_add(1));
    let mut buffer = vec![0_u8; 64 * 1024];
    let mut total: u64 = 0;
    loop {
        match reader.read(&mut buffer) {
            Ok(0) => break,
            Ok(read) => {
                total = total.saturating_add(u64::try_from(read).unwrap_or(u64::MAX));
                hasher.update(buffer.get(..read).unwrap_or_default());
            }
            Err(error) if error.kind() == ErrorKind::Interrupted => {}
            Err(_) => return false,
        }
    }
    let found: String = hasher
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    total == bytes && found == sha256
}
