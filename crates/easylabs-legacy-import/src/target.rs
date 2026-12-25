//! Writing into the new project folder: inside it, through no link, never over a file that
//! is there, and with a journal that lets a migration that stopped part way be rolled back.
//!
//! Every file is first written in full to a part file in `legacy-import/temp/`, flushed to
//! disk, entered in the journal `legacy-import/journal.jsonl`, and only then published
//! under its name by `easylabs-ir` ([`publish_temporary_file`]), which never replaces a file
//! of that name, also not on a file system without hard links. A part file that cannot be
//! removed afterwards is named in [`Target::finish`], or with the error of a migration that
//! stops ([`Target::abandon`]). A file that surely did not get its name gets a second
//! journal line, so the journal names exactly the files the migration may have published.
//! The report is written last but for the project file,
//! that waits as `legacy-import/easylabs.toml` and is published after the report, so that
//! only a finished migration leaves a folder that looks like a project. A folder without a
//! project file whose migration is not complete ([`resume::migration_state`]) holds one that
//! stopped part way, and the next migration rolls it back.
//!
//! Each attempt has a random name, which it writes into the file it holds locked before it
//! makes a part file, and every part file bears that name. So the next attempt removes the
//! part files of the stopped one and no other file, whoever put it there.

use crate::{FileFacts, IMPORT_FOLDER, LegacyError, LegacyLimits, resume};
use easylabs_ir::{
    LeftOver, PathError, WriteError, WriteStage, flush_file, publish_temporary_file,
    resolve_in_project,
};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, hash_map::RandomState},
    ffi::OsStr,
    fs::{self, File, OpenOptions, TryLockError},
    hash::{BuildHasher, Hasher},
    io::{ErrorKind, Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    thread,
    time::Duration,
};

/// The file the running migration holds locked, inside [`IMPORT_FOLDER`].
pub(crate) const LOCK: &str = "lock";
/// The journal of the files a migration may have published, inside [`IMPORT_FOLDER`].
pub(crate) const JOURNAL: &str = "journal.jsonl";
/// The folder of the part files, inside [`IMPORT_FOLDER`].
pub(crate) const TEMP: &str = "temp";
/// The report, written last but for the project file, inside [`IMPORT_FOLDER`].
pub(crate) const REPORT: &str = "report.json";
/// The project file of the new folder.
pub(crate) const PROJECT: &str = "easylabs.toml";
/// Where the project file waits until the report is written, inside [`IMPORT_FOLDER`].
pub(crate) const PENDING: &str = "easylabs.toml";

/// How often the lock is tried before a migration is taken to run in the folder, and how long
/// is waited between: a program that only looks whether one runs holds it for a moment.
const LOCK_TRIES: u32 = 5;
const LOCK_PAUSE: Duration = Duration::from_millis(20);

/// The new project folder, taken for one migration, and every file written into it.
pub(crate) struct Target {
    root: PathBuf,
    written: Vec<String>,
    facts: BTreeMap<String, FileFacts>,
    journal: File,
    /// Locked while the migration runs; the lock ends with the target.
    lock: File,
    /// The name of this attempt, which every part file of it bears.
    attempt: String,
    parts: u64,
    budget: u64,
    output_left: u64,
    left_over: Vec<LeftOver>,
    /// The error of the write that found the drive full, until the migration stops with it.
    full: Option<LegacyError>,
}

impl Target {
    /// Takes the existing folder `root`, which passed [`resume::check_new_folder`], for one
    /// migration.
    ///
    /// The old files were looked at since that check, which can take a while. So a folder that
    /// became a project meanwhile is refused here with [`LegacyError::Exists`], and one another
    /// migration writes into with [`LegacyError::Busy`]. A migration that stopped part way is
    /// rolled back first: every file its journal names that still has the content written is
    /// removed, and so is every part file of it; every other file stays.
    pub(crate) fn begin(root: &Path, limits: &LegacyLimits) -> Result<Self, LegacyError> {
        resume::refuse_project(root)?;
        make_folder(root, IMPORT_FOLDER)?;
        let lock_path = format!("{IMPORT_FOLDER}/{LOCK}");
        let mut lock = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(inside(root, &lock_path)?)
            .map_err(|error| write_error(&lock_path, &error))?;
        take_lock(&lock, &lock_path)?;
        // Once more now that no other migration can finish.
        resume::refuse_project(root)?;
        let stopped = read_attempt(&mut lock, &lock_path)?;
        resume::roll_back(root, limits)?;
        let temp = format!("{IMPORT_FOLDER}/{TEMP}");
        make_folder(root, &temp)?;
        if let Some(stopped) = stopped {
            clear_folder(root, &temp, &stopped)?;
        }
        // Only now, as the name of the stopped attempt is what tells its part files.
        let attempt = new_attempt();
        write_attempt(&mut lock, &attempt).map_err(|error| write_error(&lock_path, &error))?;
        let journal_path = format!("{IMPORT_FOLDER}/{JOURNAL}");
        let journal = OpenOptions::new()
            .append(true)
            .create_new(true)
            .open(inside(root, &journal_path)?)
            .map_err(|error| write_error(&journal_path, &error))?;
        Ok(Self {
            root: root.to_path_buf(),
            written: Vec::new(),
            facts: BTreeMap::new(),
            journal,
            lock,
            attempt,
            parts: 0,
            budget: limits.max_output_bytes,
            output_left: limits.max_output_bytes,
            left_over: Vec::new(),
            full: None,
        })
    }

    /// [`LegacyError::DriveFull`] if a write found the drive full since the last call: the
    /// error belongs to the migration and not to the one old file, as every further write
    /// would fail the same way.
    pub(crate) fn check_room(&mut self) -> Result<(), LegacyError> {
        self.full.take().map_or(Ok(()), Err)
    }

    /// The paths written so far, in order, with `/`.
    pub(crate) fn written(&self) -> &[String] {
        &self.written
    }

    /// The checksum and size of the file `relative` if this migration wrote it.
    pub(crate) fn facts(&self, relative: &str) -> Option<&FileFacts> {
        self.facts.get(relative)
    }

    /// Writes `bytes` to `relative`, making the folders on the way. An existing file is
    /// not replaced ([`LegacyError::Exists`]).
    pub(crate) fn write(&mut self, relative: &str, bytes: &[u8]) -> Result<(), LegacyError> {
        let limit = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
        self.write_from(relative, &mut &bytes[..], limit)
            .map(|_| ())
    }

    /// Writes what `source` gives to `relative`, as [`Target::write`] does, without holding
    /// more than a small buffer in memory. More than `limit` bytes are refused
    /// ([`LegacyError::TooLarge`]), and so is a file that would pass what is left of
    /// [`LegacyLimits::max_output_bytes`] ([`LegacyError::Limit`]); nothing is published
    /// then.
    pub(crate) fn write_from(
        &mut self,
        relative: &str,
        source: &mut dyn Read,
        limit: u64,
    ) -> Result<FileFacts, LegacyError> {
        let written = self.publish_from(relative, source, limit);
        if let Err(error @ LegacyError::DriveFull { .. }) = &written {
            self.full = Some(error.clone());
        }
        written
    }

    /// [`Target::write_from`] without the note about a full drive.
    fn publish_from(
        &mut self,
        relative: &str,
        source: &mut dyn Read,
        limit: u64,
    ) -> Result<FileFacts, LegacyError> {
        if let Some((folder, _)) = relative.rsplit_once('/') {
            make_folder(&self.root, folder)?;
        }
        let path = inside(&self.root, relative)?;
        if fs::symlink_metadata(&path).is_ok() {
            return Err(exists(relative));
        }
        let (part, part_path) = self.part()?;
        let part_shown = part_path
            .file_name()
            .map(|name| format!("{IMPORT_FOLDER}/{TEMP}/{}", name.to_string_lossy()))
            .unwrap_or_default();
        let allowed = limit.min(self.output_left);
        let facts = match fill(part, source, allowed, relative) {
            Ok(facts) => facts,
            Err(error) => {
                // The part file goes, or is named with the error.
                self.drop_part(&part_path, &part_shown);
                return Err(match error {
                    LegacyError::TooLarge { .. } if allowed < limit => LegacyError::Limit {
                        what: "bytes in new files",
                        limit: self.budget,
                    },
                    other => other,
                });
            }
        };
        if let Err(error) =
            self.note(json!({"write": relative, "sha256": facts.sha256, "bytes": facts.bytes}))
        {
            self.drop_part(&part_path, &part_shown);
            return Err(error);
        }
        match publish_temporary_file(&part_path, &path) {
            Ok(written) => {
                // A part file that stays is removed with the others at the end, which names
                // every one that still stays then.
                self.left_over
                    .extend(written.left_over.map(|left| left.beside(&part_shown)));
            }
            Err(error) => {
                // The part file is the only name of the bytes, or a second one; it goes, or
                // is named at the end.
                self.drop_part(&part_path, &part_shown);
                // Only a file that surely did not get its name is dropped from the journal:
                // a file that may have it stays in it, so that a roll back finds it.
                if error.stage() != WriteStage::Unclear {
                    self.note(json!({ "dropped": relative }))?;
                }
                return Err(published_error(relative, error));
            }
        }
        self.output_left = self.output_left.saturating_sub(facts.bytes);
        self.written.push(relative.to_owned());
        self.facts.insert(relative.to_owned(), facts.clone());
        Ok(facts)
    }

    /// Writes the report `bytes`, which marks the migration as finished, then publishes the
    /// project file (it waits as `legacy-import/easylabs.toml` until then), and clears the part
    /// files and the lock. The journal stays: it names every file the migration wrote.
    ///
    /// The report is not counted in the budget for output: it has a bound of its own, which
    /// the caller keeps. Only once the project file is published does the folder look like
    /// a project; a stop before leaves a folder whose migration is incomplete
    /// ([`resume::migration_state`]).
    ///
    /// Returns the part files that could not be removed, each with the reason, named by
    /// their paths inside the new folder. The migration is complete all the same.
    pub(crate) fn finish(mut self, bytes: &[u8]) -> Result<Vec<LeftOver>, LegacyError> {
        self.output_left = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
        if let Err(error) = self.write(&format!("{IMPORT_FOLDER}/{REPORT}"), bytes) {
            return Err(error.leaving(self.abandon()));
        }
        if let Err(error) = self.publish_project() {
            return Err(error.leaving(self.abandon()));
        }
        let root = self.root.clone();
        // The lock ends with the target.
        let stays = self.abandon();
        if stays.is_empty() {
            // Only an empty folder goes; a folder that holds something stays, and so does
            // the folder of the part files when it cannot go: it holds nothing then.
            let _ = fs::remove_dir(root.join(IMPORT_FOLDER).join(TEMP));
        }
        // The lock file is no temporary file: one that stays is taken again by the next
        // migration, never mistaken for a file of the project.
        let _ = fs::remove_file(root.join(IMPORT_FOLDER).join(LOCK));
        Ok(stays.into_iter().map(crate::error::named_inside).collect())
    }

    /// The part files that stay so far, each with the reason, named by their paths inside
    /// the new folder: for a migration that stops with an error. The part files are
    /// removed first where they can be.
    pub(crate) fn abandon(mut self) -> Vec<LeftOver> {
        let temp = format!("{IMPORT_FOLDER}/{TEMP}");
        let mut stays = clear_part_files(&self.root, &temp, &self.attempt);
        for earlier in std::mem::take(&mut self.left_over) {
            let known = stays.iter().any(|left| left.path == earlier.path);
            if !known && fs::symlink_metadata(&earlier.path).is_ok() {
                stays.push(earlier);
            }
        }
        stays
    }

    /// Removes the part file `path` of a file that is not published; one that stays is
    /// named at the end.
    fn drop_part(&mut self, path: &Path, shown: &str) {
        if let Err(error) = fs::remove_file(path)
            && !easylabs_ir::nothing_at(path, &error)
        {
            self.left_over.push(left_over(path, shown, &error));
        }
    }

    /// Publishes the waiting project file as `easylabs.toml`, never over a file of that
    /// name. A waiting file that cannot be removed afterwards is named at the end.
    fn publish_project(&mut self) -> Result<(), LegacyError> {
        let waiting = format!("{IMPORT_FOLDER}/{PENDING}");
        let facts = self
            .facts
            .get(&waiting)
            .cloned()
            .ok_or_else(|| LegacyError::Write {
                path: crate::error::Place::inside(PROJECT),
                detail: "the project file was not written before".into(),
            })?;
        let from = inside(&self.root, &waiting)?;
        let to = inside(&self.root, PROJECT)?;
        self.note(json!({"write": PROJECT, "sha256": facts.sha256, "bytes": facts.bytes}))?;
        match publish_temporary_file(&from, &to) {
            Ok(written) => {
                self.left_over
                    .extend(written.left_over.map(|left| left.beside(&waiting)));
                Ok(())
            }
            Err(error) => {
                // The waiting file stays where it is; only a project file that surely did
                // not get its name is dropped from the journal.
                if error.stage() != WriteStage::Unclear {
                    self.note(json!({ "dropped": PROJECT }))?;
                }
                Err(published_error(PROJECT, error))
            }
        }
    }

    /// A new part file, opened for writing, and its path.
    fn part(&mut self) -> Result<(File, PathBuf), LegacyError> {
        loop {
            self.parts += 1;
            let name = format!("{}-{}.part", self.attempt, self.parts);
            let relative = format!("{IMPORT_FOLDER}/{TEMP}/{name}");
            let path = inside(&self.root, &relative)?;
            match OpenOptions::new().write(true).create_new(true).open(&path) {
                Ok(file) => return Ok((file, path)),
                Err(error) if error.kind() == ErrorKind::AlreadyExists => {}
                Err(error) => return Err(write_error(&relative, &error)),
            }
        }
    }

    /// Adds `line` to the journal and flushes it to disk.
    fn note(&mut self, line: serde_json::Value) -> Result<(), LegacyError> {
        let path = format!("{IMPORT_FOLDER}/{JOURNAL}");
        let mut text = line.to_string();
        text.push('\n');
        self.journal
            .write_all(text.as_bytes())
            .and_then(|()| flush_file(&self.journal))
            .map_err(|error| write_error(&path, &error))
    }
}

/// Copies `source` into `part`, at most `limit` bytes, and flushes it to disk.
fn fill(
    mut part: File,
    source: &mut dyn Read,
    limit: u64,
    relative: &str,
) -> Result<FileFacts, LegacyError> {
    let mut hasher = Sha256::new();
    let mut buffer = vec![0_u8; 64 * 1024];
    let mut total: u64 = 0;
    loop {
        let read = match source.read(&mut buffer) {
            Ok(0) => break,
            Ok(read) => read,
            Err(error) if error.kind() == ErrorKind::Interrupted => continue,
            Err(error) => {
                return Err(LegacyError::Read {
                    path: crate::error::Place::inside(relative),
                    detail: error.to_string().into(),
                });
            }
        };
        total = total.saturating_add(u64::try_from(read).unwrap_or(u64::MAX));
        if total > limit {
            return Err(LegacyError::TooLarge {
                path: crate::error::Place::inside(relative),
                limit,
            });
        }
        let chunk = buffer.get(..read).unwrap_or_default();
        hasher.update(chunk);
        part.write_all(chunk)
            .map_err(|error| write_error(relative, &error))?;
    }
    flush_file(&part).map_err(|error| write_error(relative, &error))?;
    Ok(FileFacts {
        sha256: hasher
            .finalize()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect(),
        bytes: total,
    })
}

/// The path of `relative` inside `root`, refused if it leaves the folder or passes through
/// a link.
pub(crate) fn inside(root: &Path, relative: &str) -> Result<PathBuf, LegacyError> {
    resolve_in_project(root, relative, usize::MAX).map_err(|error| path_error(relative, &error))
}

/// Makes the folder `relative` and every folder on the way, none of them a link.
fn make_folder(root: &Path, relative: &str) -> Result<(), LegacyError> {
    let mut folder = String::new();
    for part in relative.split('/') {
        if !folder.is_empty() {
            folder.push('/');
        }
        folder.push_str(part);
        let path = inside(root, &folder)?;
        match fs::create_dir(&path) {
            Ok(()) => {}
            Err(error)
                if error.kind() == ErrorKind::AlreadyExists
                    && fs::symlink_metadata(&path).is_ok_and(|found| found.is_dir()) => {}
            Err(error) => return Err(write_error(&folder, &error)),
        }
    }
    Ok(())
}

impl Drop for Target {
    /// Closing the file would end the lock too, but perhaps only a moment later.
    fn drop(&mut self) {
        let _ = self.lock.unlock();
    }
}

/// Locks the file `lock`, which is named `relative`, or says that a migration holds it.
fn take_lock(lock: &File, relative: &str) -> Result<(), LegacyError> {
    for left in (0..LOCK_TRIES).rev() {
        match lock.try_lock() {
            Ok(()) => return Ok(()),
            Err(TryLockError::WouldBlock) if left > 0 => thread::sleep(LOCK_PAUSE),
            Err(TryLockError::WouldBlock) => break,
            Err(TryLockError::Error(error)) => return Err(write_error(relative, &error)),
        }
    }
    Err(LegacyError::Busy)
}

/// A name for an attempt that no other one has: 128 bits as hex digits. The standard library
/// takes its keys from the random numbers of the system.
fn new_attempt() -> String {
    let half = || RandomState::new().build_hasher().finish();
    format!("{:016x}{:016x}", half(), half())
}

/// Writes the name `attempt` into the file `lock`, in place of any other, and flushes it.
fn write_attempt(lock: &mut File, attempt: &str) -> std::io::Result<()> {
    lock.set_len(0)?;
    lock.seek(SeekFrom::Start(0))?;
    lock.write_all(attempt.as_bytes())?;
    flush_file(lock)
}

/// The name of the attempt in the file `lock`, which is named `relative`; `None` where the file
/// is empty, as an attempt leaves it that stopped at once. A file with anything else is none of
/// a migration ([`LegacyError::NotOurs`]).
pub(crate) fn read_attempt(lock: &mut File, relative: &str) -> Result<Option<String>, LegacyError> {
    const DIGITS: usize = 32;
    let mut bytes = Vec::new();
    // One byte more than a name has, so that a longer file is not taken for one.
    let read = lock.take(33).read_to_end(&mut bytes);
    read.map_err(|error| LegacyError::Read {
        path: crate::error::Place::inside(relative),
        detail: error.to_string().into(),
    })?;
    if bytes.is_empty() {
        return Ok(None);
    }
    let digits = bytes.iter().all(u8::is_ascii_hexdigit);
    match String::from_utf8(bytes) {
        Ok(name) if digits && name.len() == DIGITS => Ok(Some(name)),
        _ => Err(not_ours(relative)),
    }
}

/// The error for the file `relative`, which no migration wrote as it is.
pub(crate) fn not_ours(relative: &str) -> LegacyError {
    LegacyError::NotOurs {
        path: crate::error::Place::inside(relative),
    }
}

/// Whether a file named `name` is a part file of the attempt `attempt`.
pub(crate) fn is_part_of(name: &OsStr, attempt: &str) -> bool {
    let number = name
        .to_str()
        .and_then(|name| name.strip_prefix(attempt))
        .and_then(|rest| rest.strip_prefix('-'))
        .and_then(|rest| rest.strip_suffix(".part"));
    number.is_some_and(|number| {
        !number.is_empty() && number.bytes().all(|byte| byte.is_ascii_digit())
    })
}

/// Removes every part file of the attempt `attempt` directly inside the folder `relative`; a
/// link is removed itself, never what it points to. Every other file stays.
fn clear_folder(root: &Path, relative: &str, attempt: &str) -> Result<(), LegacyError> {
    let path = inside(root, relative)?;
    let entries = fs::read_dir(&path).map_err(|error| write_error(relative, &error))?;
    for entry in entries {
        let entry = entry.map_err(|error| write_error(relative, &error))?;
        let is_folder = entry
            .file_type()
            .is_ok_and(|kind| kind.is_dir() && !kind.is_symlink());
        if !is_folder && is_part_of(&entry.file_name(), attempt) {
            fs::remove_file(entry.path()).map_err(|error| write_error(relative, &error))?;
        }
    }
    Ok(())
}

/// Removes every part file of the attempt `attempt` directly inside the folder `relative` and
/// returns those that stay, each with the reason, named by their paths inside the new folder. A
/// folder in it stays, and so does every other file; a folder that cannot be read is named
/// itself.
fn clear_part_files(root: &Path, relative: &str, attempt: &str) -> Vec<LeftOver> {
    let folder = match inside(root, relative) {
        Ok(folder) => folder,
        Err(_) => return Vec::new(),
    };
    let entries = match fs::read_dir(&folder) {
        Ok(entries) => entries,
        Err(error) if easylabs_ir::nothing_at(&folder, &error) => return Vec::new(),
        Err(error) => return vec![left_over(&folder, relative, &error)],
    };
    let mut stays = Vec::new();
    for entry in entries {
        // A folder that cannot be read on to its end is named itself: what is in it may
        // stay.
        let entry = match entry {
            Ok(entry) => entry,
            Err(error) => {
                stays.push(left_over(&folder, relative, &error));
                break;
            }
        };
        let is_folder = entry
            .file_type()
            .is_ok_and(|kind| kind.is_dir() && !kind.is_symlink());
        if is_folder || !is_part_of(&entry.file_name(), attempt) {
            continue;
        }
        let shown = format!("{relative}/{}", entry.file_name().to_string_lossy());
        let path = entry.path();
        match fs::remove_file(&path) {
            Err(error) if !easylabs_ir::nothing_at(&path, &error) => {
                stays.push(left_over(&path, &shown, &error));
            }
            _ => {}
        }
    }
    stays
}

/// The part file at `path`, named `shown`, that could not be removed because of `error`.
fn left_over(path: &Path, shown: &str, error: &std::io::Error) -> LeftOver {
    LeftOver {
        path: path.display().to_string(),
        shown: crate::report::shorten(shown),
        reason: error.to_string(),
        kind: error.kind(),
        os_code: error.raw_os_error(),
    }
}

/// The error of publishing the file `relative` of the new folder.
fn published_error(relative: &str, error: WriteError) -> LegacyError {
    match error {
        WriteError::Exists { .. } => exists(relative),
        WriteError::Io { kind, .. } if is_full(kind) => drive_full(relative),
        other => LegacyError::Write {
            path: crate::error::Place::inside(relative),
            detail: other.to_string().into(),
        },
    }
}

/// The error for the file or folder `relative`, which is in the new folder already.
pub(crate) fn exists(relative: &str) -> LegacyError {
    LegacyError::Exists {
        path: crate::error::Place::inside(relative),
    }
}

/// Whether an error of `kind` says that nothing more fits on the drive, or not for this user.
fn is_full(kind: ErrorKind) -> bool {
    matches!(kind, ErrorKind::StorageFull | ErrorKind::QuotaExceeded)
}

fn drive_full(relative: &str) -> LegacyError {
    LegacyError::DriveFull {
        path: crate::error::Place::inside(relative),
    }
}

fn write_error(relative: &str, error: &std::io::Error) -> LegacyError {
    if is_full(error.kind()) {
        return drive_full(relative);
    }
    LegacyError::Write {
        path: crate::error::Place::inside(relative),
        detail: error.to_string().into(),
    }
}

/// The error of the importer for a refused path inside the new folder.
fn path_error(relative: &str, error: &PathError) -> LegacyError {
    let path = || crate::error::Place::inside(relative);
    match error {
        PathError::Invalid { .. } | PathError::Link { .. } | PathError::Outside { .. } => {
            LegacyError::Path {
                path: path(),
                reason: format!("{error} ({})", error.code()).into(),
            }
        }
        other => LegacyError::Write {
            path: path(),
            detail: format!("{other} ({})", other.code()).into(),
        },
    }
}
