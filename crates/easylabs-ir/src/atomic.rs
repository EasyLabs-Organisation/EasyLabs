//! Writing a file in one step, so that no reader ever sees half of it.
//!
//! This module is the one place of EasyLabs that gives a file its final name:
//! [`write_atomic`] and the writes from a stream built on it, [`publish_temporary_file`],
//! [`rename_file`] and [`move_over`]. A test of the workspace looks for every other call that
//! could. On every path through them, also when a step fails, when another program acts
//! between two steps, and on a file system without hard links, they keep these rules:
//!
//! - Without `overwrite` nothing that this write did not make is ever replaced or removed.
//!   Every step that removes, links or renames says which file it may act on, by its
//!   [`Identity`], also when it is tried again after another program held it up: a file
//!   another program put under the name in the meantime is never touched. Where the number of
//!   a file that is gone can be given to the next one, the file that gets the name is kept
//!   open until it has it ([`Pin`](crate::disk::Pin)), so that no other file passes for it.
//! - The content of a file reaches the disk before the file gets its final name. Only
//!   [`move_over`] leaves that to its caller.
//! - Wherever the program stops, the target holds its old state or its whole new content.
//!   What else is on the disk then is a temporary file named as [`TEMPORARY_SUFFIX`] says,
//!   which [`remove_left_over`](crate::remove_left_over) finds. One exception is left: on
//!   a file system without hard links, a stop between claiming the name and renaming onto
//!   it leaves an empty file under the name. When the power fails instead, the file system
//!   has to keep its folders whole, as those with a journal do. FAT and exFAT have none:
//!   there the old and the new file can both be lost at that moment.
//! - Whatever stays once a call has returned is named: in [`Written::left_over`], in
//!   [`WriteError::left_over`], or by the [`WriteStage`] of the error.
//! - The [`WriteStage`] of an error says what the target holds now, and nothing else. A step
//!   can take effect and report an error all the same, as when the connection to a network
//!   drive drops before the answer arrives: after every error the write looks which file has
//!   the names now. Where the system does not say, the stage is [`WriteStage::Unclear`],
//!   never "unchanged".
//!
//! Every call to the file system goes through [`Disk`](crate::disk::Disk), so that tests
//! play every outcome of every step against a model of the file system.

use crate::{
    LeftOver, RetryLimits, WriteError, WriteStage, Written,
    came_to::{Came, Holds, Naming, holds, settle},
    disk::{
        Disk, Found, Identity, Pin, REAL, Removal, Temporary, create_locked, nothing_has_the_name,
        says_no_hard_links, with_steps,
    },
    left_over::{InFlight, kept_name},
    retry::{Tried, retry},
    write_error::Failed,
};
use std::{
    cell::Cell,
    ffi::OsStr,
    fs::File,
    io::{self, ErrorKind, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU32, Ordering},
};

/// The end of the name of the temporary file a write goes through.
///
/// The temporary file of `recipe.json` is `.recipe.json.<process>.<number>.tmp` in the same
/// folder. A write that was interrupted can leave one behind; it never has the name of a
/// real file, and [`remove_left_over`](crate::remove_left_over) removes it.
///
/// The temporary name is longer than the name of the target by the dot in front, the
/// number of the process, the number of the write, the dots between them and this suffix:
/// 7 characters and the digits of both numbers, 9 to 27 characters together. Where a name
/// may be at most 255 long (UTF-16 units on NTFS, bytes on ext4), a target whose name is
/// longer than 255 minus these cannot be written: the write fails before anything has the
/// name of the target ([`WriteStage::NothingWritten`]), although the system would accept
/// the name itself. A target name of at most 228 can always be written.
pub const TEMPORARY_SUFFIX: &str = ".tmp";

/// How often a write looks for a free name for its temporary file.
const TEMPORARY_NAME_ATTEMPTS: u32 = 1_000;

/// How [`write_atomic`] treats a file that is already there.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WriteOptions {
    /// Whether an existing file is replaced. Without it, an existing file is an error.
    pub overwrite: bool,
}

/// Writes `bytes` to the file at `path` in one step.
///
/// The bytes go to a temporary file in the same folder, are flushed to the disk, and only
/// then get the name `path`. A reader sees the old state or the whole new file, never a
/// part, and a crash leaves at most a temporary file behind (see [`TEMPORARY_SUFFIX`]).
/// While a file is replaced on Windows, a reader can be told for a moment that there is no
/// such file; one that would take that for "nothing was saved yet" asks
/// [`look_patiently`](crate::look_patiently).
///
/// An existing file is replaced only with `overwrite`; without it the write fails with
/// [`WriteError::Exists`], also when another writer creates the file at the same moment and
/// also on a file system without hard links. An existing folder is never replaced. The
/// folder of `path` has to exist.
///
/// A temporary file that cannot be removed afterwards is never passed over: a finished
/// write names it in [`Written::left_over`], a failed one in [`WriteError::left_over`],
/// each with the reason, and [`remove_left_over`](crate::remove_left_over) removes it.
///
/// A step that another program holds up for a moment is tried again for the time of
/// [`RetryLimits::default`]; [`write_atomic_retrying`] takes the time from the caller.
pub fn write_atomic(
    path: &Path,
    bytes: &[u8],
    options: WriteOptions,
) -> Result<Written, WriteError> {
    write_atomic_retrying(path, bytes, options, &RetryLimits::default())
}

/// Writes `bytes` to the file at `path` in one step, as [`write_atomic`] does, and tries a
/// step that another program holds up for as long as `retry` allows.
///
/// Giving the temporary file its name, and removing it, can be refused for a moment on
/// Windows while a virus scanner or an indexer holds a file. Those steps are tried again;
/// every other step and every other error ends the write at once. A write that still fails
/// reports how far it had come in [`WriteError::stage`].
pub fn write_atomic_retrying(
    path: &Path,
    bytes: &[u8],
    options: WriteOptions,
    retry: &RetryLimits,
) -> Result<Written, WriteError> {
    write_through_temporary(path, options, retry, |file| {
        file.write_all(bytes)
            .map(|()| u64::try_from(bytes.len()).unwrap_or(u64::MAX))
            .map_err(|error| Failed::new("writing the temporary file", error))
    })
}

/// The steps of every write in one step: a temporary file next to `path`, filled by
/// `fill`, which returns the number of bytes it wrote, flushed, given the name `path` and
/// the folder flushed.
pub(crate) fn write_through_temporary(
    path: &Path,
    options: WriteOptions,
    retry_limits: &RetryLimits,
    fill: impl FnOnce(&mut dyn Write) -> Result<u64, Failed>,
) -> Result<Written, WriteError> {
    with_steps(|disk| write_through_temporary_with(path, options, retry_limits, disk, fill))
}

/// [`write_through_temporary`] on the file system `disk`.
pub(crate) fn write_through_temporary_with(
    path: &Path,
    options: WriteOptions,
    retry_limits: &RetryLimits,
    disk: &dyn Disk,
    fill: impl FnOnce(&mut dyn Write) -> Result<u64, Failed>,
) -> Result<Written, WriteError> {
    let Some(name) = path.file_name() else {
        return Err(WriteError::no_file_name(path));
    };
    if disk.is_folder(path) {
        return Err(WriteError::exists(path, WriteStage::NothingWritten));
    }
    // Until the end of this write, `remove_left_over` in this program leaves the temporary
    // file alone, also after the file is closed (`_in_flight`).
    let (temporary, mut file, _in_flight) =
        create_temporary(disk, path, name).map_err(|failed| failed.into_error(path))?;
    // The temporary file, told apart from every other: only it is ever named or removed.
    let ours = file.identity();
    let mut unwinding = RemoveOnUnwind {
        disk,
        temporary: &temporary,
        file: ours,
        armed: true,
    };
    let filled = fill(&mut *file).and_then(|bytes| {
        file.sync()
            .map(|()| bytes)
            .map_err(|error| Failed::new("flushing the temporary file", error))
    });
    // Until the file has its name, only the pin holds it: the handle that wrote it has a lock,
    // which keeps readers out on some drives.
    let pin = ours.map(|ours| disk.pin(&temporary, ours));
    drop(file);
    unwinding.disarm();
    let bytes = match filled {
        Ok(bytes) => bytes,
        Err(failed) => {
            drop(pin);
            let left_over = remove_temporary(&temporary, ours, None, retry_limits, disk);
            return Err(WriteError::io(path, failed, WriteStage::TargetUnchanged, 1)
                .with_left_over(left_over));
        }
    };
    if options.overwrite {
        let Tried { result, attempts } = retry(retry_limits, || {
            replace_unless_folder(disk, &temporary, ours, path)
        });
        drop(pin);
        if let Err(error) = replaced(path, "renaming the temporary file", result, attempts) {
            // Unless the rename took effect, the temporary name is the only name of the new
            // content: it goes.
            let left_over = remove_temporary(&temporary, ours, None, retry_limits, disk);
            return Err(error.with_left_over(left_over));
        }
        flush_folder(disk, path)?;
        return Ok(Written {
            bytes,
            left_over: None,
        });
    }
    let named = name_new(disk, &temporary, path, ours, retry_limits);
    drop(pin);
    match named {
        Ok(Named::Linked) => {
            // The temporary name is a second name of the new file now, and goes while the
            // target still names the file.
            let left_over = remove_temporary(&temporary, ours, Some(path), retry_limits, disk);
            flush_folder(disk, path).map_err(|error| error.with_left_over(left_over.clone()))?;
            Ok(Written { bytes, left_over })
        }
        Ok(Named::Renamed) => {
            flush_folder(disk, path)?;
            Ok(Written {
                bytes,
                left_over: None,
            })
        }
        Err(refused) => {
            let left_over = remove_temporary(&temporary, ours, None, retry_limits, disk);
            Err(refused.into_error(path).with_left_over(left_over))
        }
    }
}

/// The step that gives a new file its name without replacing anything.
const NAMING_THE_NEW_FILE: &str = "naming the new file";

/// Removes the temporary file if `fill` panics, so that a broken writer leaves nothing
/// behind. It acts only while the thread unwinds and is disarmed once `fill` returned.
/// Nobody can be told while a thread unwinds, so a temporary file that cannot be removed
/// then stays for [`remove_left_over`](crate::remove_left_over).
struct RemoveOnUnwind<'a> {
    disk: &'a dyn Disk,
    temporary: &'a Path,
    /// The temporary file; without it nothing tells it apart, and it stays.
    file: Option<Identity>,
    armed: bool,
}

impl RemoveOnUnwind<'_> {
    fn disarm(&mut self) {
        self.armed = false;
    }
}

impl Drop for RemoveOnUnwind<'_> {
    fn drop(&mut self) {
        if self.armed
            && std::thread::panicking()
            && let Some(file) = self.file
        {
            let _ = self.disk.remove(self.temporary, file, None);
        }
    }
}

/// Renames `from`, while it is the file `source`, onto `path`, which may be replaced,
/// unless `path` is a folder now: a folder answers with "access denied" on some systems,
/// which would be tried again in vain. An error means that nothing happened ([`settle`]).
fn replace_unless_folder(
    disk: &dyn Disk,
    from: &Path,
    source: Option<Identity>,
    path: &Path,
) -> io::Result<Came> {
    let Err(error) = disk.rename(from, source, path) else {
        return Ok(Came::Renamed);
    };
    settle(disk, Naming::Rename, from, source, path, error).map_err(|error| {
        if error.kind() != ErrorKind::NotFound && disk.is_folder(path) {
            io::Error::from(ErrorKind::AlreadyExists)
        } else {
            error
        }
    })
}

/// The outcome of [`replace_unless_folder`], tried `attempts` times: a name that is taken by
/// what may not be replaced is [`WriteError::Exists`], and a rename that may have taken
/// effect is [`WriteStage::Unclear`].
fn replaced(
    path: &Path,
    operation: &'static str,
    result: io::Result<Came>,
    attempts: u32,
) -> Result<(), WriteError> {
    let (error, stage) = match result {
        Ok(Came::Linked | Came::Renamed) => return Ok(()),
        Ok(Came::Unknown(error)) => (error, WriteStage::Unclear),
        Err(error) if error.kind() == ErrorKind::AlreadyExists => {
            return Err(WriteError::exists(path, WriteStage::TargetUnchanged));
        }
        Err(error) => (error, WriteStage::TargetUnchanged),
    };
    let failed = Failed::new(operation, error);
    Err(WriteError::io(path, failed, stage, attempts))
}

/// Removes the temporary name `temporary` while it names the temporary file `file`, and with
/// `keep` only while the name `keep` names that file too, trying again while another
/// program holds the file. Returns it with the reason if it stays. A name that is gone
/// already, or that another program gave to a file of its own, is not this write's to
/// report.
fn remove_temporary(
    temporary: &Path,
    file: Option<Identity>,
    keep: Option<&Path>,
    retry_limits: &RetryLimits,
    disk: &dyn Disk,
) -> Option<LeftOver> {
    let Some(file) = file else {
        let gone = disk
            .look(temporary)
            .is_err_and(|error| nothing_has_the_name(&error));
        return (!gone).then(|| LeftOver::new(temporary, &io::Error::other(NOT_TOLD_APART)));
    };
    match retry(retry_limits, || disk.remove(temporary, file, keep)).result {
        Ok(Removal::Removed | Removal::Other) => None,
        Ok(Removal::Alone) => Some(keep_only_name(temporary, file, retry_limits, disk)),
        Err(error) if nothing_has_the_name(&error) => None,
        // A removal can take effect and report an error too.
        Err(_) if holds(disk, temporary, file) == Holds::No => None,
        Err(error) => Some(LeftOver::new(temporary, &error)),
    }
}

/// Why a temporary file stays whose file the system cannot tell apart from others.
const NOT_TOLD_APART: &str =
    "the system cannot tell it apart from a file of another program, so it is left alone";

/// Gives the temporary file `temporary`, which is the file `file` and the only name of what
/// was written, the name [`kept_name`], so that no clean-up takes it for a left-over, and
/// returns it under the name it has then. The name holds the number of this process and one
/// no other write of it has; a name that is taken all the same is not replaced.
fn keep_only_name(
    temporary: &Path,
    file: Identity,
    retry_limits: &RetryLimits,
    disk: &dyn Disk,
) -> LeftOver {
    let kept = kept_name(temporary);
    let rename = || {
        let renamed = match disk.rename_free(temporary, Some(file), &kept) {
            // Only where the system has no rename that refuses a taken name.
            Err(error) if error.kind() == ErrorKind::Unsupported => match disk.look(&kept) {
                Ok(_) => Err(ErrorKind::AlreadyExists.into()),
                Err(look) if nothing_has_the_name(&look) => {
                    disk.rename(temporary, Some(file), &kept)
                }
                Err(look) => Err(look),
            },
            renamed => renamed,
        };
        renamed
            .map(|()| Came::Renamed)
            .or_else(|error| settle(disk, Naming::Rename, temporary, Some(file), &kept, error))
    };
    match retry(retry_limits, rename).result {
        Ok(_) => LeftOver::only_name(&kept),
        Err(_) => LeftOver::only_name(temporary),
    }
}

/// Flushes the folder of `path` after the target got its name.
pub(crate) fn flush_folder(disk: &dyn Disk, path: &Path) -> Result<(), WriteError> {
    disk.sync_folder(path).map_err(|error| {
        let failed = Failed::new("flushing the folder", error);
        WriteError::io(path, failed, WriteStage::Unclear, 1)
    })
}

/// Creates a new, empty file next to `path`, under a name no other write uses: the name of
/// the temporary files of [`write_atomic`] (see [`TEMPORARY_SUFFIX`]).
///
/// It is for a new file too large to be held in memory: the caller writes it and gives it
/// its name with [`publish_temporary_file`], which flushes it first. Until then the file
/// belongs to the caller, who removes it if the write fails. While the caller holds the
/// returned file open, [`remove_left_over`](crate::remove_left_over) leaves it alone. The
/// folder of `path` has to exist. [`write_atomic_from`](crate::write_atomic_from) and
/// [`write_atomic_by`](crate::write_atomic_by) do all of this in one call.
pub fn create_temporary_file(path: &Path) -> Result<(PathBuf, File), WriteError> {
    let Some(name) = path.file_name() else {
        return Err(WriteError::no_file_name(path));
    };
    // From here on the lock on the open file protects it, not the mark of this program.
    let created = temporary_names(&REAL, path, name, create_locked);
    let (temporary, file, _in_flight) = created.map_err(|failed| failed.into_error(path))?;
    Ok((temporary, file))
}

/// Why [`create_temporary_file_announced`] created no file.
#[derive(Debug)]
pub enum AnnouncedError<E> {
    /// The caller refused a name it was told about; no file has that name from this call.
    Announce(E),
    /// No temporary file could be created.
    Write(WriteError),
}

/// Creates a new, empty file next to `path` as [`create_temporary_file`] does, and tells
/// `announce` each name before a file is created under it.
///
/// It is for a caller that keeps a journal of the files it creates and wants every file named
/// in it before the file exists, so that the journal also tells the truth after the program
/// was killed. A name that is taken is announced and then passed over for the next one; an
/// error of `announce` ends the call with that error, and no file is created under the name
/// it was refused for.
pub fn create_temporary_file_announced<E>(
    path: &Path,
    announce: impl FnMut(&Path) -> Result<(), E>,
) -> Result<(PathBuf, File), AnnouncedError<E>> {
    let Some(name) = path.file_name() else {
        return Err(AnnouncedError::Write(WriteError::no_file_name(path)));
    };
    let announce = std::cell::RefCell::new(announce);
    let refused = std::cell::RefCell::new(None);
    let created = temporary_names(&REAL, path, name, |temporary| {
        if let Err(error) = (announce.borrow_mut())(temporary) {
            *refused.borrow_mut() = Some(error);
            return Err(io::Error::other(
                "the name was refused before the file was created",
            ));
        }
        create_locked(temporary)
    });
    match created {
        // From here on the lock on the open file protects it, not the mark of this program.
        Ok((temporary, file, _in_flight)) => Ok((temporary, file)),
        Err(error) => match refused.into_inner() {
            Some(refused) => Err(AnnouncedError::Announce(refused)),
            None => Err(AnnouncedError::Write(error.into_error(path))),
        },
    }
}

/// Gives `temporary`, a written file from [`create_temporary_file`], the name `path`,
/// unless something has that name.
///
/// The content of `temporary` is flushed to the disk first. As with [`write_atomic`]
/// without `overwrite`, nothing is ever replaced and no reader sees half of the file: a
/// taken name, also one taken by another writer at the same moment and also on a file
/// system without hard links, is [`WriteError::Exists`], and so is a folder. After a
/// failure `temporary` is left to the caller. After success the temporary name is gone,
/// or, if it could not be removed, named in [`Written::left_over`] with the reason. A step
/// another program holds up is tried again for the time of [`RetryLimits::default`];
/// [`publish_temporary_file_retrying`] takes it from the caller.
pub fn publish_temporary_file(temporary: &Path, path: &Path) -> Result<Written, WriteError> {
    publish_temporary_file_retrying(temporary, path, &RetryLimits::default())
}

/// Gives `temporary` the name `path` as [`publish_temporary_file`] does, and tries a step
/// that another program holds up for as long as `retry` allows.
pub fn publish_temporary_file_retrying(
    temporary: &Path,
    path: &Path,
    retry_limits: &RetryLimits,
) -> Result<Written, WriteError> {
    with_steps(|disk| publish_temporary_file_with(temporary, path, retry_limits, disk))
}

/// Gives the existing file `from` the name `to`, so that afterwards only `to` names it.
///
/// It is the way to move a file within its folder, such as setting a damaged file aside or
/// putting a finished copy in the place of the old one. The content of the file is flushed
/// to the disk first, so a file that was written without being flushed, such as the
/// partial copy of a download, never gets its new name before its content is safe. A
/// reader finds the file under `from` or under `to`, whole.
///
/// With `overwrite`, a file under `to` is replaced in one step. Without it nothing is ever
/// replaced, as with [`write_atomic`]: a taken name, also one another writer takes at the
/// same moment and also on a file system without hard links, is [`WriteError::Exists`] and
/// `from` stays as it was. Without `overwrite` the file first gets its second name `to`
/// with a hard link and then loses the name `from`; if `from` cannot be removed, the name
/// `to` is removed again, so that a failed move leaves the file under `from` alone. If
/// that fails too, the error says that the file has both names
/// ([`WriteStage::BothNames`]). Where the file system has no hard links, the file is
/// renamed without replacing anything (on Windows), or onto an empty file that claimed the
/// name `to`, and the name `from` is free at once: a file another program makes under it
/// afterwards is never touched. A folder is never replaced; both names have to be in the
/// same folder or at least on the same drive. If `from` and `to` already are two names of
/// one file, a move with `overwrite` leaves only `to` as well. Linux and macOS do nothing
/// when one of them is renamed onto the other, so there the name `from` is removed in a step
/// of its own.
///
/// The move acts only on the file that had the name `from` when it began, told apart by
/// the number the file system gives it: a file another program puts under `from` or `to`
/// while the move runs, also while a step waits to be tried again, is never moved, named or
/// removed. A system that cannot say which file a name holds makes the move fail before
/// anything is done.
///
/// A step that another program holds up is tried again for as long as `retry_limits`
/// allows. The message names `to` by its file name only.
pub fn rename_file(
    from: &Path,
    to: &Path,
    options: WriteOptions,
    retry_limits: &RetryLimits,
) -> Result<(), WriteError> {
    with_steps(|disk| rename_file_with(from, to, options, retry_limits, disk))
}

/// [`rename_file`] on the file system `disk`.
pub(crate) fn rename_file_with(
    from: &Path,
    to: &Path,
    options: WriteOptions,
    retry_limits: &RetryLimits,
    disk: &dyn Disk,
) -> Result<(), WriteError> {
    if to.file_name().is_none() {
        return Err(WriteError::no_file_name(to));
    }
    if disk.is_folder(to) {
        return Err(WriteError::exists(to, WriteStage::NothingWritten));
    }
    // What tells the file apart: every later step acts on this file only. Without it a
    // file another program put under the old name could not be told from it, and nothing
    // is moved.
    let moving = disk.identity(from).map_err(|error| {
        let failed = Failed::new("looking at the file", error);
        WriteError::io(to, failed, WriteStage::NothingWritten, 1)
    })?;
    let pin = disk.pin(from, moving);
    // The content is on the disk before it gets the new name.
    let Tried { result, attempts } = retry(retry_limits, || disk.sync_file(from));
    result.map_err(|error| {
        let failed = Failed::new("flushing the file", error);
        WriteError::io(to, failed, WriteStage::NothingWritten, attempts)
    })?;
    // A file another program put under the old name meanwhile was not flushed here, and
    // is not this move's to move.
    if disk.identity(from).ok() != Some(moving) {
        let error = crate::disk::source_replaced();
        let failed = Failed::new("flushing the file", error);
        return Err(WriteError::io(to, failed, WriteStage::NothingWritten, 1));
    }
    if options.overwrite {
        return replace_by(disk, from, moving, pin, to, retry_limits);
    }
    let named = name_new(disk, from, to, Some(moving), retry_limits);
    drop(pin);
    match named {
        // `from` is gone already; a file under that name now is someone else's.
        Ok(Named::Renamed) => return flush_folder(disk, to),
        Ok(Named::Linked) => {}
        Err(refused) => return Err(refused.into_error(to)),
    }
    // The file has both names now. The old one goes while it names the file and the new
    // one names it too, in each try.
    let Tried { result, attempts } = retry(retry_limits, || disk.remove(from, moving, Some(to)));
    let error = match result {
        Ok(Removal::Removed) => return flush_folder(disk, to),
        Err(error) if nothing_has_the_name(&error) => return flush_folder(disk, to),
        // The removal took effect although it reported an error.
        Err(_) if holds(disk, from, moving) == Holds::No => return flush_folder(disk, to),
        // Another program put a file of its own under the old name: it stays, and the
        // move is done.
        Ok(Removal::Other) => return flush_folder(disk, to),
        // Another program took the new name: the file is under its old name only.
        Ok(Removal::Alone) => return Err(WriteError::exists(to, WriteStage::TargetUnchanged)),
        Err(error) => error,
    };
    let failed = Failed::new("removing the old name", error);
    // The move did not happen: the new name goes again while both still name the file.
    let left = match retry(retry_limits, || disk.remove(to, moving, Some(from))).result {
        Ok(Removal::Removed | Removal::Other) => {
            let stage = WriteStage::TargetUnchanged;
            return Err(WriteError::io(to, failed, stage, attempts));
        }
        // Another program changed the old name: the new one is the only name of the file
        // now, and the move is done after all.
        Ok(Removal::Alone) => return flush_folder(disk, to),
        Err(left) => left,
    };
    // What the names hold counts, not that the removal reported an error.
    let (stage, note) = match (holds(disk, to, moving), holds(disk, from, moving)) {
        (Holds::No, _) => {
            let stage = WriteStage::TargetUnchanged;
            return Err(WriteError::io(to, failed, stage, attempts));
        }
        (_, Holds::No) => return flush_folder(disk, to),
        (Holds::Yes, Holds::Yes) => (WriteStage::BothNames, "the file has both names now"),
        _ => (WriteStage::Unclear, "the file may have both names now"),
    };
    Err(WriteError::io(to, failed, stage, attempts)
        .with_note(&format!("{note}, removing the new one failed: {left}")))
}

/// Gives the file `from` the name `to` in one step, in the place of a file that has it, so
/// that afterwards only `to` names it, as [`rename_file`] does with `overwrite`, but without
/// flushing the content first.
///
/// It is for a file whose content is on the disk already: one this crate wrote, or one that
/// has long been there. Flushing takes the right to write, which Windows gives nobody for the
/// file of a program that runs; such a file can be renamed all the same. A program that runs
/// can also be replaced, if its file has a second name (see
/// [`link_verified`](crate::link_verified)).
///
/// A folder is never replaced. A step that another program holds up is tried again for as long
/// as `retry_limits` allows. The message names `to` by its file name only.
///
/// # Errors
///
/// [`WriteError`]; the [`WriteStage`] says what `to` holds then.
pub fn move_over(from: &Path, to: &Path, retry_limits: &RetryLimits) -> Result<(), WriteError> {
    with_steps(|disk| {
        if to.file_name().is_none() {
            return Err(WriteError::no_file_name(to));
        }
        if disk.is_folder(to) {
            return Err(WriteError::exists(to, WriteStage::NothingWritten));
        }
        let moving = disk.identity(from).map_err(|error| {
            let failed = Failed::new("looking at the file", error);
            WriteError::io(to, failed, WriteStage::NothingWritten, 1)
        })?;
        let pin = disk.pin(from, moving);
        replace_by(disk, from, moving, pin, to, retry_limits)
    })
}

/// Gives the file `moving`, named `from` and kept by `pin`, the name `to`, in the place of a
/// file that has it.
fn replace_by(
    disk: &dyn Disk,
    from: &Path,
    moving: Identity,
    pin: Pin,
    to: &Path,
    retry_limits: &RetryLimits,
) -> Result<(), WriteError> {
    let Tried { result, attempts } = retry(retry_limits, || {
        replace_unless_folder(disk, from, Some(moving), to)
    });
    replaced(to, "renaming the file", result, attempts)?;
    // Outside Windows, renaming one name of a file onto another name of it does nothing and
    // reports success. The old name still holds the file then, and goes here.
    let stays = cfg!(not(windows)) && holds(disk, from, moving) == Holds::Yes;
    drop(pin);
    if stays {
        remove_old_name(disk, from, moving, to, retry_limits)?;
    }
    flush_folder(disk, to)
}

/// Removes the name `from` of the file `moving`, which has the name `to` too: the rest of a
/// move between two names of one file where the system leaves both.
fn remove_old_name(
    disk: &dyn Disk,
    from: &Path,
    moving: Identity,
    to: &Path,
    retry_limits: &RetryLimits,
) -> Result<(), WriteError> {
    let Tried { result, attempts } = retry(retry_limits, || disk.remove(from, moving, Some(to)));
    let error = match result {
        Ok(Removal::Removed | Removal::Other) => return Ok(()),
        // Another program took the new name: the file is under its old name only.
        Ok(Removal::Alone) => return Err(WriteError::exists(to, WriteStage::TargetUnchanged)),
        Err(error) if nothing_has_the_name(&error) => return Ok(()),
        Err(error) => error,
    };
    let (stage, note) = match holds(disk, from, moving) {
        // The removal took effect although it reported an error.
        Holds::No => return Ok(()),
        Holds::Yes => (WriteStage::BothNames, "the file has both names now"),
        Holds::Unknown => (WriteStage::Unclear, "the file may have both names now"),
    };
    let failed = Failed::new("removing the old name", error);
    Err(WriteError::io(to, failed, stage, attempts).with_note(note))
}

/// [`publish_temporary_file_retrying`] on the file system `disk`.
pub(crate) fn publish_temporary_file_with(
    temporary: &Path,
    path: &Path,
    retry_limits: &RetryLimits,
    disk: &dyn Disk,
) -> Result<Written, WriteError> {
    if path.file_name().is_none() {
        return Err(WriteError::no_file_name(path));
    }
    if disk.is_folder(path) {
        return Err(WriteError::exists(path, WriteStage::NothingWritten));
    }
    let bytes = match disk.look(temporary) {
        Ok(Found::File { length }) => length,
        Ok(_) => {
            let error = io::Error::new(ErrorKind::InvalidInput, "it is not a regular file");
            let failed = Failed::new("looking at the temporary file", error);
            return Err(WriteError::io(path, failed, WriteStage::NothingWritten, 1));
        }
        Err(error) => {
            let failed = Failed::new("looking at the temporary file", error);
            return Err(WriteError::io(path, failed, WriteStage::NothingWritten, 1));
        }
    };
    // The file the caller wrote, told apart from every other: only it gets the name.
    let ours = disk.identity(temporary).ok();
    let pin = ours.map(|ours| disk.pin(temporary, ours));
    // The content is on the disk before it gets its name, whatever the caller did.
    let Tried { result, attempts } = retry(retry_limits, || disk.sync_file(temporary));
    result.map_err(|error| {
        let failed = Failed::new("flushing the temporary file", error);
        WriteError::io(path, failed, WriteStage::NothingWritten, attempts)
    })?;
    let named = name_new(disk, temporary, path, ours, retry_limits);
    drop(pin);
    match named {
        Ok(Named::Linked) => {
            // The temporary name is a second name of the file now, and goes while the
            // target still names the file.
            let left_over = remove_temporary(temporary, ours, Some(path), retry_limits, disk);
            flush_folder(disk, path).map_err(|error| error.with_left_over(left_over.clone()))?;
            Ok(Written { bytes, left_over })
        }
        Ok(Named::Renamed) => {
            flush_folder(disk, path)?;
            Ok(Written {
                bytes,
                left_over: None,
            })
        }
        Err(refused) => Err(refused.into_error(path)),
    }
}

/// Creates the temporary file next to `path`, under a name no other write uses.
///
/// [`remove_left_over`](crate::remove_left_over) leaves the file alone: in this program
/// while the returned [`InFlight`] lives, from before the file exists on; in another
/// program while the file is open, since it is locked (see
/// [`create_locked`](crate::disk::create_locked)).
fn create_temporary<'d>(
    disk: &'d dyn Disk,
    path: &Path,
    name: &OsStr,
) -> Result<(PathBuf, Box<dyn Temporary + 'd>, InFlight), NotCreated> {
    temporary_names(disk, path, name, |temporary| {
        disk.create_temporary(temporary)
    })
}

/// Why no temporary file was created.
#[derive(Debug)]
struct NotCreated {
    error: io::Error,
    /// The empty file that has the temporary name all the same, or may have it: creating it
    /// took effect and reported an error. Nothing tells it apart any more, so it is named
    /// and not removed.
    left_over: Option<LeftOver>,
}

/// Whether the name `path`, under which creating a file reported an error, can hold the
/// empty file all the same: an empty file is there, or the system does not say what is. A
/// refused access or a name the system does not take says that nothing was created.
fn may_hold_an_empty_file(disk: &dyn Disk, path: &Path) -> bool {
    match disk.look(path) {
        Ok(found) => found == Found::File { length: 0 },
        Err(error) => {
            !nothing_has_the_name(&error)
                && !matches!(
                    error.kind(),
                    ErrorKind::PermissionDenied
                        | ErrorKind::InvalidFilename
                        | ErrorKind::InvalidInput
                        | ErrorKind::NotADirectory
                )
        }
    }
}

impl NotCreated {
    /// The error of a write to `path` that ended here.
    fn into_error(self, path: &Path) -> WriteError {
        let stage = if self.left_over.is_some() {
            WriteStage::TargetUnchanged
        } else {
            WriteStage::NothingWritten
        };
        let failed = Failed::new("creating the temporary file", self.error);
        WriteError::io(path, failed, stage, 1).with_left_over(self.left_over)
    }
}

/// Tries the names of temporary files of `path`, whose file name is `name`, with `create`
/// until one is free, and returns it with what `create` made and the mark of this program.
fn temporary_names<T>(
    disk: &dyn Disk,
    path: &Path,
    name: &OsStr,
    create: impl Fn(&Path) -> io::Result<T>,
) -> Result<(PathBuf, T, InFlight), NotCreated> {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let mut last_error = None;
    for _ in 0..TEMPORARY_NAME_ATTEMPTS {
        let number = NEXT.fetch_add(1, Ordering::Relaxed);
        let mut temporary_name = std::ffi::OsString::from(".");
        temporary_name.push(name);
        temporary_name.push(format!(
            ".{}.{number}{TEMPORARY_SUFFIX}",
            std::process::id()
        ));
        let temporary = path.with_file_name(temporary_name);
        let in_flight = InFlight::mark(&temporary);
        match create(&temporary) {
            Ok(made) => return Ok((temporary, made, in_flight)),
            Err(error) if error.kind() == ErrorKind::AlreadyExists => last_error = Some(error),
            Err(error) => {
                let left_over = may_hold_an_empty_file(disk, &temporary)
                    .then(|| LeftOver::new(&temporary, &error));
                return Err(NotCreated { error, left_over });
            }
        }
    }
    Err(NotCreated {
        error: last_error.unwrap_or_else(|| io::Error::other("no temporary name was tried")),
        left_over: None,
    })
}

/// How a new file got its name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Named {
    /// With a hard link: the file has its old name too, which the caller removes.
    Linked,
    /// By renaming onto the empty file that claimed the name: the old name is gone.
    Renamed,
}

/// Why a new file did not get its name.
#[derive(Debug)]
pub(crate) enum Refused {
    /// Something has the name, or took it at the same moment.
    Taken,
    /// A step failed. If the empty file that claimed the name could not be removed again,
    /// `claim_stays` says why.
    Failed {
        /// The step and the error of the system, as it came.
        failed: Failed,
        /// How many times the step was tried.
        attempts: u32,
        /// Why the empty file that claimed the name stays, if it does.
        claim_stays: Option<io::Error>,
    },
    /// A step reported an error, and the system does not say whether the file has the name.
    Unknown {
        /// The step and the error of the system, as it came.
        failed: Failed,
        /// How many times the step was tried.
        attempts: u32,
    },
}

impl Refused {
    fn failed(operation: &'static str, error: io::Error, attempts: u32) -> Self {
        Self::Failed {
            failed: Failed::new(operation, error),
            attempts,
            claim_stays: None,
        }
    }

    fn unknown(error: io::Error, attempts: u32) -> Self {
        Self::Unknown {
            failed: Failed::new(NAMING_THE_NEW_FILE, error),
            attempts,
        }
    }

    /// The error of a write to `path` that was refused so.
    fn into_error(self, path: &Path) -> WriteError {
        match self {
            Self::Taken => WriteError::exists(path, WriteStage::TargetUnchanged),
            Self::Unknown { failed, attempts } => {
                WriteError::io(path, failed, WriteStage::Unclear, attempts)
            }
            Self::Failed {
                failed,
                attempts,
                claim_stays: None,
            } => WriteError::io(path, failed, WriteStage::TargetUnchanged, attempts),
            Self::Failed {
                failed,
                attempts,
                claim_stays: Some(left),
            } => WriteError::io(path, failed, WriteStage::EmptyTarget, attempts).with_note(
                &format!("the empty file that claimed the name stays, removing it failed: {left}"),
            ),
        }
    }
}

/// Gives the file `from` the new name `path`, unless something has that name. A taken name
/// is [`Refused::Taken`]; nothing is ever replaced, on no file system and also not when
/// another writer takes the name at the same moment.
///
/// A hard link does this in one step on every file system that has hard links: it fails if
/// the name is taken. Where the file system has none, a rename that refuses a taken name
/// does it in one step, where the system has one (Windows, on every file system). Only
/// where neither exists is the name claimed first with an empty file
/// ([`claim_and_rename`]). Only an error that says the file system has no hard links leads
/// on from the hard link ([`falls_back`]); any other error is returned as it is. A denied
/// access is one of these, but the rename that refuses a taken name is tried first.
///
/// A step another program holds up is tried again for as long as `retry_limits` allows.
/// With `source`, the identity of the file to be named, a file another program put under
/// `from` in the meantime is never named: each try checks it. The caller keeps that file
/// pinned ([`Disk::pin`]), so that no file made meanwhile, such as the claim, passes for it. A
/// try that reports an error counts by what the names hold after it ([`settle`]).
pub(crate) fn name_new(
    disk: &dyn Disk,
    from: &Path,
    path: &Path,
    source: Option<Identity>,
    retry_limits: &RetryLimits,
) -> Result<Named, Refused> {
    // What has the name before the first step was not put there by this write, also when it
    // is a second name of the very file.
    if disk.look(path).is_ok() {
        return Err(Refused::Taken);
    }
    let rename_free = || match disk.rename_free(from, source, path) {
        Ok(()) => Ok(Came::Renamed),
        Err(error) => settle(disk, Naming::Rename, from, source, path, error),
    };
    let link = || {
        let Err(error) = disk.link(from, source, path) else {
            return Ok(Came::Linked);
        };
        match settle(disk, Naming::Link, from, source, path, error) {
            // Some servers of network drives say "access denied" where the file system
            // behind them has no hard links. The rename that refuses a taken name is as
            // safe; if it does nothing either, the refusal of the link counts.
            Err(denied) if access_denied(&denied) => match rename_free() {
                Err(taken) if taken.kind() == ErrorKind::AlreadyExists => Err(taken),
                Err(_) => Err(denied),
                came => came,
            },
            came => came,
        }
    };
    let Tried { result, attempts } = retry(retry_limits, link);
    match result {
        Ok(Came::Linked) => return Ok(Named::Linked),
        Ok(Came::Renamed) => return Ok(Named::Renamed),
        Ok(Came::Unknown(error)) => return Err(Refused::unknown(error, attempts)),
        Err(error) if error.kind() == ErrorKind::AlreadyExists => return Err(Refused::Taken),
        Err(error) if !falls_back(&error) => {
            return Err(Refused::failed(NAMING_THE_NEW_FILE, error, attempts));
        }
        Err(_) => {}
    }
    let Tried { result, attempts } = retry(retry_limits, rename_free);
    match result {
        Ok(Came::Linked | Came::Renamed) => Ok(Named::Renamed),
        Ok(Came::Unknown(error)) => Err(Refused::unknown(error, attempts)),
        Err(error) if error.kind() == ErrorKind::AlreadyExists => Err(Refused::Taken),
        Err(error) if error.kind() == ErrorKind::Unsupported => {
            claim_and_rename(disk, from, path, source, retry_limits)
        }
        Err(error) => Err(Refused::failed(NAMING_THE_NEW_FILE, error, attempts)),
    }
}

/// What one round of claiming and renaming came to.
enum Claimed {
    Renamed,
    Taken,
    /// The rename failed and the empty file that claimed the name stays.
    Stays {
        error: io::Error,
        left: io::Error,
    },
    /// The rename reported this error, and the system does not say whether it took effect.
    Unknown(io::Error),
}

/// Gives `from` the name `path` on a file system without hard links and without a rename
/// that refuses a taken name.
///
/// The name is claimed first by creating an empty file under it, which fails if anything
/// has the name: a file, a folder, a link, also one another writer created a moment
/// before. Only the empty file just created is then replaced by renaming `from` onto it, so
/// the file of someone else is never replaced. For that moment a reader can see an empty
/// file, never a part of the new one. If the rename fails, the empty file is removed again,
/// if it still is the one this write made, and the round is tried again while the error
/// can pass; if the empty file cannot be removed, the error says so. A stop of the program
/// between the two steps leaves the empty file behind.
///
/// Between the check that the claim is still this write's and the rename onto it another
/// program could put a file of its own in place of the claim; the rename would replace
/// it. No call of the standard library closes that moment, so this way is taken only where
/// the system offers neither of the two others.
///
/// The claim is not pinned, since some network drives refuse to replace a file that is open.
/// If another program removes it and makes an empty file of its own under the name, that file
/// can have the number of the claim and is then taken for it. A file that holds anything never
/// is.
fn claim_and_rename(
    disk: &dyn Disk,
    from: &Path,
    path: &Path,
    source: Option<Identity>,
    retry_limits: &RetryLimits,
) -> Result<Named, Refused> {
    // The step of the last round that failed, so that the error names it.
    let failed_step = Cell::new(NAMING_THE_NEW_FILE);
    let Tried { result, attempts } = retry(retry_limits, || {
        failed_step.set(CLAIMING_THE_NAME);
        if disk.look(path).is_ok() {
            return Ok(Claimed::Taken);
        }
        let claim = match disk.claim(path) {
            Ok(identity) => identity,
            Err(error) if error.kind() == ErrorKind::AlreadyExists => return Ok(Claimed::Taken),
            // A folder or a link answers some systems with "access denied": the name is
            // taken. A file that is being deleted answers so too, and is waited for.
            Err(_) if matches!(disk.look(path), Ok(Found::Folder | Found::Other)) => {
                return Ok(Claimed::Taken);
            }
            // The name was free a moment ago: claiming it can have taken effect and reported
            // an error. Nothing tells the empty file apart, so it stays and is named.
            Err(error) if may_hold_an_empty_file(disk, path) => {
                return Ok(Claimed::Stays {
                    error,
                    left: io::Error::other(NOT_TOLD_APART),
                });
            }
            Err(error) => return Err(error),
        };
        // Another program may have put a file of its own in place of the claim, or written
        // into it: then the name is its, and the rename would replace that file.
        if !still_claim(disk, path, claim) {
            return Ok(Claimed::Taken);
        }
        // Without what tells the claim apart, an empty file another program put in its
        // place looks the same: nothing is renamed onto it, and it stays.
        if claim.is_none() {
            return Ok(Claimed::Stays {
                error: io::Error::other(NOT_TOLD_APART),
                left: io::Error::other(NOT_TOLD_APART),
            });
        }
        failed_step.set(NAMING_THE_NEW_FILE);
        // A file another program put under the old name is not this write's to move: the
        // rename checks it.
        let Err(error) = disk.rename(from, source, path) else {
            return Ok(Claimed::Renamed);
        };
        let error = match settle(disk, Naming::Rename, from, source, path, error) {
            Ok(Came::Linked | Came::Renamed) => return Ok(Claimed::Renamed),
            // While the claim has the name, the rename onto it did not take effect.
            Ok(Came::Unknown(error))
                if claim.is_none_or(|claim| holds(disk, path, claim) != Holds::Yes) =>
            {
                return Ok(Claimed::Unknown(error));
            }
            Ok(Came::Unknown(error)) | Err(error) => error,
        };
        match remove_claim(disk, path, claim, retry_limits) {
            // The name is free again or someone else's: the round may be tried again, with
            // the error as the system gave it. A replaced source is not.
            None => Err(error),
            Some(left) => Ok(Claimed::Stays { error, left }),
        }
    });
    match result {
        Ok(Claimed::Renamed) => Ok(Named::Renamed),
        Ok(Claimed::Taken) => Err(Refused::Taken),
        Ok(Claimed::Unknown(error)) => Err(Refused::unknown(error, attempts)),
        Ok(Claimed::Stays { error, left }) => Err(Refused::Failed {
            failed: Failed::new(failed_step.get(), error),
            attempts,
            claim_stays: Some(left),
        }),
        Err(error) => Err(Refused::failed(failed_step.get(), error, attempts)),
    }
}

/// The step that claims the name of a new file on a file system without hard links.
const CLAIMING_THE_NAME: &str = "claiming the name of the new file";

/// Whether `path` still holds the empty file this write made to claim it, with the
/// identity `claim`. A claim whose identity could not be read counts as still there while
/// it is an empty regular file.
fn still_claim(disk: &dyn Disk, path: &Path, claim: Option<Identity>) -> bool {
    matches!(disk.look(path), Ok(Found::File { length: 0 }))
        && claim.is_none_or(|claim| disk.identity(path).is_ok_and(|now| now == claim))
}

/// Removes the empty file this write made to claim `path`, if it still is that file: an
/// empty regular file with the identity `claim` it had when it was made. Each try checks
/// that again, so that a file another program puts under the name while the removal waits
/// is never removed. Returns why it stays, if it does. A file that is gone, not empty or
/// another file is not this write's, and is left alone without a word.
fn remove_claim(
    disk: &dyn Disk,
    path: &Path,
    claim: Option<Identity>,
    retry_limits: &RetryLimits,
) -> Option<io::Error> {
    let Some(claim) = claim else {
        if !matches!(disk.look(path), Ok(Found::File { length: 0 })) {
            return None;
        }
        return Some(io::Error::other(
            "it cannot be told apart from an empty file of another program",
        ));
    };
    let tried = retry(retry_limits, || {
        // A claim another program wrote into holds its data and is its.
        if !matches!(disk.look(path)?, Found::File { length: 0 }) {
            return Ok(Removal::Other);
        }
        disk.remove(path, claim, None)
    });
    match tried.result {
        Ok(Removal::Removed | Removal::Other | Removal::Alone) => None,
        Err(error) if nothing_has_the_name(&error) => None,
        // The removal took effect although it reported an error, or another program put a
        // file of its own there or wrote into this one.
        Err(_) if holds(disk, path, claim) == Holds::No => None,
        Err(_) if matches!(disk.look(path), Ok(Found::File { length }) if length > 0) => None,
        Err(error) => Some(error),
    }
}

/// Whether `error` is the "access denied" of Windows (`ERROR_ACCESS_DENIED`), where a
/// rename that refuses a taken name exists on every file system.
fn access_denied(error: &io::Error) -> bool {
    cfg!(windows) && error.raw_os_error() == Some(5)
}

/// Whether `error`, returned by linking, leads on to a rename: only one that says that the
/// file system has no hard links.
fn falls_back(error: &io::Error) -> bool {
    says_no_hard_links(error)
}

#[cfg(test)]
mod tests {
    use super::falls_back;
    use crate::retry::may_pass;
    use std::io::{Error, ErrorKind};

    #[test]
    fn only_a_refusal_for_a_file_held_open_is_tried_again() {
        #[cfg(windows)]
        for code in [5, 32] {
            // ERROR_ACCESS_DENIED, ERROR_SHARING_VIOLATION
            assert!(may_pass(&Error::from_raw_os_error(code)), "{code}");
        }
        #[cfg(windows)]
        for code in [1, 2, 3, 50, 183] {
            // ERROR_INVALID_FUNCTION, _FILE_NOT_FOUND, _PATH_NOT_FOUND, _NOT_SUPPORTED,
            // _ALREADY_EXISTS
            assert!(!may_pass(&Error::from_raw_os_error(code)), "{code}");
        }
        for kind in [
            ErrorKind::PermissionDenied,
            ErrorKind::NotFound,
            ErrorKind::Unsupported,
            ErrorKind::Other,
        ] {
            // Without an operating system code nothing says that the file is held open.
            assert!(!may_pass(&Error::from(kind)), "{kind:?}");
        }
    }

    #[test]
    fn only_a_file_system_without_hard_links_makes_a_new_file_fall_back_to_renaming() {
        assert!(falls_back(&Error::from(ErrorKind::Unsupported)));
        #[cfg(windows)]
        for code in [1, 50] {
            // ERROR_INVALID_FUNCTION, ERROR_NOT_SUPPORTED
            assert!(falls_back(&Error::from_raw_os_error(code)), "{code}");
        }
        for kind in [
            ErrorKind::PermissionDenied,
            ErrorKind::NotFound,
            ErrorKind::InvalidInput,
            ErrorKind::Other,
        ] {
            assert!(!falls_back(&Error::from(kind)), "{kind:?}");
        }
        #[cfg(windows)]
        for code in [5, 3, 32] {
            // ERROR_ACCESS_DENIED, ERROR_PATH_NOT_FOUND, ERROR_SHARING_VIOLATION
            assert!(!falls_back(&Error::from_raw_os_error(code)), "{code}");
        }
    }
}

/// The rule that creating a new file never replaces what has its name, played on a file
/// system without hard links and against other writers.
#[cfg(test)]
mod new_name_tests {
    use super::{Named, Refused, name_new};
    use crate::{
        RetryLimits,
        disk::{Steps, real_link, real_remove, real_rename},
    };
    use std::{
        fs::{self, OpenOptions},
        io::{self, ErrorKind, Write},
        path::{Path, PathBuf},
        sync::{
            Arc, Barrier,
            atomic::{AtomicBool, AtomicU32, Ordering},
        },
    };

    /// A fresh folder that is removed when the value is dropped, also after a failure.
    struct Scratch(PathBuf);

    impl Scratch {
        fn new(test: &str) -> Self {
            static NEXT: AtomicU32 = AtomicU32::new(0);
            let folder = std::env::temp_dir().join(format!(
                "easylabs-ir-new-name-{test}-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir_all(&folder).unwrap();
            Self(folder)
        }

        /// A finished temporary file with `content`, under a name no other call gives, and
        /// the target next to it.
        fn pair(&self, name: &str, content: &[u8]) -> (PathBuf, PathBuf) {
            static NEXT: AtomicU32 = AtomicU32::new(0);
            let number = NEXT.fetch_add(1, Ordering::Relaxed);
            let temporary = self.0.join(format!(".{name}.1.{number}.tmp"));
            fs::write(&temporary, content).unwrap();
            (temporary, self.0.join(name))
        }

        fn names(&self) -> Vec<String> {
            let mut names: Vec<String> = fs::read_dir(&self.0)
                .unwrap()
                .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
                .collect();
            names.sort();
            names
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn unsupported(_: &Path, _: &Path) -> io::Result<()> {
        Err(ErrorKind::Unsupported.into())
    }

    /// A file system without hard links.
    const NO_LINKS: Steps<'static> = Steps {
        link: &unsupported,
        rename: &real_rename,
        remove: &real_remove,
    };

    /// What another writer does: creates `path` with `content` unless something has the
    /// name, and says whether it did.
    fn other_writer(path: &Path, content: &[u8]) -> bool {
        match OpenOptions::new().write(true).create_new(true).open(path) {
            Ok(mut file) => {
                file.write_all(content).unwrap();
                true
            }
            Err(_) => false,
        }
    }

    /// Gives `temporary` the new name `target` on `steps`, tried once, and says what that
    /// came to as an error of the system: a taken name is `AlreadyExists`, a failed step
    /// its own error, and an empty claim that stays is named in the message.
    fn publish_new_with(temporary: &Path, target: &Path, steps: &Steps<'_>) -> io::Result<Named> {
        match name_new(steps, temporary, target, None, &RetryLimits::NONE) {
            Ok(named) => Ok(named),
            Err(Refused::Taken) => Err(ErrorKind::AlreadyExists.into()),
            Err(Refused::Failed {
                failed,
                claim_stays: None,
                ..
            }) => Err(failed.error),
            Err(Refused::Failed {
                failed,
                claim_stays: Some(left),
                ..
            }) => Err(io::Error::new(
                failed.error.kind(),
                format!(
                    "{}; the empty file that claimed the name stays, removing it failed: {left}",
                    failed.error
                ),
            )),
            Err(Refused::Unknown { failed, .. }) => Err(failed.error),
        }
    }

    #[test]
    fn without_hard_links_a_free_name_is_given_and_the_temporary_name_goes() {
        let scratch = Scratch::new("free");
        for content in [&b""[..], b"x", &[7; 70_000]] {
            let (temporary, target) = scratch.pair("t", content);
            publish_new_with(&temporary, &target, &NO_LINKS).unwrap();
            assert_eq!(fs::read(&target).unwrap(), content);
            assert_eq!(scratch.names(), ["t"]);
            fs::remove_file(&target).unwrap();
        }
    }

    #[test]
    fn without_hard_links_a_taken_name_is_never_replaced() {
        let scratch = Scratch::new("taken");
        // A file, an empty file and a folder of that name.
        for theirs in [&b"theirs"[..], b""] {
            let (temporary, target) = scratch.pair("t", b"ours");
            fs::write(&target, theirs).unwrap();
            let error = publish_new_with(&temporary, &target, &NO_LINKS).unwrap_err();
            assert_eq!(error.kind(), ErrorKind::AlreadyExists, "{error:?}");
            assert_eq!(fs::read(&target).unwrap(), theirs);
            // The temporary file is left to the caller.
            assert_eq!(fs::read(&temporary).unwrap(), b"ours");
            fs::remove_file(&temporary).unwrap();
            fs::remove_file(&target).unwrap();
        }
        let (temporary, target) = scratch.pair("d", b"ours");
        fs::create_dir(&target).unwrap();
        assert!(publish_new_with(&temporary, &target, &NO_LINKS).is_err());
        assert!(target.is_dir());
        assert_eq!(fs::read(&temporary).unwrap(), b"ours");
    }

    #[test]
    fn without_hard_links_a_writer_who_comes_just_before_the_rename_keeps_its_file() {
        let scratch = Scratch::new("just-before");
        let (temporary, target) = scratch.pair("t", b"ours");
        let theirs = AtomicBool::new(false);
        // The other writer creates the file in the moment between every check and the
        // rename, the worst moment there is.
        let rename = |from: &Path, to: &Path| {
            theirs.store(other_writer(to, b"theirs"), Ordering::SeqCst);
            fs::rename(from, to)
        };
        let steps = Steps {
            link: &unsupported,
            rename: &rename,
            remove: &real_remove,
        };
        let ours = publish_new_with(&temporary, &target, &steps);
        let content = fs::read(&target).unwrap();
        if theirs.load(Ordering::SeqCst) {
            assert_eq!(
                content, b"theirs",
                "the file of the other writer was replaced"
            );
            assert_eq!(ours.unwrap_err().kind(), ErrorKind::AlreadyExists);
        } else {
            assert_eq!(content, b"ours");
            ours.unwrap();
        }
    }

    #[test]
    fn without_hard_links_a_writer_who_comes_with_the_link_keeps_its_file() {
        let scratch = Scratch::new("with-link");
        let (temporary, target) = scratch.pair("t", b"ours");
        let link = |_: &Path, to: &Path| {
            assert!(other_writer(to, b"theirs"));
            Err(ErrorKind::Unsupported.into())
        };
        let steps = Steps {
            link: &link,
            rename: &real_rename,
            remove: &real_remove,
        };
        let error = publish_new_with(&temporary, &target, &steps).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::AlreadyExists);
        assert_eq!(fs::read(&target).unwrap(), b"theirs");
    }

    #[test]
    fn without_hard_links_many_writers_of_one_new_file_leave_exactly_one_whole_file() {
        let scratch = Scratch::new("many");
        const WRITERS: usize = 8;
        for round in 0..40 {
            let target = scratch.0.join(format!("r{round}"));
            let barrier = Arc::new(Barrier::new(WRITERS));
            let writers: Vec<_> = (0..WRITERS)
                .map(|writer| {
                    let temporary = scratch.0.join(format!(".r{round}.{writer}.0.tmp"));
                    let content = vec![b'a' + u8::try_from(writer).unwrap(); 4096];
                    fs::write(&temporary, &content).unwrap();
                    let (target, barrier) = (target.clone(), Arc::clone(&barrier));
                    std::thread::spawn(move || {
                        barrier.wait();
                        let published = publish_new_with(&temporary, &target, &NO_LINKS);
                        let _ = fs::remove_file(&temporary);
                        (published, content)
                    })
                })
                .collect();
            let results: Vec<_> = writers.into_iter().map(|w| w.join().unwrap()).collect();
            let winners: Vec<_> = results.iter().filter(|(r, _)| r.is_ok()).collect();
            assert_eq!(
                winners.len(),
                1,
                "round {round}: {} writers won",
                winners.len()
            );
            for (result, _) in &results {
                if let Err(error) = result {
                    assert_eq!(error.kind(), ErrorKind::AlreadyExists, "{error:?}");
                }
            }
            assert_eq!(fs::read(&target).unwrap(), winners[0].1, "round {round}");
        }
    }

    #[test]
    fn without_hard_links_a_failed_rename_leaves_the_name_free_again() {
        let scratch = Scratch::new("rename-fails");
        let (temporary, target) = scratch.pair("t", b"ours");
        let rename = |_: &Path, _: &Path| Err(io::Error::from(ErrorKind::PermissionDenied));
        let steps = Steps {
            link: &unsupported,
            rename: &rename,
            remove: &real_remove,
        };
        let error = publish_new_with(&temporary, &target, &steps).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::PermissionDenied);
        assert!(!target.exists(), "nothing is left under the new name");
        assert_eq!(fs::read(&temporary).unwrap(), b"ours");
    }

    #[test]
    fn without_hard_links_an_empty_claim_that_cannot_be_removed_is_reported() {
        let scratch = Scratch::new("claim-stays");
        let (temporary, target) = scratch.pair("t", b"ours");
        let rename = |_: &Path, _: &Path| Err(io::Error::from(ErrorKind::PermissionDenied));
        let remove = |_: &Path| Err(io::Error::other("held by another program"));
        let steps = Steps {
            link: &unsupported,
            rename: &rename,
            remove: &remove,
        };
        let error = publish_new_with(&temporary, &target, &steps).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::PermissionDenied);
        let text = error.to_string();
        assert!(
            text.contains("claimed the name") && text.contains("held by another program"),
            "{text}"
        );
        assert_eq!(fs::read(&target).unwrap(), b"");
        // A claim that someone else filled in the meantime is not touched.
        fs::remove_file(&target).unwrap();
        let rename = |_: &Path, to: &Path| {
            fs::write(to, b"theirs")?;
            Err(io::Error::from(ErrorKind::PermissionDenied))
        };
        let steps = Steps {
            link: &unsupported,
            rename: &rename,
            remove: &real_remove,
        };
        assert!(publish_new_with(&temporary, &target, &steps).is_err());
        assert_eq!(fs::read(&target).unwrap(), b"theirs");
    }

    #[test]
    fn an_error_of_the_hard_link_that_is_not_about_hard_links_is_returned_as_it_is() {
        let scratch = Scratch::new("denied");
        let (temporary, target) = scratch.pair("t", b"ours");
        let renamed = AtomicBool::new(false);
        let link = |_: &Path, _: &Path| Err(io::Error::from(ErrorKind::PermissionDenied));
        let rename = |from: &Path, to: &Path| {
            renamed.store(true, Ordering::SeqCst);
            fs::rename(from, to)
        };
        let steps = Steps {
            link: &link,
            rename: &rename,
            remove: &real_remove,
        };
        let error = publish_new_with(&temporary, &target, &steps).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::PermissionDenied);
        assert!(!renamed.load(Ordering::SeqCst));
        assert!(!target.exists());
    }

    #[test]
    fn with_hard_links_the_file_gets_its_name_and_a_taken_name_is_kept() {
        let scratch = Scratch::new("links");
        let real = Steps {
            link: &real_link,
            rename: &real_rename,
            remove: &real_remove,
        };
        let (temporary, target) = scratch.pair("t", b"ours");
        publish_new_with(&temporary, &target, &real).unwrap();
        assert_eq!(fs::read(&target).unwrap(), b"ours");
        let (temporary, _) = scratch.pair("t", b"second");
        let error = publish_new_with(&temporary, &target, &real).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::AlreadyExists);
        assert_eq!(fs::read(&target).unwrap(), b"ours");
    }
}

/// The rule that no temporary file stays unseen: every write that cannot remove its
/// temporary file says so, with the reason, on every path through a write.
#[cfg(test)]
mod left_over_tests {
    use super::{WriteOptions, publish_temporary_file_with, write_through_temporary_with};
    use crate::{
        RetryLimits, TEMPORARY_SUFFIX, WriteError, WriteStage,
        disk::{Steps, real_link, real_remove, real_rename},
        remove_left_over,
        write_error::Failed,
    };
    use std::{
        fs,
        io::{self, ErrorKind, Write},
        path::{Path, PathBuf},
        sync::atomic::{AtomicU32, Ordering},
    };

    const KEEP: WriteOptions = WriteOptions { overwrite: false };
    const REPLACE: WriteOptions = WriteOptions { overwrite: true };

    /// A fresh folder that is removed when the value is dropped, also after a failure.
    struct Scratch(PathBuf);

    impl Scratch {
        fn new(test: &str) -> Self {
            static NEXT: AtomicU32 = AtomicU32::new(0);
            let folder = std::env::temp_dir().join(format!(
                "easylabs-ir-left-over-{test}-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir_all(&folder).unwrap();
            Self(folder)
        }

        /// The names in the folder that end in the temporary suffix.
        fn temporaries(&self) -> Vec<String> {
            let mut names: Vec<String> = fs::read_dir(&self.0)
                .unwrap()
                .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
                .filter(|name| name.ends_with(TEMPORARY_SUFFIX))
                .collect();
            names.sort();
            names
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn held(_: &Path) -> io::Result<()> {
        Err(io::Error::other("held open by another program"))
    }

    fn gone(_: &Path) -> io::Result<()> {
        Err(ErrorKind::NotFound.into())
    }

    fn unsupported(_: &Path, _: &Path) -> io::Result<()> {
        Err(ErrorKind::Unsupported.into())
    }

    fn denied(_: &Path, _: &Path) -> io::Result<()> {
        Err(ErrorKind::PermissionDenied.into())
    }

    /// The real file system, except that removing a name fails.
    const CANNOT_REMOVE: Steps<'static> = Steps {
        link: &real_link,
        rename: &real_rename,
        remove: &held,
    };

    fn fill(bytes: &'static [u8]) -> impl FnOnce(&mut dyn Write) -> Result<u64, Failed> {
        move |file| {
            file.write_all(bytes)
                .map(|()| u64::try_from(bytes.len()).unwrap())
                .map_err(|error| Failed::new("writing the temporary file", error))
        }
    }

    fn write(
        path: &Path,
        options: WriteOptions,
        steps: &Steps<'_>,
        bytes: &'static [u8],
    ) -> Result<crate::Written, WriteError> {
        write_through_temporary_with(path, options, &RetryLimits::NONE, steps, fill(bytes))
    }

    #[test]
    fn a_new_file_whose_temporary_name_cannot_be_removed_is_written_and_the_name_reported() {
        let scratch = Scratch::new("new");
        let target = scratch.0.join("recipe.json");
        let written = write(&target, KEEP, &CANNOT_REMOVE, b"{}\n").unwrap();
        assert_eq!(written.bytes, 3);
        let left = written.left_over.expect("the temporary file is reported");
        assert!(left.reason.contains("held open"), "{left:?}");
        assert_eq!(left.kind, ErrorKind::Other);
        assert!(left.shown.starts_with(".recipe.json."), "{left:?}");
        assert!(!left.shown.contains(std::path::MAIN_SEPARATOR), "{left:?}");
        assert!(Path::new(&left.path).exists());
        assert_eq!(scratch.temporaries(), std::slice::from_ref(&left.shown));
        assert_eq!(fs::read(&target).unwrap(), b"{}\n");
        let text = left.to_string();
        assert!(
            text.contains(&left.shown) && text.contains("held open"),
            "{text}"
        );
        // Removed later, and only it.
        let cleanup = remove_left_over(&target, &RetryLimits::NONE).unwrap();
        assert_eq!(cleanup.removed, [left.shown]);
        assert!(scratch.temporaries().is_empty());
        assert_eq!(fs::read(&target).unwrap(), b"{}\n");
    }

    #[test]
    fn a_temporary_name_that_is_gone_already_is_no_left_over() {
        let scratch = Scratch::new("gone");
        let steps = Steps {
            link: &real_link,
            rename: &real_rename,
            remove: &gone,
        };
        let target = scratch.0.join("a");
        // The temporary name stays on the disk here, since removing is played; only the
        // answer of the play counts.
        assert_eq!(write(&target, KEEP, &steps, b"x").unwrap().left_over, None);
        let target = scratch.0.join("b");
        assert_eq!(
            write(&target, REPLACE, &steps, b"x").unwrap().left_over,
            None
        );
    }

    #[test]
    fn a_replacing_write_renames_its_temporary_file_and_leaves_nothing_to_report() {
        let scratch = Scratch::new("replace");
        let target = scratch.0.join("a");
        fs::write(&target, b"old").unwrap();
        let written = write(&target, REPLACE, &CANNOT_REMOVE, b"new").unwrap();
        assert_eq!(written.left_over, None);
        assert_eq!(fs::read(&target).unwrap(), b"new");
        assert!(scratch.temporaries().is_empty());
    }

    #[test]
    fn a_failed_rename_whose_temporary_file_stays_says_so() {
        let scratch = Scratch::new("rename");
        let target = scratch.0.join("a");
        fs::write(&target, b"old").unwrap();
        let steps = Steps {
            link: &real_link,
            rename: &denied,
            remove: &held,
        };
        let error = write(&target, REPLACE, &steps, b"new").unwrap_err();
        assert!(matches!(error, WriteError::Io { .. }), "{error:?}");
        assert_eq!(error.stage(), WriteStage::TargetUnchanged);
        let left = error
            .left_over()
            .expect("the temporary file is reported")
            .clone();
        assert!(left.reason.contains("held open"), "{left:?}");
        let text = error.to_string();
        assert!(
            text.contains(&left.shown) && text.contains("held open"),
            "{text}"
        );
        assert_eq!(fs::read(&target).unwrap(), b"old");
        assert_eq!(scratch.temporaries(), [left.shown]);
    }

    #[test]
    fn a_taken_name_whose_temporary_file_stays_says_so() {
        let scratch = Scratch::new("taken");
        let target = scratch.0.join("a");
        fs::write(&target, b"theirs").unwrap();
        for steps in [
            &CANNOT_REMOVE,
            // Also without hard links, where the name is claimed first.
            &Steps {
                link: &unsupported,
                rename: &real_rename,
                remove: &held,
            },
        ] {
            let error = write(&target, KEEP, steps, b"ours").unwrap_err();
            assert!(matches!(error, WriteError::Exists { .. }), "{error:?}");
            assert_eq!(error.code(), "EL-IR-221");
            let left = error.left_over().expect("the temporary file is reported");
            assert!(error.to_string().contains(&left.shown), "{error}");
            assert_eq!(fs::read(&target).unwrap(), b"theirs");
        }
        assert_eq!(scratch.temporaries().len(), 2);
    }

    #[test]
    fn a_failed_fill_whose_temporary_file_stays_says_so() {
        let scratch = Scratch::new("fill");
        let target = scratch.0.join("a");
        let error =
            write_through_temporary_with(&target, KEEP, &RetryLimits::NONE, &CANNOT_REMOVE, |_| {
                Err(Failed::new(
                    "reading the source",
                    io::Error::other("source broke"),
                ))
            })
            .unwrap_err();
        assert_eq!(error.stage(), WriteStage::TargetUnchanged);
        assert!(error.left_over().is_some(), "{error:?}");
        assert!(!target.exists());
    }

    #[test]
    fn without_hard_links_a_new_file_is_renamed_and_leaves_nothing_to_report() {
        let scratch = Scratch::new("no-links");
        let target = scratch.0.join("a");
        let steps = Steps {
            link: &unsupported,
            rename: &real_rename,
            remove: &real_remove,
        };
        let written = write(&target, KEEP, &steps, b"ours").unwrap();
        assert_eq!(written.left_over, None);
        assert_eq!(fs::read(&target).unwrap(), b"ours");
        assert!(scratch.temporaries().is_empty());
        // And the write of a second new file under this name keeps the first.
        let error = write(&target, KEEP, &steps, b"second").unwrap_err();
        assert!(matches!(error, WriteError::Exists { .. }), "{error:?}");
        assert_eq!(fs::read(&target).unwrap(), b"ours");
        assert!(scratch.temporaries().is_empty());
    }

    #[test]
    fn without_hard_links_a_write_never_replaces_a_file_another_writer_just_made() {
        let scratch = Scratch::new("no-links-race");
        let target = scratch.0.join("a");
        let rename = |from: &Path, to: &Path| {
            // The other writer comes at the worst moment; with the name claimed it cannot.
            let theirs = fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(to)
                .and_then(|mut file| file.write_all(b"theirs"));
            assert!(theirs.is_err(), "the other writer got the claimed name");
            fs::rename(from, to)
        };
        let steps = Steps {
            link: &unsupported,
            rename: &rename,
            remove: &real_remove,
        };
        write(&target, KEEP, &steps, b"ours").unwrap();
        assert_eq!(fs::read(&target).unwrap(), b"ours");
    }

    #[test]
    fn a_published_temporary_file_whose_name_cannot_be_removed_is_reported() {
        let scratch = Scratch::new("publish");
        let target = scratch.0.join("train.txt");
        let temporary = scratch
            .0
            .join(format!(".train.txt.{}.0.tmp", std::process::id()));
        fs::write(&temporary, b"line\n").unwrap();
        let written =
            publish_temporary_file_with(&temporary, &target, &RetryLimits::NONE, &CANNOT_REMOVE)
                .unwrap();
        assert_eq!(written.bytes, 5);
        let left = written.left_over.expect("the temporary file is reported");
        assert_eq!(Path::new(&left.path), temporary);
        assert_eq!(fs::read(&target).unwrap(), b"line\n");
        let cleanup = remove_left_over(&target, &RetryLimits::NONE).unwrap();
        assert_eq!(cleanup.removed.len(), 1, "{cleanup:?}");
        assert!(!temporary.exists());
    }

    #[test]
    fn a_left_over_inside_a_project_is_named_by_its_path_inside_the_project() {
        let scratch = Scratch::new("project");
        let target = scratch.0.join("recipe.json");
        fs::write(&target, b"theirs").unwrap();
        let error = write(&target, KEEP, &CANNOT_REMOVE, b"ours")
            .unwrap_err()
            .with_shown("runs/recipe.json");
        let left = error.left_over().unwrap();
        assert!(left.shown.starts_with("runs/.recipe.json."), "{left:?}");
        assert!(
            !error.to_string().contains(&scratch.0.display().to_string()),
            "{error}"
        );
    }
}

/// Moving an existing file: never over a file of someone else without `overwrite`, and a
/// move that cannot finish leaves the file where it was.
#[cfg(test)]
mod rename_tests {
    use super::{WriteOptions, rename_file_with};
    use crate::{
        RetryLimits, WriteError, WriteStage,
        disk::{Steps, real_link, real_remove, real_rename},
    };
    use std::{
        fs, io,
        path::{Path, PathBuf},
        sync::atomic::{AtomicU32, Ordering},
    };

    const KEEP: WriteOptions = WriteOptions { overwrite: false };
    const REPLACE: WriteOptions = WriteOptions { overwrite: true };

    /// A fresh folder that is removed when the value is dropped, also after a failure.
    struct Scratch(PathBuf);

    impl Scratch {
        fn new(test: &str) -> Self {
            static NEXT: AtomicU32 = AtomicU32::new(0);
            let folder = std::env::temp_dir().join(format!(
                "easylabs-ir-rename-{test}-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir_all(&folder).unwrap();
            Self(folder)
        }

        /// The file `name` with `content`.
        fn file(&self, name: &str, content: &[u8]) -> PathBuf {
            let path = self.0.join(name);
            fs::write(&path, content).unwrap();
            path
        }

        fn names(&self) -> Vec<String> {
            let mut names: Vec<String> = fs::read_dir(&self.0)
                .unwrap()
                .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
                .collect();
            names.sort();
            names
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    const REAL: Steps<'static> = Steps {
        link: &real_link,
        rename: &real_rename,
        remove: &real_remove,
    };

    fn unsupported(_: &Path, _: &Path) -> io::Result<()> {
        Err(io::ErrorKind::Unsupported.into())
    }

    fn rename(
        from: &Path,
        to: &Path,
        options: WriteOptions,
        steps: &Steps<'_>,
    ) -> Result<(), WriteError> {
        rename_file_with(from, to, options, &RetryLimits::NONE, steps)
    }

    #[test]
    fn a_file_moves_to_a_free_name_and_its_old_name_goes() {
        for (label, steps) in [
            ("hard links", REAL),
            (
                "no hard links",
                Steps {
                    link: &unsupported,
                    ..REAL
                },
            ),
        ] {
            let scratch = Scratch::new("free");
            let from = scratch.file("settings.json", b"damaged");
            let to = scratch.0.join("settings.damaged-1.json");
            rename(&from, &to, KEEP, &steps).unwrap();
            assert_eq!(fs::read(&to).unwrap(), b"damaged", "{label}");
            assert_eq!(scratch.names(), ["settings.damaged-1.json"], "{label}");
        }
    }

    #[test]
    fn a_taken_name_is_never_replaced_and_the_file_stays() {
        for (label, steps) in [
            ("hard links", REAL),
            (
                "no hard links",
                Steps {
                    link: &unsupported,
                    ..REAL
                },
            ),
        ] {
            let scratch = Scratch::new("taken");
            let from = scratch.file("a.json", b"mine");
            let to = scratch.file("b.json", b"theirs");
            let error = rename(&from, &to, KEEP, &steps).unwrap_err();
            assert_eq!(error.code(), "EL-IR-221", "{label}: {error}");
            assert_eq!(error.stage(), WriteStage::TargetUnchanged, "{label}");
            assert_eq!(fs::read(&from).unwrap(), b"mine", "{label}");
            assert_eq!(fs::read(&to).unwrap(), b"theirs", "{label}");
            // A folder is never replaced, also not with `overwrite`.
            let folder = scratch.0.join("folder");
            fs::create_dir(&folder).unwrap();
            for options in [KEEP, REPLACE] {
                let error = rename(&from, &folder, options, &steps).unwrap_err();
                assert_eq!(error.code(), "EL-IR-221", "{label}: {error}");
            }
            assert!(folder.is_dir(), "{label}");
            assert_eq!(fs::read(&from).unwrap(), b"mine", "{label}");
        }
    }

    #[test]
    fn without_hard_links_a_writer_who_comes_just_before_the_move_keeps_its_file() {
        let scratch = Scratch::new("race");
        let from = scratch.file("a.json", b"mine");
        let to = scratch.0.join("a.damaged-1.json");
        // The other writer takes the name after every check of the move.
        let late = |_: &Path, to: &Path| -> io::Result<()> {
            fs::write(to, b"theirs")?;
            Err(io::ErrorKind::Unsupported.into())
        };
        let steps = Steps {
            link: &late,
            ..REAL
        };
        let error = rename(&from, &to, KEEP, &steps).unwrap_err();
        assert_eq!(error.code(), "EL-IR-221", "{error}");
        assert_eq!(fs::read(&to).unwrap(), b"theirs");
        assert_eq!(fs::read(&from).unwrap(), b"mine");
    }

    #[test]
    fn an_old_name_that_cannot_be_removed_undoes_the_move() {
        let scratch = Scratch::new("undo");
        let from = scratch.file("a.json", b"mine");
        let to = scratch.0.join("a.damaged-1.json");
        let from_name = from.clone();
        let keep_old = move |path: &Path| -> io::Result<()> {
            if path == from_name {
                Err(io::Error::new(io::ErrorKind::PermissionDenied, "held open"))
            } else {
                fs::remove_file(path)
            }
        };
        let steps = Steps {
            remove: &keep_old,
            ..REAL
        };
        let error = rename(&from, &to, KEEP, &steps).unwrap_err();
        assert_eq!(error.code(), "EL-IR-223", "{error}");
        assert_eq!(error.stage(), WriteStage::TargetUnchanged, "{error}");
        assert!(
            error.to_string().contains("removing the old name"),
            "{error}"
        );
        assert!(error.to_string().contains("held open"), "{error}");
        assert_eq!(scratch.names(), ["a.json"]);
        assert_eq!(fs::read(&from).unwrap(), b"mine");
    }

    #[test]
    fn a_move_that_can_be_undone_neither_says_so() {
        let scratch = Scratch::new("both");
        let from = scratch.file("a.json", b"mine");
        let to = scratch.0.join("a.damaged-1.json");
        let held = |_: &Path| -> io::Result<()> {
            Err(io::Error::new(io::ErrorKind::PermissionDenied, "held open"))
        };
        let steps = Steps {
            remove: &held,
            ..REAL
        };
        let error = rename(&from, &to, KEEP, &steps).unwrap_err();
        assert_eq!(error.stage(), WriteStage::BothNames, "{error}");
        assert!(error.to_string().contains("has both names"), "{error}");
        // The message names the file, not the folders of the machine.
        assert!(
            !error.to_string().contains(&scratch.0.display().to_string()),
            "{error}"
        );
        assert_eq!(fs::read(&from).unwrap(), b"mine");
        assert_eq!(fs::read(&to).unwrap(), b"mine");
    }

    #[test]
    fn with_overwrite_a_file_replaces_the_one_under_the_name() {
        let scratch = Scratch::new("replace");
        let from = scratch.file("a.json.next", b"new");
        let to = scratch.file("a.json", b"old");
        rename(&from, &to, REPLACE, &REAL).unwrap();
        assert_eq!(scratch.names(), ["a.json"]);
        assert_eq!(fs::read(&to).unwrap(), b"new");
        // A missing file is an error that names the target; nothing was done.
        let error = rename(&from, &to, REPLACE, &REAL).unwrap_err();
        assert_eq!(error.code(), "EL-IR-223", "{error}");
        assert_eq!(error.stage(), WriteStage::NothingWritten, "{error}");
        assert_eq!(fs::read(&to).unwrap(), b"new");
    }

    /// Where renaming one name of a file onto another name of it leaves both, the old name
    /// goes in a step of its own, and a failure of that step is told.
    #[cfg(not(windows))]
    #[test]
    fn a_move_onto_another_name_of_the_file_removes_the_old_name_or_says_so() {
        let scratch = Scratch::new("two-names");
        let from = scratch.file("a.json", b"mine");
        let to = scratch.0.join("b.json");
        fs::hard_link(&from, &to).unwrap();
        let held = |_: &Path| -> io::Result<()> {
            Err(io::Error::new(io::ErrorKind::PermissionDenied, "held open"))
        };
        let steps = Steps {
            remove: &held,
            ..REAL
        };
        let error = rename(&from, &to, REPLACE, &steps).unwrap_err();
        assert_eq!(error.stage(), WriteStage::BothNames, "{error}");
        assert!(error.to_string().contains("has both names"), "{error}");
        assert_eq!(scratch.names(), ["a.json", "b.json"]);
        rename(&from, &to, REPLACE, &REAL).unwrap();
        assert_eq!(scratch.names(), ["b.json"]);
        assert_eq!(fs::read(&to).unwrap(), b"mine");
    }
}

/// The step between creating a temporary file and locking it: a removal in another program
/// that came first is never mistaken for a free file.
#[cfg(test)]
mod claim_tests {
    use super::create_temporary;
    use crate::disk::{REAL_STEPS, stays_ours};
    use std::{
        ffi::OsStr,
        fs::{self, File, TryLockError},
        path::PathBuf,
        sync::atomic::{AtomicU32, Ordering},
    };

    /// A fresh folder that is removed when the value is dropped, also after a failure.
    struct Scratch(PathBuf);

    impl Scratch {
        fn new(test: &str) -> Self {
            static NEXT: AtomicU32 = AtomicU32::new(0);
            let folder = std::env::temp_dir().join(format!(
                "easylabs-ir-claim-{test}-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir_all(&folder).unwrap();
            Self(folder)
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn a_file_a_removal_holds_or_took_away_is_not_the_writes_and_a_free_one_is() {
        let scratch = Scratch::new("claim");
        let path = scratch.0.join(".a.json.1.2.tmp");
        // A removal holds the lock: the file is not the write's.
        let file = File::create(&path).unwrap();
        let removal = File::open(&path).unwrap();
        removal.try_lock().unwrap();
        assert!(!stays_ours(&file, &path));
        drop(removal);
        drop(file);
        // A removal came first and the name is gone: not the write's either.
        let file = File::create(&path).unwrap();
        fs::remove_file(&path).unwrap();
        assert!(!stays_ours(&file, &path));
        drop(file);
        // Nobody else: the file is the write's, and from now on a removal cannot lock it.
        let file = File::create(&path).unwrap();
        assert!(stays_ours(&file, &path));
        let removal = File::open(&path).unwrap();
        assert!(matches!(removal.try_lock(), Err(TryLockError::WouldBlock)));
    }

    #[test]
    fn a_new_temporary_file_is_locked_against_a_removal_in_another_program() {
        let scratch = Scratch::new("locked");
        let target = scratch.0.join("a.json");
        let (temporary, _file, _in_flight) =
            create_temporary(&REAL_STEPS, &target, OsStr::new("a.json")).unwrap();
        let removal = File::open(&temporary).unwrap();
        assert!(matches!(removal.try_lock(), Err(TryLockError::WouldBlock)));
    }
}

/// A move without hard links never touches the old name once the file has left it, a
/// publish refuses a name that is no file at once, and an empty claim that stays is
/// reported as what it is, with the code the system gave.
#[cfg(test)]
mod move_and_claim_tests {
    use super::{
        WriteOptions, publish_temporary_file_with, rename_file_with, write_through_temporary_with,
    };
    use crate::{
        RetryLimits, WriteStage,
        disk::{Steps, real_link, real_remove, real_rename},
        write_error::Failed,
    };
    use std::{
        fs, io,
        path::{Path, PathBuf},
        sync::atomic::{AtomicU32, Ordering},
        time::{Duration, Instant},
    };

    const KEEP: WriteOptions = WriteOptions { overwrite: false };
    const REPLACE: WriteOptions = WriteOptions { overwrite: true };

    /// A fresh folder that is removed when the value is dropped, also after a failure.
    struct Scratch(PathBuf);

    impl Scratch {
        fn new(test: &str) -> Self {
            static NEXT: AtomicU32 = AtomicU32::new(0);
            let folder = std::env::temp_dir().join(format!(
                "easylabs-ir-move-{test}-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir_all(&folder).unwrap();
            Self(folder)
        }

        fn file(&self, name: &str, content: &[u8]) -> PathBuf {
            let path = self.0.join(name);
            fs::write(&path, content).unwrap();
            path
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn unsupported(_: &Path, _: &Path) -> io::Result<()> {
        Err(io::ErrorKind::Unsupported.into())
    }

    /// A rename after which another program at once makes a new file under the old name.
    fn rename_then_newcomer(from: &Path, to: &Path) -> io::Result<()> {
        fs::rename(from, to)?;
        fs::write(from, b"newcomer")
    }

    #[test]
    fn without_hard_links_a_file_made_under_the_old_name_after_the_move_stays() {
        let scratch = Scratch::new("newcomer");
        let from = scratch.file("progress.json", b"damaged");
        let to = scratch.0.join("progress.damaged-1.json");
        let steps = Steps {
            link: &unsupported,
            rename: &rename_then_newcomer,
            remove: &real_remove,
        };
        rename_file_with(&from, &to, KEEP, &RetryLimits::NONE, &steps).unwrap();
        assert_eq!(fs::read(&to).unwrap(), b"damaged");
        assert_eq!(
            fs::read(&from).ok().as_deref(),
            Some(&b"newcomer"[..]),
            "the file another program made under the old name was removed"
        );
    }

    #[test]
    fn without_hard_links_a_newcomer_that_cannot_be_removed_never_costs_the_moved_file() {
        let scratch = Scratch::new("newcomer-held");
        let from = scratch.file("progress.json", b"damaged");
        let to = scratch.0.join("progress.damaged-1.json");
        let held_name = from.clone();
        let remove = move |path: &Path| -> io::Result<()> {
            if path == held_name {
                Err(io::Error::new(io::ErrorKind::PermissionDenied, "held open"))
            } else {
                fs::remove_file(path)
            }
        };
        let steps = Steps {
            link: &unsupported,
            rename: &rename_then_newcomer,
            remove: &remove,
        };
        let result = rename_file_with(&from, &to, KEEP, &RetryLimits::NONE, &steps);
        assert_eq!(
            fs::read(&to).ok().as_deref(),
            Some(&b"damaged"[..]),
            "the moved file is gone; the move answered {result:?}"
        );
        assert_eq!(fs::read(&from).unwrap(), b"newcomer");
        result.unwrap();
    }

    /// Another program removes the file that is to get the name and puts one of its own
    /// there, which on some file systems gets the number of the one that is gone.
    #[test]
    fn a_file_made_once_ours_was_removed_never_passes_for_ours() {
        let swap = |from: &Path, to: &Path| -> io::Result<()> {
            let theirs = to.with_extension("theirs");
            fs::remove_file(from)?;
            fs::write(&theirs, b"theirs")?;
            fs::rename(&theirs, to)?;
            Err(io::Error::other("the answer was lost"))
        };
        let steps = Steps {
            link: &swap,
            rename: &swap,
            remove: &real_remove,
        };
        let limits = RetryLimits::NONE;
        for (options, stage) in [
            (KEEP, WriteStage::TargetUnchanged),
            (REPLACE, WriteStage::Unclear),
        ] {
            let scratch = Scratch::new("swapped");
            let target = scratch.0.join("a.json");
            let written = write_through_temporary_with(&target, options, &limits, &steps, |file| {
                file.write_all(b"ours")
                    .map(|()| 4)
                    .map_err(|error| Failed::new("writing the temporary file", error))
            });
            let error = written.unwrap_err();
            assert_eq!(error.stage(), stage, "writing, {options:?}: {error}");
            assert_eq!(fs::read(&target).unwrap(), b"theirs");
            let from = scratch.file("b.json", b"ours");
            let target = scratch.0.join("c.json");
            let error = rename_file_with(&from, &target, options, &limits, &steps).unwrap_err();
            assert_eq!(error.stage(), stage, "moving, {options:?}: {error}");
            assert_eq!(fs::read(&target).unwrap(), b"theirs");
        }
        let scratch = Scratch::new("swapped");
        let temporary = scratch.file(".a.json.1.0.tmp", b"ours");
        let target = scratch.0.join("a.json");
        let error = publish_temporary_file_with(&temporary, &target, &limits, &steps).unwrap_err();
        assert_eq!(error.stage(), WriteStage::TargetUnchanged, "{error}");
        assert_eq!(fs::read(&target).unwrap(), b"theirs");
    }

    /// The file is gone when the move is tried again, and the empty file that claims the
    /// name then can get its number.
    #[test]
    fn without_hard_links_an_empty_claim_never_passes_for_a_file_that_is_gone() {
        let scratch = Scratch::new("claim-number");
        let from = scratch.file("progress.json", b"damaged");
        let to = scratch.0.join("progress.damaged-1.json");
        let rename = |from: &Path, _: &Path| -> io::Result<()> {
            fs::remove_file(from)?;
            Err(io::ErrorKind::ResourceBusy.into())
        };
        let steps = Steps {
            link: &unsupported,
            rename: &rename,
            remove: &real_remove,
        };
        let moved = rename_file_with(&from, &to, KEEP, &RetryLimits::default(), &steps);
        assert!(
            !to.exists(),
            "an empty file stays under the new name; the move answered {moved:?}"
        );
        let error = moved.unwrap_err();
        assert_eq!(error.stage(), WriteStage::TargetUnchanged, "{error}");
    }

    #[test]
    fn publishing_to_no_file_name_or_to_a_folder_is_refused_at_once() {
        let scratch = Scratch::new("publish-folder");
        let temporary = scratch.file(".t.1.0.tmp", b"ours");
        let error = publish_temporary_file_with(
            &temporary,
            &scratch.0.join("sub").join(".."),
            &RetryLimits::NONE,
            &Steps {
                link: &real_link,
                rename: &real_rename,
                remove: &real_remove,
            },
        )
        .unwrap_err();
        assert_eq!(error.code(), "EL-IR-222", "{error:?}");
        let folder = scratch.0.join("folder");
        fs::create_dir(&folder).unwrap();
        for (label, link) in [
            (
                "hard links",
                &real_link as &dyn Fn(&Path, &Path) -> io::Result<()>,
            ),
            ("no hard links", &unsupported),
        ] {
            let steps = Steps {
                link,
                rename: &real_rename,
                remove: &real_remove,
            };
            let started = Instant::now();
            let error =
                publish_temporary_file_with(&temporary, &folder, &RetryLimits::default(), &steps)
                    .unwrap_err();
            assert_eq!(error.code(), "EL-IR-221", "{label}: {error:?}");
            assert_eq!(error.stage(), WriteStage::NothingWritten, "{label}");
            assert!(
                started.elapsed() < Duration::from_secs(2),
                "{label}: took {:?}",
                started.elapsed()
            );
            assert!(folder.is_dir(), "{label}");
            assert_eq!(fs::read(&temporary).unwrap(), b"ours", "{label}");
        }
    }

    #[test]
    fn without_hard_links_an_empty_claim_that_stays_is_reported_with_the_code_of_the_system() {
        let scratch = Scratch::new("claim-stays");
        let target = scratch.0.join("a.json");
        let claim = target.clone();
        // The system refuses the rename with a code of its own, and then holds the claim.
        let rename =
            |_: &Path, _: &Path| -> io::Result<()> { Err(io::Error::from_raw_os_error(32)) };
        let remove = move |path: &Path| -> io::Result<()> {
            if path == claim {
                Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "held by a scanner",
                ))
            } else {
                fs::remove_file(path)
            }
        };
        let steps = Steps {
            link: &unsupported,
            rename: &rename,
            remove: &remove,
        };
        let error =
            write_through_temporary_with(&target, KEEP, &RetryLimits::NONE, &steps, |file| {
                file.write_all(b"ours")
                    .map(|()| 4)
                    .map_err(|error| Failed::new("writing the temporary file", error))
            })
            .unwrap_err();
        assert_eq!(fs::read(&target).unwrap(), b"", "the empty claim stays");
        assert_ne!(
            error.stage(),
            WriteStage::TargetUnchanged,
            "a target that is an empty file now was reported unchanged: {error:?}"
        );
        assert_eq!(error.stage(), WriteStage::EmptyTarget, "{error:?}");
        assert!(
            error.left_over().is_none(),
            "the temporary file went: {error:?}"
        );
        let crate::WriteError::Io { os_code, .. } = &error else {
            panic!("{error:?}");
        };
        assert_eq!(
            *os_code,
            Some(32),
            "the code of the system was lost: {error:?}"
        );
        let text = error.to_string();
        assert!(text.contains("held by a scanner"), "{text}");
    }
}

/// How long the name of a target may be: the temporary name is longer by at most 27.
#[cfg(test)]
mod long_name_tests {
    use super::{WriteOptions, write_atomic};
    use crate::WriteStage;
    use std::fs;

    #[test]
    fn a_name_of_228_is_written_and_one_the_temporary_name_cannot_have_is_refused_whole() {
        let folder =
            std::env::temp_dir().join(format!("easylabs-ir-long-name-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).unwrap();
        let keep = WriteOptions { overwrite: false };
        let short = folder.join("a".repeat(228));
        let written = write_atomic(&short, b"short", keep);
        let long = folder.join("b".repeat(250));
        let refused = write_atomic(&long, b"long", keep);
        let mut names: Vec<usize> = fs::read_dir(&folder)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().len())
            .collect();
        names.sort_unstable();
        let _ = fs::remove_dir_all(&folder);
        assert!(written.is_ok(), "{written:?}");
        let error = refused.unwrap_err();
        assert_eq!(error.stage(), WriteStage::NothingWritten, "{error}");
        assert_eq!(names, [228], "only the short target is there");
    }
}
