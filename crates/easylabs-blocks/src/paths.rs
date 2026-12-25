//! Files of the folder `blocks`: names that cannot leave it, and reading and writing that
//! stays inside it.
//!
//! Every operation of this crate reaches the folder through one [`Folder`]: the folder is
//! checked to be a real folder (no link, no junction), opened and held open for as long as
//! the operation lasts. On Windows it is held without sharing the right to delete, so that
//! neither it nor a folder above it can be renamed or removed meanwhile: the path keeps
//! leading to the folder that was checked. A file is read through a handle that was opened
//! without following a link and checked as a plain file itself, so what is read is what was
//! checked. A file that has another name too (a hard link) is not read: it may be a file of
//! someone else that was given a name inside the project ([`BlocksError::OtherNames`]). A name
//! EasyLabs itself gave the file while it was made does not count as another one: it can stay
//! when another program holds the file or the program ends at that moment.
//! Writing never changes such a file: a file is written in one step under a new name that
//! then replaces the old one, so the other name keeps what it had.
//!
//! A change of the project ([`Folder::lock`]) also holds a lock of the operating system on
//! the file `blocks/.lock`, so that two changes, in one process or in two, never run at the
//! same time. The system releases the lock when the file is closed, also when a process
//! ends without cleaning up. The file is removed after each change as far as no other
//! change holds it open. A change waits for another one for [`LOCK_WAIT`] at most: whoever
//! holds the lock may hang, or be a program that is no part of EasyLabs.

use crate::{BLOCKS_FOLDER, BlocksError, names};
use easylabs_ir::{
    BlockId, LeftOver, OwnFile, ReadError, RetryLimits, WriteError, WriteOptions, WriteStage,
    check_identifier, is_temporary_of, remove_left_over, remove_own,
    rename_file as rename_in_one_step, write_atomic,
};
use std::{
    ffi::OsStr,
    fs::{self, File, Metadata, OpenOptions, TryLockError},
    io::{self, Read},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

/// File names Windows reserves for devices, whatever their extension: the list of the path
/// rule of `easylabs-ir`, which that crate does not export, and `COM0` and `LPT0`, which
/// Windows names as reserved too. (The superscript forms such as `COM¹` cannot occur: a
/// file name here is ASCII.)
const DEVICE_NAMES: [&str; 26] = [
    "con", "conin$", "conout$", "prn", "aux", "nul", "com0", "com1", "com2", "com3", "com4",
    "com5", "com6", "com7", "com8", "com9", "lpt0", "lpt1", "lpt2", "lpt3", "lpt4", "lpt5", "lpt6",
    "lpt7", "lpt8", "lpt9",
];

/// The file in the folder `blocks` whose lock a change holds. It starts with a dot, so it
/// is no file of any block: an id starts with a letter or `_`.
pub(crate) const LOCK: &str = ".lock";

/// How long a change waits for the lock of another one. A change takes a fraction of a
/// second, so several of them in a row are waited for.
const LOCK_WAIT: Duration = Duration::from_secs(10);

/// The pause between two tries to take the lock.
const LOCK_POLL: Duration = Duration::from_millis(5);

/// Checks that `name` is a plain file name directly inside the folder `blocks`.
///
/// It follows the rule of [`check_identifier`]: it starts with an ASCII letter or `_` and
/// holds only letters, digits, `_`, `-` and `.`, so it has no separator, no drive and no
/// `..`. Like the path rule of `easylabs-ir`, it does not end in a dot and is not the name
/// of a Windows device, so that it names the same file everywhere.
pub(crate) fn check_file_name(name: &str, max_bytes: usize) -> Result<(), String> {
    check_identifier(name, max_bytes)
        .map_err(|fault| format!("it is not a plain file name: {fault}"))?;
    if name.ends_with('.') {
        return Err("it ends in a dot".to_owned());
    }
    let stem = name.split('.').next().unwrap_or(name).to_ascii_lowercase();
    if DEVICE_NAMES.contains(&stem.as_str()) {
        return Err("it is the name of a Windows device".to_owned());
    }
    Ok(())
}

/// The folder `blocks` of the project at `root`.
pub(crate) fn blocks_folder(root: &Path) -> PathBuf {
    root.join(BLOCKS_FOLDER)
}

/// A file of the folder `blocks` as the project names it: `blocks/<name>`.
pub(crate) fn shown(name: &str) -> String {
    format!("{BLOCKS_FOLDER}/{name}")
}

/// The error of an operation on `name` that the operating system refused.
pub(crate) fn io_error(name: &str, operation: &'static str, error: &io::Error) -> BlocksError {
    BlocksError::Io {
        path: shown(name),
        operation,
        detail: error.to_string(),
    }
}

/// The refusal of a folder `blocks` that is no real folder.
fn not_a_folder(operation: &'static str) -> BlocksError {
    BlocksError::Io {
        path: BLOCKS_FOLDER.to_owned(),
        operation,
        detail: "it is not a folder, or it is a link; the blocks of a project live in a real \
                 folder inside the project"
            .to_owned(),
    }
}

/// The refusal of a file that is no plain file.
fn not_plain(name: &str, operation: &'static str) -> BlocksError {
    BlocksError::Io {
        path: shown(name),
        operation,
        detail: "it is not a plain file (a folder or a link); EasyLabs reads only plain files \
                 inside the folder \"blocks\""
            .to_owned(),
    }
}

/// How many names the open file `file`, whose metadata is `opened`, has: more than one for
/// a hard link.
fn names_of(file: &File, opened: &Metadata) -> io::Result<u64> {
    #[cfg(windows)]
    {
        let _ = opened;
        winapi_util::file::information(file).map(|information| information.number_of_links())
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let _ = file;
        Ok(opened.nlink())
    }
    #[cfg(not(any(windows, unix)))]
    {
        let _ = (file, opened);
        Ok(1)
    }
}

/// `FILE_ATTRIBUTE_REPARSE_POINT`: links, junctions and every other redirection.
#[cfg(windows)]
const REPARSE_ATTRIBUTE: u32 = 0x400;

/// Whether `metadata`, taken without following links or of an open handle, describes a
/// link of any kind.
fn is_link(metadata: &Metadata) -> bool {
    #[cfg(windows)]
    let redirects = {
        use std::os::windows::fs::MetadataExt;
        metadata.file_attributes() & REPARSE_ATTRIBUTE != 0
    };
    #[cfg(not(windows))]
    let redirects = false;
    metadata.file_type().is_symlink() || redirects
}

/// Whether `checked`, the metadata of a path, and `opened`, the metadata of the handle
/// opened at it, are the same entry. On Windows the handle is opened on the entry itself,
/// not on what a link points to, and is checked on its own.
fn same_entry(checked: &Metadata, opened: &Metadata) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        checked.dev() == opened.dev() && checked.ino() == opened.ino()
    }
    #[cfg(not(unix))]
    {
        let _ = (checked, opened);
        true
    }
}

/// The sharing a held folder grants others: `FILE_SHARE_READ | FILE_SHARE_WRITE`, without
/// the right to delete, so that it can be neither renamed nor removed while it is held.
#[cfg(windows)]
const SHARE_NO_DELETE: u32 = 0x1 | 0x2;
/// The sharing a file that is read grants others: everything, so that reading never keeps
/// a change from giving a file its new name.
#[cfg(windows)]
const SHARE_ALL: u32 = 0x1 | 0x2 | 0x4;
/// `FILE_FLAG_OPEN_REPARSE_POINT`: a link is opened itself, not followed.
#[cfg(windows)]
const OPEN_REPARSE_POINT: u32 = 0x0020_0000;
/// `FILE_FLAG_BACKUP_SEMANTICS`: a folder can be opened.
#[cfg(windows)]
const BACKUP_SEMANTICS: u32 = 0x0200_0000;

/// Opens the folder at `path`, without following a link, so that it can be held.
fn open_folder(path: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options
            .share_mode(SHARE_NO_DELETE)
            .custom_flags(OPEN_REPARSE_POINT | BACKUP_SEMANTICS);
    }
    options.open(path)
}

/// Opens the file at `path` for reading, without following a link at it.
fn open_for_reading(path: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options
            .share_mode(SHARE_ALL)
            .custom_flags(OPEN_REPARSE_POINT);
    }
    options.open(path)
}

/// What reading a file of the folder `blocks` found.
pub(crate) enum Found {
    /// The bytes of the file.
    Bytes(Vec<u8>),
    /// There is no such file.
    Missing,
}

/// Whether a read takes a file that has another name too.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OtherNames {
    /// It is refused: it may be a file of someone else.
    Refused,
    /// It is read.
    Allowed,
}

/// The most files of one name whose writing was not finished that are looked at.
const MOST_PENDING: usize = 256;

/// The bytes the reads of one load of a project may still take, all files together.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Budget {
    total: u64,
    left: u64,
}

impl Budget {
    /// A budget of `total` bytes.
    pub fn new(total: u64) -> Self {
        Self { total, left: total }
    }

    /// No budget beyond the limit of each file.
    pub fn unbounded() -> Self {
        Self::new(u64::MAX)
    }
}

/// The folder `blocks` of a project, held open for one operation; see the module
/// documentation. A project without the folder has a `Folder` that holds nothing: every
/// file of it is missing.
#[derive(Debug)]
pub(crate) struct Folder {
    /// The path of the folder.
    path: PathBuf,
    /// The folder, held open; `None` if there is none.
    held: Option<File>,
    /// The lock of a change, if this is one.
    lock: Option<File>,
}

impl Folder {
    /// Holds the folder `blocks` of the project at `root` for reading.
    ///
    /// # Errors
    ///
    /// [`BlocksError::Io`] if it is a link, a junction or a file, or cannot be opened.
    pub(crate) fn open(root: &Path) -> Result<Self, BlocksError> {
        let path = blocks_folder(root);
        let held = hold(&path, "read")?;
        Ok(Self {
            path,
            held,
            lock: None,
        })
    }

    /// Holds the folder `blocks` of the project at `root` for a change and takes its lock,
    /// waiting up to [`LOCK_WAIT`] for another change that holds it. With `create`, a missing
    /// folder is created; without, a missing folder is held as missing and takes no lock.
    ///
    /// # Errors
    ///
    /// As [`Folder::open`], [`BlocksError::Io`] if the folder cannot be created or the lock
    /// cannot be taken, and [`BlocksError::Busy`] if another change does not give it up.
    pub(crate) fn lock(root: &Path, create: bool) -> Result<Self, BlocksError> {
        let path = blocks_folder(root);
        // `create_dir_all` follows a link that is already there to see whether it leads to a
        // folder. A link it cannot follow (its target is gone, or the session may not go
        // through a junction) fails as "already exists"; something that is there is judged
        // below, so that a link is refused as a link.
        if create
            && let Err(error) = fs::create_dir_all(&path)
            && fs::symlink_metadata(&path).is_err()
        {
            return Err(BlocksError::Io {
                path: BLOCKS_FOLDER.to_owned(),
                operation: "created",
                detail: error.to_string(),
            });
        }
        let held = hold(&path, "written")?;
        let lock = match &held {
            Some(_) => Some(take_lock(&path, LOCK_WAIT)?),
            None => None,
        };
        Ok(Self { path, held, lock })
    }

    /// Whether the folder exists.
    pub(crate) fn exists(&self) -> bool {
        self.held.is_some()
    }

    /// The path of the file `name` of the held folder, after checking once more that the
    /// path of the folder still names a real folder; `None` if there is no folder.
    fn file(&self, name: &str, operation: &'static str) -> Result<Option<PathBuf>, BlocksError> {
        if self.held.is_none() {
            return Ok(None);
        }
        match fs::symlink_metadata(&self.path) {
            Ok(metadata) if metadata.file_type().is_dir() && !is_link(&metadata) => {
                Ok(Some(self.path.join(name)))
            }
            Ok(_) => Err(not_a_folder(operation)),
            Err(error) => Err(BlocksError::Io {
                path: BLOCKS_FOLDER.to_owned(),
                operation,
                detail: error.to_string(),
            }),
        }
    }

    /// The path of the file `name` for a change; the folder has to exist.
    fn file_to_change(&self, name: &str, operation: &'static str) -> Result<PathBuf, BlocksError> {
        self.file(name, operation)?.ok_or_else(|| {
            io_error(
                name,
                operation,
                &io::Error::new(io::ErrorKind::NotFound, "the folder \"blocks\" is missing"),
            )
        })
    }

    /// The names of the entries of the folder, as far as they are text; none if there is
    /// no folder. `keep` decides which names are kept; listing stops with
    /// [`BlocksError::TooManyBlocks`] as soon as more than `limit` are kept.
    pub(crate) fn names(
        &self,
        keep: impl Fn(&str) -> bool,
        limit: usize,
    ) -> Result<Vec<String>, BlocksError> {
        let Some(path) = self.file("", "listed")? else {
            return Ok(Vec::new());
        };
        let entries = fs::read_dir(path).map_err(|error| io_error("", "listed", &error))?;
        let mut names = Vec::new();
        for entry in entries {
            let entry = entry.map_err(|error| io_error("", "listed", &error))?;
            if let Some(name) = entry.file_name().to_str()
                && keep(name)
            {
                names.push(name.to_owned());
                if names.len() > limit {
                    return Err(BlocksError::TooManyBlocks {
                        found: names.len(),
                        limit,
                    });
                }
            }
        }
        names.sort();
        Ok(names)
    }

    /// Reads the file `name`, at most `max_bytes` bytes.
    ///
    /// The name has passed [`check_file_name`]. A link is refused even if it points to a
    /// file inside the project, and so is anything that is not a plain file.
    pub(crate) fn read_file(&self, name: &str, max_bytes: u64) -> Result<Found, BlocksError> {
        self.read_file_in(name, max_bytes, &mut Budget::unbounded())
    }

    /// Reads the file `name` like [`Folder::read_file`], and takes its bytes from `budget`.
    /// A file larger than what is left of the budget is not read:
    /// [`BlocksError::LoadBudget`].
    pub(crate) fn read_file_in(
        &self,
        name: &str,
        max_bytes: u64,
        budget: &mut Budget,
    ) -> Result<Found, BlocksError> {
        self.read(name, max_bytes, budget, OtherNames::Refused)
    }

    /// Reads the file `name` like [`Folder::read_file`], also if it has another name too:
    /// only to compare it with a text this program wrote, never to load it.
    pub(crate) fn read_with_other_names(
        &self,
        name: &str,
        max_bytes: u64,
    ) -> Result<Found, BlocksError> {
        let mut budget = Budget::unbounded();
        self.read(name, max_bytes, &mut budget, OtherNames::Allowed)
    }

    fn read(
        &self,
        name: &str,
        max_bytes: u64,
        budget: &mut Budget,
        other_names: OtherNames,
    ) -> Result<Found, BlocksError> {
        let Some(path) = self.file(name, "read")? else {
            return Ok(Found::Missing);
        };
        let checked = match fs::symlink_metadata(&path) {
            Ok(metadata) => metadata,
            Err(error) if easylabs_ir::nothing_at(&path, &error) => return Ok(Found::Missing),
            Err(error) => return Err(io_error(name, "read", &error)),
        };
        if !checked.file_type().is_file() || is_link(&checked) {
            return Err(not_plain(name, "read"));
        }
        forced::meddle(&path);
        let file = match open_for_reading(&path) {
            Ok(file) => file,
            Err(error) if easylabs_ir::nothing_at(&path, &error) => return Ok(Found::Missing),
            // What was swapped in after the check may be what cannot be opened.
            Err(_)
                if fs::symlink_metadata(&path)
                    .is_ok_and(|now| !now.file_type().is_file() || is_link(&now)) =>
            {
                return Err(not_plain(name, "read"));
            }
            Err(error) => return Err(io_error(name, "read", &error)),
        };
        // From here on every check is made on the file that was opened, and it is read
        // through the same handle.
        let opened = file
            .metadata()
            .map_err(|error| io_error(name, "read", &error))?;
        if !opened.is_file() || is_link(&opened) || !same_entry(&checked, &opened) {
            return Err(not_plain(name, "read"));
        }
        // A file with another name (a hard link) may be the file of someone else.
        if other_names == OtherNames::Refused
            && self
                .has_another_name(name, &file)
                .map_err(|error| io_error(name, "read", &error))?
        {
            return Err(BlocksError::OtherNames { file: shown(name) });
        }
        let limit = max_bytes.min(budget.left);
        let mut bytes = Vec::new();
        file.take(limit.saturating_add(1))
            .read_to_end(&mut bytes)
            .map_err(|error| io_error(name, "read", &error))?;
        let length = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
        if length <= limit {
            budget.left = budget.left.saturating_sub(length);
            return Ok(Found::Bytes(bytes));
        }
        if limit < max_bytes {
            return Err(BlocksError::LoadBudget {
                file: shown(name),
                limit: budget.total,
            });
        }
        let error = ReadError::TooLarge {
            limit: usize::try_from(max_bytes).unwrap_or(usize::MAX),
        };
        Err(BlocksError::Io {
            path: shown(name),
            operation: "read",
            detail: format!("{} {error}", error.code()),
        })
    }

    /// Reads the file `name` as UTF-8 text; a missing file is an error.
    pub(crate) fn read_text(
        &self,
        block: &BlockId,
        name: &str,
        max_bytes: u64,
        budget: &mut Budget,
    ) -> Result<String, BlocksError> {
        match self.read_file_in(name, max_bytes, budget)? {
            Found::Bytes(bytes) => String::from_utf8(bytes).map_err(|_| BlocksError::Io {
                path: shown(name),
                operation: "read",
                detail: "it is not UTF-8 text".to_owned(),
            }),
            Found::Missing => Err(BlocksError::SourceMissing {
                block: block.clone(),
                file: shown(name),
            }),
        }
    }

    /// Writes the file `name` in one step.
    ///
    /// Returns the temporary file of the write if it could not be removed, named by its path
    /// inside the project; only a new file (`overwrite` off) can leave one behind.
    pub(crate) fn write_file(
        &self,
        block: &BlockId,
        name: &str,
        bytes: &[u8],
        overwrite: bool,
    ) -> Result<Option<LeftOver>, BlocksError> {
        let failed = |error: io::Error, stage: WriteStage| BlocksError::Write {
            block: block.clone(),
            error: Box::new(WriteError::Io {
                path: shown(name),
                operation: "writing",
                detail: error.to_string(),
                kind: error.kind(),
                os_code: error.raw_os_error(),
                stage,
                attempts: 1,
                shown: shown(name),
                left_over: None,
            }),
        };
        let step = forced::before().map_err(|error| failed(error, WriteStage::NothingWritten))?;
        let path = self.file_to_change(name, "written")?;
        forced::meddle(&path);
        let written = write_atomic(&path, bytes, WriteOptions { overwrite }).map_err(|error| {
            BlocksError::Write {
                block: block.clone(),
                error: Box::new(error),
            }
        })?;
        forced::after(step).map_err(|error| failed(error, WriteStage::Unclear))?;
        Ok(written.left_over.map(|left| left.beside(&shown(name))))
    }

    /// Gives the file `from` the name `to` in one step, replacing a file of that name.
    pub(crate) fn rename_file(&self, from: &str, to: &str) -> Result<(), BlocksError> {
        let step = forced::before().map_err(|error| io_error(to, "replaced", &error))?;
        let source = self.file_to_change(from, "replaced")?;
        let target = self.file_to_change(to, "replaced")?;
        let replace = WriteOptions { overwrite: true };
        rename_in_one_step(&source, &target, replace, &RetryLimits::default()).map_err(
            |error| BlocksError::Io {
                path: shown(to),
                operation: "replaced",
                detail: error.to_string(),
            },
        )?;
        forced::after(step).map_err(|error| io_error(to, "replaced", &error))
    }

    /// Gives the file `from` the free name `to`: whatever has that name, also something
    /// another program puts there at the same moment, is never replaced, and the call fails.
    pub(crate) fn name_new_file(&self, from: &str, to: &str) -> Result<(), BlocksError> {
        let step = forced::before().map_err(|error| io_error(to, "named", &error))?;
        let source = self.file_to_change(from, "named")?;
        let target = self.file_to_change(to, "named")?;
        let keep = WriteOptions { overwrite: false };
        rename_in_one_step(&source, &target, keep, &RetryLimits::default()).map_err(|error| {
            BlocksError::Io {
                path: shown(to),
                operation: "named",
                detail: error.to_string(),
            }
        })?;
        forced::after(step).map_err(|error| io_error(to, "named", &error))
    }

    /// The files that hold the file `name` of a new block under a name of their own
    /// ([`names::own_pending`]), sorted, at most [`MOST_PENDING`]. A folder that cannot be
    /// listed has none.
    pub(crate) fn own_pending_files(&self, name: &str) -> Vec<String> {
        let Ok(Some(folder)) = self.file("", "listed") else {
            return Vec::new();
        };
        let Ok(entries) = fs::read_dir(folder) else {
            return Vec::new();
        };
        let mut found: Vec<String> = entries
            .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
            .filter(|candidate| names::is_own_pending(candidate, name))
            .take(MOST_PENDING)
            .collect();
        found.sort();
        found
    }

    /// Whether the open file `file` of the name `name` has a name EasyLabs did not give
    /// it.
    ///
    /// A new file is made under a name of its own and gets `name` as its second name before
    /// the first one goes: the temporary name of the write, or the name a file of a new block
    /// waits under. The first name stays if another program holds the file, or if the program
    /// ends between the two steps. Only names of that form in this folder that hold this very
    /// file are passed over; every other name refuses it.
    fn has_another_name(&self, name: &str, file: &File) -> io::Result<bool> {
        if names_of(file, &file.metadata()?)? <= 1 {
            return Ok(false);
        }
        let ours = self.names_while_made(name, OwnFile::of_open(file)?)?;
        // Asked again: a name of ours can have gone since.
        Ok(names_of(file, &file.metadata()?)? > ours.saturating_add(1))
    }

    /// How many names of the form a file of the name `name` has while it is made hold the file
    /// `own`, at most [`MOST_PENDING`].
    fn names_while_made(&self, name: &str, own: OwnFile) -> io::Result<u64> {
        let mut found = 0;
        for entry in fs::read_dir(&self.path)? {
            let entry = entry?;
            let candidate = entry.file_name();
            let while_made = is_temporary_of(&candidate, OsStr::new(name))
                || candidate
                    .to_str()
                    .is_some_and(|candidate| names::is_own_pending(candidate, name));
            if while_made && OwnFile::of_name(&entry.path()).is_ok_and(|other| other == own) {
                found += 1;
                if found >= MOST_PENDING {
                    break;
                }
            }
        }
        Ok(u64::try_from(found).unwrap_or(u64::MAX))
    }

    /// Whether the names `one` and `other` certainly are two names of one file.
    pub(crate) fn same_file(&self, one: &str, other: &str) -> bool {
        let file = |name: &str| {
            let path = self.file(name, "looked at").ok()??;
            OwnFile::of_name(&path).ok()
        };
        file(one).is_some_and(|one| file(other) == Some(one))
    }

    /// Whether the name `name` holds something that is certainly not a file of `length`
    /// bytes: a folder, a link or a file of another length.
    pub(crate) fn holds_another(&self, name: &str, length: usize) -> bool {
        let Ok(Some(path)) = self.file(name, "looked at") else {
            return false;
        };
        fs::symlink_metadata(path).is_ok_and(|found| {
            !found.file_type().is_file() || u64::try_from(length).ok() != Some(found.len())
        })
    }

    /// Removes the file `name` only if it has exactly the content `bytes`, and only that
    /// very file: one another program puts under the name meanwhile stays. Another name the
    /// file has, such as a temporary one that could not be removed, stays too. Says whether
    /// nothing with that content has the name now.
    pub(crate) fn remove_if_same(&self, name: &str, bytes: &[u8]) -> bool {
        let Ok(Some(path)) = self.file(name, "removed") else {
            return false;
        };
        // Which file it is, read before its content: the file removed is the one compared.
        let Ok(file) = OwnFile::of_name(&path) else {
            return !self.taken(name);
        };
        let limit = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
        match self.read_with_other_names(name, limit) {
            Ok(Found::Bytes(found)) if found == bytes => {
                remove_own(&path, file, &RetryLimits::default()).is_ok()
            }
            Ok(_) => true,
            Err(_) => self.holds_another(name, bytes.len()),
        }
    }

    /// Removes the temporary files that writing the file `name` left behind, as far as
    /// possible.
    pub(crate) fn remove_left_over(&self, name: &str) {
        if let Ok(Some(path)) = self.file(name, "removed") {
            let _ = remove_left_over(&path, &RetryLimits::default());
        }
    }

    /// Whether something has the name `name` in the folder: a file, a folder or a link. A
    /// name that cannot be looked at, or a folder that is no real folder any more, counts
    /// as taken.
    pub(crate) fn taken(&self, name: &str) -> bool {
        let path = match self.file(name, "looked at") {
            Ok(Some(path)) => path,
            Ok(None) => return false,
            Err(_) => return true,
        };
        match fs::symlink_metadata(path) {
            Ok(_) => true,
            Err(error) => error.kind() != io::ErrorKind::NotFound,
        }
    }

    /// Removes the file `name`; a missing file is no error.
    pub(crate) fn remove_file(&self, name: &str) -> Result<(), BlocksError> {
        let step = forced::before().map_err(|error| io_error(name, "removed", &error))?;
        if let Some(path) = self.file(name, "removed")? {
            match fs::remove_file(&path) {
                Ok(()) => {}
                Err(error) if easylabs_ir::nothing_at(&path, &error) => {}
                Err(error) => return Err(io_error(name, "removed", &error)),
            }
        }
        forced::after(step).map_err(|error| io_error(name, "removed", &error))
    }
}

impl Drop for Folder {
    /// Releases the lock of a change and removes the lock file, see [`give_up`].
    fn drop(&mut self) {
        if let Some(lock) = self.lock.take() {
            give_up(lock, &self.path.join(LOCK), || {});
        }
    }
}

/// Releases `lock`, which a change holds on the lock file at `path`, and removes that file.
/// `between` runs between the two steps.
///
/// On Windows a file that is open cannot be removed. So the lock goes first, and the file stays
/// if another change has it open. Elsewhere the file goes first, while the lock still holds: a
/// change that has the file open then notices that it has no name any more and takes the lock
/// anew. The other way round, that change could take the lock in between and see the name; the
/// file would lose it a moment later, and a third change would make and lock a new file while the
/// second one is still at work.
fn give_up(lock: File, path: &Path, between: impl FnOnce()) {
    if cfg!(windows) {
        drop(lock);
        between();
        let _ = fs::remove_file(path);
    } else {
        let _ = fs::remove_file(path);
        between();
        drop(lock);
    }
}

/// Holds the folder at `path`: `None` if it is missing, an error if it is no real folder.
fn hold(path: &Path, operation: &'static str) -> Result<Option<File>, BlocksError> {
    let io = |error: io::Error| BlocksError::Io {
        path: BLOCKS_FOLDER.to_owned(),
        operation,
        detail: error.to_string(),
    };
    let checked = match fs::symlink_metadata(path) {
        Ok(metadata) => metadata,
        Err(error) if easylabs_ir::nothing_at(path, &error) => return Ok(None),
        Err(error) => return Err(io(error)),
    };
    if !checked.file_type().is_dir() || is_link(&checked) {
        return Err(not_a_folder(operation));
    }
    forced::meddle(path);
    let folder = open_folder(path).map_err(io)?;
    let opened = folder.metadata().map_err(io)?;
    if !opened.is_dir() || is_link(&opened) || !same_entry(&checked, &opened) {
        return Err(not_a_folder(operation));
    }
    Ok(Some(folder))
}

/// Opens the lock file of the folder at `folder`, creating it, without following a link.
fn open_lock(path: &Path) -> io::Result<File> {
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // Without the right to delete: while any change has the file open, it keeps its
        // name, so every change locks the same file.
        OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .share_mode(SHARE_NO_DELETE)
            .custom_flags(OPEN_REPARSE_POINT)
            .open(path)
    }
    #[cfg(not(windows))]
    {
        loop {
            // A new file is made without following a link; an existing one is opened only if
            // its name is a plain file, which the caller checks again on the handle.
            match OpenOptions::new()
                .read(true)
                .write(true)
                .create_new(true)
                .open(path)
            {
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
                opened => return opened,
            }
            let opened = fs::symlink_metadata(path).and_then(|checked| {
                if !checked.file_type().is_file() {
                    return Err(io::Error::other("it is not a plain file"));
                }
                forced::meddle(path);
                OpenOptions::new().read(true).write(true).open(path)
            });
            match opened {
                // The change that made it has just ended and removed it, so it is made anew.
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                opened => return opened,
            }
        }
    }
}

/// Opens the lock file like [`open_lock`], and tries again for a moment while it cannot be
/// opened because another change is just removing it: on Windows a file whose removal is
/// under way cannot be opened ("access denied"), and a moment later it is gone. Other
/// programs that hold a file for a moment, such as a virus scanner, give the same errors;
/// how long to try comes from [`RetryLimits::default`].
fn open_lock_waiting(path: &Path) -> io::Result<File> {
    let limits = RetryLimits::default();
    let start = Instant::now();
    let mut pause = limits.first_pause;
    loop {
        match open_lock(path) {
            Err(error) if passes(&error) && start.elapsed() + pause < limits.total => {
                std::thread::sleep(pause);
                pause = (pause * 2).min(limits.longest_pause);
            }
            opened => return opened,
        }
    }
}

/// Whether `error` can pass by itself: on Windows "access denied" (5), a sharing violation
/// (32) and a lock violation (33), as `easylabs-ir` tries them again when it writes.
fn passes(error: &io::Error) -> bool {
    #[cfg(windows)]
    {
        error
            .raw_os_error()
            .is_some_and(|code| matches!(code, 5 | 32 | 33))
    }
    #[cfg(not(windows))]
    {
        error.kind() == io::ErrorKind::Interrupted
    }
}

/// Takes the lock of the folder at `folder`, waiting up to `wait` for another change to
/// finish.
fn take_lock(folder: &Path, wait: Duration) -> Result<File, BlocksError> {
    let failed = |error: io::Error| io_error(LOCK, "locked", &error);
    let path = folder.join(LOCK);
    let start = Instant::now();
    loop {
        let file = open_lock_waiting(&path).map_err(failed)?;
        let opened = file.metadata().map_err(failed)?;
        if !opened.is_file() || is_link(&opened) {
            return Err(not_plain(LOCK, "locked"));
        }
        loop {
            match file.try_lock() {
                Ok(()) => break,
                Err(TryLockError::Error(error)) => return Err(failed(error)),
                Err(TryLockError::WouldBlock) if start.elapsed() < wait => {
                    std::thread::sleep(LOCK_POLL);
                }
                Err(TryLockError::WouldBlock) => {
                    return Err(BlocksError::Busy {
                        seconds: wait.as_secs(),
                    });
                }
            }
        }
        // The change before may have removed the file between opening and locking; then
        // this lock is on a file without a name, which excludes nobody, and the lock is
        // taken anew. (On Windows a file that is open cannot be removed.)
        match fs::symlink_metadata(&path) {
            Ok(named) if !is_link(&named) && same_entry(&named, &opened) => return Ok(file),
            Ok(_) | Err(_) => continue,
        }
    }
}

/// Faults the tests of this crate force at a step that changes the folder `blocks`:
/// writing, renaming or removing a file. Outside the tests nothing fails here.
#[cfg(test)]
pub(crate) mod forced {
    use std::{cell::Cell, io};

    /// Which step fails, and how. Steps are counted from 0 since the last [`plan`].
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub(crate) enum Fault {
        /// The step does nothing and fails; the steps after it work.
        Fails(usize),
        /// The step takes effect, but reports that it failed.
        FailsAfter(usize),
        /// The step and every step after it fail: the program stops before the step.
        StopsAt(usize),
    }

    thread_local! {
        static FAULT: Cell<Option<Fault>> = const { Cell::new(None) };
        static STEPS: Cell<usize> = const { Cell::new(0) };
    }

    /// Plans `fault` for the steps from now on, counted from 0.
    pub(crate) fn plan(fault: Option<Fault>) {
        FAULT.set(fault);
        STEPS.set(0);
    }

    /// The steps since the last [`plan`].
    pub(crate) fn steps() -> usize {
        STEPS.get()
    }

    fn forced() -> io::Error {
        io::Error::other("a fault forced by a test")
    }

    /// Counts a step; fails if it is planned to fail before it takes effect.
    pub(super) fn before() -> io::Result<usize> {
        let step = STEPS.get();
        STEPS.set(step + 1);
        match FAULT.get() {
            Some(Fault::Fails(at)) if at == step => Err(forced()),
            Some(Fault::StopsAt(at)) if step >= at => Err(forced()),
            _ => Ok(step),
        }
    }

    /// Fails if the step `step` is planned to fail after it took effect.
    pub(super) fn after(step: usize) -> io::Result<()> {
        match FAULT.get() {
            Some(Fault::FailsAfter(at)) if at == step => Err(forced()),
            _ => Ok(()),
        }
    }

    /// What a test does to the file system right before a path of the folder `blocks` is
    /// opened or written: between the check and the use.
    type Meddler = Box<dyn FnMut(&std::path::Path)>;

    thread_local! {
        static MEDDLER: std::cell::RefCell<Option<Meddler>> =
            const { std::cell::RefCell::new(None) };
    }

    /// Lets `meddler` change the file system on this thread each time a path has been
    /// checked and is about to be used; `None` stops it.
    pub(crate) fn meddle_with(meddler: Option<Meddler>) {
        MEDDLER.with(|cell| *cell.borrow_mut() = meddler);
    }

    /// Called between checking `path` and using it.
    pub(super) fn meddle(path: &std::path::Path) {
        MEDDLER.with(|cell| {
            if let Some(meddler) = cell.borrow_mut().as_mut() {
                meddler(path);
            }
        });
    }
}

/// Outside the tests, no step is forced to fail.
#[cfg(not(test))]
mod forced {
    use std::io;

    #[inline]
    pub(super) fn before() -> io::Result<usize> {
        Ok(0)
    }

    #[inline]
    pub(super) fn after(_step: usize) -> io::Result<()> {
        Ok(())
    }

    #[inline]
    pub(super) fn meddle(_path: &std::path::Path) {}
}

#[cfg(test)]
mod tests {
    use super::{LOCK, check_file_name, give_up, take_lock};
    use std::{
        fs,
        time::{Duration, Instant},
    };

    /// A change that never ends, or another program that holds the lock file, must not keep
    /// the next change waiting without end.
    #[test]
    fn a_lock_that_is_not_given_up_is_waited_for_only_so_long() {
        let name = format!("easylabs-blocks-lock-{}", std::process::id());
        let folder = std::env::temp_dir().join(name);
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).expect("the folder is created");
        let wait = Duration::from_millis(200);
        let held = take_lock(&folder, wait).expect("nobody holds the lock");

        let start = Instant::now();
        let error = take_lock(&folder, wait).expect_err("the lock is held");
        assert!(start.elapsed() >= wait, "it gave up too early");
        assert_eq!(error.code(), "EL-BLOCKS-036", "{error}");

        // A lock that is given up in time is taken.
        let other = std::thread::spawn({
            let folder = folder.clone();
            move || take_lock(&folder, Duration::from_secs(60)).map(drop)
        });
        std::thread::sleep(wait);
        drop(held);
        let taken = other.join().expect("the thread ends");
        assert_eq!(taken, Ok(()));
        fs::remove_file(folder.join(LOCK)).expect("the lock file is removed");
        fs::remove_dir(&folder).expect("the folder is removed");
    }

    /// The next change tries the lock at any moment, also in the middle of the end of this one.
    /// It must not get the lock on a file that keeps its name only for that moment: a third
    /// change would lock a new file, and two would run at the same time.
    #[test]
    fn a_lock_that_is_given_up_is_never_taken_on_a_file_that_is_about_to_go() {
        let name = format!("easylabs-blocks-lock-order-{}", std::process::id());
        let folder = std::env::temp_dir().join(name);
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).expect("the folder is created");
        let path = folder.join(LOCK);
        let mut next = None;

        let held = take_lock(&folder, Duration::ZERO).expect("nobody holds the lock");
        give_up(held, &path, || {
            next = take_lock(&folder, Duration::ZERO).ok();
        });
        if next.is_some() {
            let third = take_lock(&folder, Duration::ZERO);
            assert!(third.is_err(), "two changes have the lock");
        }
        drop(next);
        fs::remove_dir_all(&folder).expect("the folder is removed");
    }

    /// A change removes its lock file when it ends, which can be just before the next one opens
    /// it. (On Windows a file that somebody has open cannot be removed.)
    #[cfg(not(windows))]
    #[test]
    fn a_lock_file_that_goes_just_before_it_is_opened_is_made_anew() {
        let name = format!("easylabs-blocks-lock-gone-{}", std::process::id());
        let folder = std::env::temp_dir().join(name);
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).expect("the folder is created");
        fs::write(folder.join(LOCK), "").expect("the lock file of the change before");
        super::forced::meddle_with(Some(Box::new(|path| {
            fs::remove_file(path).expect("the change before removes it");
        })));
        let taken = take_lock(&folder, Duration::from_millis(200));
        super::forced::meddle_with(None);
        drop(taken.expect("the lock is free"));
        assert!(folder.join(LOCK).is_file(), "it was made anew");
        fs::remove_dir_all(&folder).expect("the folder is removed");
    }

    #[test]
    fn only_plain_names_inside_the_folder_pass() {
        for good in [
            "my.relu.formula",
            "a",
            "_x-1.rhai",
            "my.leaky.origin.formula",
        ] {
            assert_eq!(check_file_name(good, 64), Ok(()), "{good}");
        }
        for bad in [
            "",
            "../x",
            "..",
            ".x",
            "a/b",
            "a\\b",
            "c:x",
            "/x",
            "x.",
            "con",
            "CON.txt",
            "lpt9.rhai",
            "com0.rhai",
            "LPT0.block.json",
            "their~1.rha",
            "a b",
            "\u{e4}.rhai",
        ] {
            assert!(check_file_name(bad, 64).is_err(), "{bad}");
        }
        assert!(check_file_name("abcdef", 5).is_err());
    }
}
