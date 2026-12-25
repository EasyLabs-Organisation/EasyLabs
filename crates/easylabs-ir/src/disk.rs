//! The file system calls of a write, behind one interface.
//!
//! Every call a write makes to the file system goes through [`Disk`]: creating its
//! temporary file and flushing it, claiming a name, linking, renaming, removing, looking at
//! a name and flushing the folder. The real file system is [`Real`]; tests put a file system
//! of their own in its place, to play every outcome of every step.
//!
//! The steps that give, take or remove a name carry the condition under which they may act:
//! the file they act on has to be the one the write knows ([`Identity`]), and a name that
//! is removed has to be the second name of that file when the write says so. The real file
//! system checks the condition and acts in one step where the system allows it: on Windows
//! through open handles, which keep their names from every other program until they are
//! closed (see `easylabs_caps::names`). Elsewhere it checks and then acts, and for that
//! moment another program can come in between.

use crate::{flush::flush_file, missing::says_missing};
#[cfg(unix)]
use std::fs::Metadata;
use std::{
    fs::{self, File, OpenOptions, TryLockError},
    io::{self, ErrorKind, Write},
    path::Path,
};

/// What has a name, without following a link.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Found {
    /// A regular file of `length` bytes.
    File {
        /// The number of bytes of the file.
        length: u64,
    },
    /// A folder.
    Folder,
    /// Anything else: a link, a junction, a device.
    Other,
}

/// What tells one file apart from every other file.
///
/// It is the volume or device of the file and the number the file system gives it, which
/// every name of the file shares, which writing into the file does not change, and which no
/// other file has while this one exists. On NTFS and ReFS no later file gets the number
/// either. On Unix and on FAT a file made after this one was removed can get it again; on
/// ext4 the next one often does. As long as a write goes by the number, a [`Pin`] keeps it
/// there. On Unix the identity also says whether it is a file, a folder or something else, so
/// that a folder never passes for a file whose number it got.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Identity([u64; 4]);

/// Keeps the number of a file from being given to another file while this value lives.
///
/// A file whose last name was removed exists until its last handle is closed, so on Unix this
/// holds an open handle, which only reads. On Windows it holds nothing: NTFS and ReFS give no
/// number twice, and a handle could keep another program out of the file.
///
/// A write lets go of it before it removes a name of the file: an open file that loses a name
/// gets a hidden one on some network drives until it is closed.
#[derive(Debug, Default)]
pub(crate) struct Pin {
    _open: Option<File>,
}

impl Identity {
    /// The identity of the file `metadata` describes. The numbers 0 and all ones are no
    /// numbers of a file: a file system that has none gives them to every file.
    #[cfg(unix)]
    fn of(metadata: &Metadata) -> io::Result<Self> {
        use std::os::unix::fs::MetadataExt;
        /// `S_IFMT`: what of the mode says whether it is a file, a folder or something else.
        const KIND: u32 = 0o170000;
        let kind = u64::from(metadata.mode() & KIND);
        match metadata.ino() {
            0 | u64::MAX => Err(ErrorKind::Unsupported.into()),
            number => Ok(Self([metadata.dev(), number, kind, 0])),
        }
    }

    /// The identity of the file with the number `id`.
    #[cfg(windows)]
    fn from_id(id: easylabs_caps::names::FileId) -> Self {
        let file = id.file.to_le_bytes();
        let (low, high) = file.split_at(8);
        Self([
            id.volume,
            u64::from_le_bytes(low.try_into().unwrap_or_default()),
            u64::from_le_bytes(high.try_into().unwrap_or_default()),
            1,
        ])
    }

    /// An identity made of `parts`, for a file system a test plays.
    #[cfg(test)]
    pub(crate) fn from_parts(parts: [u64; 4]) -> Self {
        Self(parts)
    }
}

/// The identity of the file `file` is open on.
pub(crate) fn identity_of_open(file: &File) -> io::Result<Identity> {
    #[cfg(windows)]
    {
        easylabs_caps::names::file_id(file).map(Identity::from_id)
    }
    #[cfg(unix)]
    {
        Identity::of(&file.metadata()?)
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = file;
        Err(ErrorKind::Unsupported.into())
    }
}

/// The identity of what has the name `path`, without following a link.
pub(crate) fn identity_of_name(path: &Path) -> io::Result<Identity> {
    #[cfg(windows)]
    {
        identity_of_open(&open_attributes(path)?)
    }
    #[cfg(unix)]
    {
        Identity::of(&fs::symlink_metadata(path)?)
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = path;
        Err(ErrorKind::Unsupported.into())
    }
}

/// Opens the file or folder `file` for reading, if it has the name `path`. Nothing else is
/// opened: a pipe would wait for a program at its other end.
#[cfg(not(windows))]
fn open_to_pin(path: &Path, file: Identity) -> Option<File> {
    let kind = fs::symlink_metadata(path).ok()?.file_type();
    if !kind.is_file() && !kind.is_dir() {
        return None;
    }
    let opened = File::open(path).ok()?;
    (identity_of_open(&opened).ok()? == file).then_some(opened)
}

/// Opens what has the name `path` only to read its attributes, without following a link:
/// such a handle neither waits for nor keeps out any other program.
#[cfg(windows)]
fn open_attributes(path: &Path) -> io::Result<File> {
    use std::os::windows::fs::OpenOptionsExt;
    /// `FILE_READ_ATTRIBUTES`.
    const READ_ATTRIBUTES: u32 = 0x80;
    /// `FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE`.
    const SHARE_ALL: u32 = 0x7;
    /// `FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS`.
    const NAME_ITSELF: u32 = 0x0020_0000 | 0x0200_0000;
    OpenOptions::new()
        .access_mode(READ_ATTRIBUTES)
        .share_mode(SHARE_ALL)
        .custom_flags(NAME_ITSELF)
        .open(path)
}

/// Why a step stopped whose file another program put in place of the file the write knew.
pub(crate) const SOURCE_REPLACED: &str = "another program replaced the file while it was moved";

/// The error of a step whose source another program replaced: it is not tried again.
pub(crate) fn source_replaced() -> io::Error {
    io::Error::other(SOURCE_REPLACED)
}

/// Whether `error` is the one of [`source_replaced`]: the check before the step refused it,
/// and the step was not made.
pub(crate) fn is_source_replaced(error: &io::Error) -> bool {
    error
        .get_ref()
        .is_some_and(|inner| inner.to_string() == SOURCE_REPLACED)
}

/// `ERROR_SHARING_VIOLATION`: another handle does not share what was asked for.
#[cfg(windows)]
const SHARING_VIOLATION: i32 = 32;

/// Whether `error`, the answer to looking at a name or to removing it, says that nothing has
/// the name, as [`says_missing`] does, but only if the system could look.
///
/// The standard library also reports [`ErrorKind::NotFound`] when Windows cannot reach the
/// drive or the server of the path (`ERROR_INVALID_DRIVE`, `ERROR_BAD_NETPATH`,
/// `ERROR_BAD_NET_NAME`). That says nothing about the name.
pub(crate) fn nothing_has_the_name(error: &io::Error) -> bool {
    #[cfg(windows)]
    let looked = matches!(error.raw_os_error(), None | Some(2 | 3));
    #[cfg(not(windows))]
    let looked = true;
    looked && says_missing(error)
}

/// What the system reports for a hard link on a file system that has none, such as FAT: on
/// Windows `ERROR_INVALID_FUNCTION` and `ERROR_NOT_SUPPORTED`.
#[cfg(windows)]
const NO_HARD_LINKS: &[i32] = &[1, 50];

/// The same on Linux and macOS: `EPERM`, which link(2) names for such a file system. Linux
/// also gives it for a file of someone else that it protects against links; then the way
/// without links finds out whether the file may be renamed, and replaces nothing either.
#[cfg(not(windows))]
const NO_HARD_LINKS: &[i32] = &[1];

/// `ENOTSUP` and `EOPNOTSUPP` of macOS, which the standard library does not both know as
/// [`ErrorKind::Unsupported`]. On other systems the numbers mean something else.
#[cfg(all(unix, target_vendor = "apple"))]
const UNSUPPORTED_ON_MACOS: &[i32] = &[45, 102];
#[cfg(not(all(unix, target_vendor = "apple")))]
const UNSUPPORTED_ON_MACOS: &[i32] = &[];

/// Whether `error` says that the system or the file system has no such call: what the
/// standard library or macOS calls unsupported.
pub(crate) fn says_unsupported(error: &io::Error) -> bool {
    error.kind() == ErrorKind::Unsupported
        || error
            .raw_os_error()
            .is_some_and(|code| UNSUPPORTED_ON_MACOS.contains(&code))
}

/// Whether `error`, returned by linking, says that the file system has no hard links, so
/// that renaming is the only way left.
pub(crate) fn says_no_hard_links(error: &io::Error) -> bool {
    says_unsupported(error)
        || error
            .raw_os_error()
            .is_some_and(|code| NO_HARD_LINKS.contains(&code))
}

/// What a conditional removal did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Removal {
    /// The name is gone.
    Removed,
    /// The name holds another file than the write knew: it stays, untouched.
    Other,
    /// The name holds the file, but the name that was to keep it does not any more: the
    /// name stays, so that the file keeps one.
    Alone,
}

/// The temporary file of a write, open for writing.
pub(crate) trait Temporary: Write {
    /// Flushes what was written to the disk.
    fn sync(&mut self) -> io::Result<()>;
    /// What tells the file apart, read through the open file, if the system says.
    fn identity(&self) -> Option<Identity>;
}

impl Temporary for File {
    fn sync(&mut self) -> io::Result<()> {
        flush_file(self)
    }

    fn identity(&self) -> Option<Identity> {
        identity_of_open(self).ok()
    }
}

/// The calls a write makes to the file system.
pub(crate) trait Disk {
    /// Creates the new file `path` for a write and keeps it this write's (see
    /// [`create_locked`]). Fails with [`ErrorKind::AlreadyExists`] if anything has the name
    /// or the file was taken away while it was created.
    fn create_temporary(&self, path: &Path) -> io::Result<Box<dyn Temporary + '_>>;
    /// Creates the new, empty file `path`, failing with [`ErrorKind::AlreadyExists`] if
    /// anything has the name, and returns what identifies it, if that could be read.
    fn claim(&self, path: &Path) -> io::Result<Option<Identity>>;
    /// Flushes the content of the existing file `path` to the disk.
    fn sync_file(&self, path: &Path) -> io::Result<()>;
    /// Gives the file `from` the second name `to`, failing if `to` is taken. With `source`,
    /// only while `from` names that file; otherwise the error is [`source_replaced`].
    fn link(&self, from: &Path, source: Option<Identity>, to: &Path) -> io::Result<()>;
    /// Gives the file `from` the name `to` unless anything has that name, in one step, as
    /// [`link`](Disk::link) does for `source`. [`ErrorKind::Unsupported`] where the system
    /// has no such call.
    fn rename_free(&self, from: &Path, source: Option<Identity>, to: &Path) -> io::Result<()>;
    /// Gives the file `from` the name `to`, replacing a file of that name, as
    /// [`link`](Disk::link) does for `source`.
    fn rename(&self, from: &Path, source: Option<Identity>, to: &Path) -> io::Result<()>;
    /// Removes the name `path` only while it names the file `file`, and with `keep` only
    /// while `keep` names that file too. [`ErrorKind::NotFound`] if nothing has the name.
    fn remove(&self, path: &Path, file: Identity, keep: Option<&Path>) -> io::Result<Removal>;
    /// What has the name `path`, without following a link; [`ErrorKind::NotFound`] if
    /// nothing has it.
    fn look(&self, path: &Path) -> io::Result<Found>;
    /// Whether `path` is a folder or leads to one.
    fn is_folder(&self, path: &Path) -> bool;
    /// What tells the file named `path` apart from others.
    fn identity(&self, path: &Path) -> io::Result<Identity>;
    /// Keeps the number of the file `file`, named `path`, from being given to another file
    /// while the returned [`Pin`] lives. Nothing is kept of a file that cannot be opened, or
    /// that has lost the name already.
    fn pin(&self, path: &Path, file: Identity) -> Pin;
    /// Flushes the folder of `path`, so that a new name survives a power failure.
    fn sync_folder(&self, path: &Path) -> io::Result<()>;
}

/// The real file system.
pub(crate) struct Real;

/// The real file system, as every write uses it.
pub(crate) const REAL: Real = Real;

impl Disk for Real {
    fn create_temporary(&self, path: &Path) -> io::Result<Box<dyn Temporary + '_>> {
        Ok(Box::new(create_locked(path)?))
    }

    fn claim(&self, path: &Path) -> io::Result<Option<Identity>> {
        let file = OpenOptions::new().write(true).create_new(true).open(path)?;
        // The identity of the very file just made, read through its handle.
        Ok(identity_of_open(&file).ok())
    }

    fn sync_file(&self, path: &Path) -> io::Result<()> {
        // Windows flushes a file only through a handle that may write it.
        #[cfg(windows)]
        let file = OpenOptions::new().write(true).open(path)?;
        #[cfg(not(windows))]
        let file = File::open(path)?;
        flush_file(&file)
    }

    fn link(&self, from: &Path, source: Option<Identity>, to: &Path) -> io::Result<()> {
        #[cfg(windows)]
        {
            // The link is to the file of the handle, whatever has the name by then; the
            // handle keeps out nobody, also not a scanner that holds the file.
            let opened = easylabs_caps::names::open_file(from)?;
            check_open(&opened, source)?;
            easylabs_caps::names::link_open(&opened, to)
        }
        #[cfg(not(windows))]
        {
            check_name(from, source)?;
            fs::hard_link(from, to)
        }
    }

    fn rename_free(&self, from: &Path, source: Option<Identity>, to: &Path) -> io::Result<()> {
        #[cfg(windows)]
        {
            let kept = easylabs_caps::names::open_name(from)?;
            check_open(&kept, source)?;
            easylabs_caps::names::rename_open(&kept, to, false)
        }
        #[cfg(not(windows))]
        {
            // The standard library has no rename that refuses a taken name; the call of
            // the system for it (`renameat2`, `renamex_np`) is not used yet.
            let _ = (from, source, to);
            Err(ErrorKind::Unsupported.into())
        }
    }

    fn rename(&self, from: &Path, source: Option<Identity>, to: &Path) -> io::Result<()> {
        #[cfg(windows)]
        {
            let kept = easylabs_caps::names::open_name(from)?;
            check_open(&kept, source)?;
            easylabs_caps::names::rename_open(&kept, to, true)
        }
        #[cfg(not(windows))]
        {
            check_name(from, source)?;
            fs::rename(from, to)
        }
    }

    fn remove(&self, path: &Path, file: Identity, keep: Option<&Path>) -> io::Result<Removal> {
        #[cfg(windows)]
        {
            // Both names stay as they are while their handles are open: the check and the
            // removal are one step for every other program.
            let removed = easylabs_caps::names::open_name(path)?;
            if identity_of_open(&removed)? != file {
                return Ok(Removal::Other);
            }
            let _kept = match keep.map(easylabs_caps::names::open_name) {
                Some(Ok(kept)) => {
                    if identity_of_open(&kept)? != file {
                        return Ok(Removal::Alone);
                    }
                    Some(kept)
                }
                Some(Err(error)) if nothing_has_the_name(&error) => return Ok(Removal::Alone),
                Some(Err(error)) if error.raw_os_error() == Some(SHARING_VIOLATION) => {
                    // The other name cannot be kept: another program holds it open, or the
                    // file system counts what a handle shares per file and not per name, as
                    // some servers of network drives do, so that the first handle keeps the
                    // second out for good. Then the name is only looked at. A program that
                    // replaces it after that does the same as one that comes right after
                    // this step: the file had both names when this one went.
                    match keep.map(identity_of_name) {
                        Some(Ok(now)) if now == file => None,
                        Some(Err(look)) if !nothing_has_the_name(&look) => return Err(look),
                        _ => return Ok(Removal::Alone),
                    }
                }
                Some(Err(error)) => return Err(error),
                None => None,
            };
            easylabs_caps::names::remove_open(&removed)?;
            Ok(Removal::Removed)
        }
        #[cfg(not(windows))]
        {
            if identity_of_name(path)? != file {
                return Ok(Removal::Other);
            }
            match keep.map(identity_of_name) {
                Some(Ok(now)) if now != file => return Ok(Removal::Alone),
                Some(Err(error)) if nothing_has_the_name(&error) => return Ok(Removal::Alone),
                // Nothing says that the file would keep a name.
                Some(Err(error)) => return Err(error),
                Some(Ok(_)) | None => {}
            }
            fs::remove_file(path)?;
            Ok(Removal::Removed)
        }
    }

    fn look(&self, path: &Path) -> io::Result<Found> {
        let metadata = fs::symlink_metadata(path)?;
        Ok(if metadata.is_file() {
            Found::File {
                length: metadata.len(),
            }
        } else if metadata.is_dir() {
            Found::Folder
        } else {
            Found::Other
        })
    }

    fn is_folder(&self, path: &Path) -> bool {
        path.is_dir()
    }

    fn identity(&self, path: &Path) -> io::Result<Identity> {
        identity_of_name(path)
    }

    fn pin(&self, path: &Path, file: Identity) -> Pin {
        #[cfg(windows)]
        {
            let _ = (path, file);
            Pin::default()
        }
        #[cfg(not(windows))]
        {
            Pin {
                _open: open_to_pin(path, file),
            }
        }
    }

    fn sync_folder(&self, path: &Path) -> io::Result<()> {
        sync_folder(path)
    }
}

/// Fails with [`source_replaced`] unless the open file `file` is the file `source`.
#[cfg(windows)]
fn check_open(file: &File, source: Option<Identity>) -> io::Result<()> {
    match source {
        Some(source) if identity_of_open(file)? != source => Err(source_replaced()),
        _ => Ok(()),
    }
}

/// Fails with [`source_replaced`] unless the name `path` names the file `source`.
#[cfg(any(test, feature = "faults", not(windows)))]
pub(crate) fn check_name(path: &Path, source: Option<Identity>) -> io::Result<()> {
    match source {
        Some(source) if identity_of_name(path)? != source => Err(source_replaced()),
        _ => Ok(()),
    }
}

/// A file system of calls a test chose, for linking, renaming and removing; every other
/// call is real. The conditions of [`Disk`] are checked first and the call made after, so
/// that a test can play another program that acts in between.
#[cfg(test)]
pub(crate) struct Steps<'a> {
    /// Gives the file `from` the second name `to`: [`fs::hard_link`].
    pub(crate) link: &'a dyn Fn(&Path, &Path) -> io::Result<()>,
    /// Gives the file `from` the name `to`, replacing a file of that name: [`fs::rename`].
    pub(crate) rename: &'a dyn Fn(&Path, &Path) -> io::Result<()>,
    /// Removes the name `path`: [`fs::remove_file`].
    pub(crate) remove: &'a dyn Fn(&Path) -> io::Result<()>,
}

/// The steps of the real file system, for tests.
#[cfg(test)]
pub(crate) const REAL_STEPS: Steps<'static> = Steps {
    link: &real_link,
    rename: &real_rename,
    remove: &real_remove,
};

#[cfg(test)]
impl Disk for Steps<'_> {
    fn create_temporary(&self, path: &Path) -> io::Result<Box<dyn Temporary + '_>> {
        REAL.create_temporary(path)
    }

    fn claim(&self, path: &Path) -> io::Result<Option<Identity>> {
        REAL.claim(path)
    }

    fn sync_file(&self, path: &Path) -> io::Result<()> {
        REAL.sync_file(path)
    }

    fn link(&self, from: &Path, source: Option<Identity>, to: &Path) -> io::Result<()> {
        check_name(from, source)?;
        (self.link)(from, to)
    }

    fn rename_free(&self, _: &Path, _: Option<Identity>, _: &Path) -> io::Result<()> {
        // A test of the steps plays a file system whose only rename replaces.
        Err(ErrorKind::Unsupported.into())
    }

    fn rename(&self, from: &Path, source: Option<Identity>, to: &Path) -> io::Result<()> {
        check_name(from, source)?;
        (self.rename)(from, to)
    }

    fn remove(&self, path: &Path, file: Identity, keep: Option<&Path>) -> io::Result<Removal> {
        removal_checked(path, file, keep, || (self.remove)(path))
    }

    fn look(&self, path: &Path) -> io::Result<Found> {
        REAL.look(path)
    }

    fn is_folder(&self, path: &Path) -> bool {
        REAL.is_folder(path)
    }

    fn identity(&self, path: &Path) -> io::Result<Identity> {
        REAL.identity(path)
    }

    fn pin(&self, path: &Path, file: Identity) -> Pin {
        REAL.pin(path, file)
    }

    fn sync_folder(&self, path: &Path) -> io::Result<()> {
        REAL.sync_folder(path)
    }
}

/// A removal of `path` by `remove` under the conditions of [`Disk::remove`], checked first.
#[cfg(any(test, feature = "faults"))]
pub(crate) fn removal_checked(
    path: &Path,
    file: Identity,
    keep: Option<&Path>,
    remove: impl FnOnce() -> io::Result<()>,
) -> io::Result<Removal> {
    if identity_of_name(path)? != file {
        return Ok(Removal::Other);
    }
    if let Some(keep) = keep
        && identity_of_name(keep).ok() != Some(file)
    {
        return Ok(Removal::Alone);
    }
    remove()?;
    Ok(Removal::Removed)
}

/// Runs `run` with the file system of this thread: the real one, unless a test of another
/// crate put other calls in place of linking, renaming and removing (feature `faults`).
pub(crate) fn with_steps<R>(run: impl FnOnce(&dyn Disk) -> R) -> R {
    #[cfg(feature = "faults")]
    if let Some(chosen) = crate::faults::current() {
        return run(&crate::faults::Chosen(&chosen));
    }
    run(&REAL)
}

#[cfg(test)]
pub(crate) fn real_link(from: &Path, to: &Path) -> io::Result<()> {
    fs::hard_link(from, to)
}

#[cfg(test)]
pub(crate) fn real_rename(from: &Path, to: &Path) -> io::Result<()> {
    fs::rename(from, to)
}

#[cfg(test)]
pub(crate) fn real_remove(path: &Path) -> io::Result<()> {
    fs::remove_file(path)
}

/// Creates the new file `path`, failing if anything has the name, and locks it.
///
/// Locked, the file is safe from [`remove_left_over`](crate::remove_left_over) in another
/// program, which locks a file before it removes it and keeps the lock until the name is
/// gone. A file whose lock this write cannot have, or whose name is gone once it is locked,
/// is being removed: it is not this write's, and the error is of kind
/// [`ErrorKind::AlreadyExists`], so that the write takes another name. Where the file system
/// has no locks, the file is not locked.
pub(crate) fn create_locked(path: &Path) -> io::Result<File> {
    let file = OpenOptions::new().write(true).create_new(true).open(path)?;
    if stays_ours(&file, path) {
        Ok(file)
    } else {
        Err(io::Error::new(
            ErrorKind::AlreadyExists,
            "the temporary file was taken away while it was created",
        ))
    }
}

/// Locks `file`, the temporary file just created under the name `temporary`, and says
/// whether it stays this write's.
///
/// A lock another handle holds is the lock of a removal, and a name that is gone once the
/// file is locked was removed a moment before: then the file is not this write's any more.
/// Where the file system has no locks there is nothing to wait for, and the file is this
/// write's.
pub(crate) fn stays_ours(file: &File, temporary: &Path) -> bool {
    match file.try_lock() {
        Ok(()) => fs::symlink_metadata(temporary).is_ok(),
        Err(TryLockError::WouldBlock) => false,
        Err(TryLockError::Error(_)) => true,
    }
}

/// Flushes the folder of `path`, so that the new name survives a power failure.
///
/// Some file systems do not flush folders, and a folder that may be changed but not read
/// cannot be opened for it. That is no failure of the write, which has done everything the
/// system offers: it is taken as on Windows, where there is no such call at all.
#[cfg(unix)]
pub(crate) fn sync_folder(path: &Path) -> io::Result<()> {
    let folder = path
        .parent()
        .filter(|folder| !folder.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let opened = match File::open(folder) {
        Err(error) if error.kind() == ErrorKind::PermissionDenied => return Ok(()),
        opened => opened?,
    };
    match flush_file(&opened) {
        Err(error) if cannot_flush_folders(&error) => Ok(()),
        flushed => flushed,
    }
}

/// Whether `error`, returned by flushing a folder, says that the file system does not flush
/// folders: `EBADF` and `EINVAL`, and what the standard library or macOS calls unsupported.
#[cfg(unix)]
fn cannot_flush_folders(error: &io::Error) -> bool {
    const EBADF: i32 = 9;
    const EINVAL: i32 = 22;
    matches!(error.raw_os_error(), Some(EBADF | EINVAL)) || says_unsupported(error)
}

#[cfg(all(test, unix))]
mod unix_tests {
    use super::{cannot_flush_folders, says_no_hard_links};
    use std::io::Error;

    #[test]
    fn a_file_system_that_does_not_flush_folders_is_told_from_a_failed_flush() {
        for code in [9, 22] {
            assert!(cannot_flush_folders(&Error::from_raw_os_error(code)));
        }
        // EIO, ENOSPC, EDQUOT on Linux: the flush itself failed.
        for code in [5, 28, 122] {
            assert!(!cannot_flush_folders(&Error::from_raw_os_error(code)));
        }
    }

    #[test]
    fn linux_says_that_fat_has_no_hard_links_with_eperm() {
        assert!(says_no_hard_links(&Error::from_raw_os_error(1)));
        // ENOENT, EACCES, EEXIST, ENOSPC
        for code in [2, 13, 17, 28] {
            assert!(!says_no_hard_links(&Error::from_raw_os_error(code)));
        }
    }
}

/// On systems other than Unix there is no call in the standard library that flushes a
/// folder, so nothing is done.
#[cfg(not(unix))]
pub(crate) fn sync_folder(_path: &Path) -> io::Result<()> {
    Ok(())
}

/// While a file is pinned, no other one passes for it, whatever became of its name.
#[cfg(test)]
mod pin_tests {
    use super::{Disk, Identity, REAL, identity_of_name};
    use std::{fs, path::Path};

    /// The identities of 32 files and 32 folders made in `folder` now: which of them gets a
    /// number that is free is up to the file system.
    fn made_now(folder: &Path) -> Vec<Identity> {
        let mut made = Vec::new();
        for number in 0..32 {
            let file = folder.join(format!("file-{number}"));
            fs::write(&file, b"theirs").unwrap();
            made.push(identity_of_name(&file).unwrap());
            let inner = folder.join(format!("folder-{number}"));
            fs::create_dir(&inner).unwrap();
            made.push(identity_of_name(&inner).unwrap());
        }
        made
    }

    #[test]
    fn no_later_file_or_folder_gets_the_number_of_a_pinned_one() {
        let scratch =
            std::env::temp_dir().join(format!("easylabs-ir-pinned-{}", std::process::id()));
        let _ = fs::remove_dir_all(&scratch);
        fs::create_dir_all(scratch.join("later")).unwrap();
        let (file, folder) = (scratch.join("ours.json"), scratch.join("ours"));
        fs::write(&file, b"ours").unwrap();
        fs::create_dir(&folder).unwrap();
        let ours = [&file, &folder].map(|path| identity_of_name(path).unwrap());
        let pins = [REAL.pin(&file, ours[0]), REAL.pin(&folder, ours[1])];
        fs::remove_file(&file).unwrap();
        fs::remove_dir(&folder).unwrap();
        let later = made_now(&scratch.join("later"));
        drop(pins);
        let _ = fs::remove_dir_all(&scratch);
        assert!(!ours.iter().any(|ours| later.contains(ours)), "{ours:?}");
    }
}

/// What the removal through handles does when the name it is to keep cannot be opened with
/// the right to keep it.
#[cfg(all(test, windows))]
mod kept_name_tests {
    use super::{Disk, REAL, Removal, identity_of_name};
    use std::{
        fs::{self, OpenOptions},
        os::windows::fs::OpenOptionsExt,
        path::PathBuf,
    };

    /// A fresh folder that is removed when the value is dropped, also after a failure.
    struct Scratch(PathBuf);

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn a_temporary_name_goes_while_the_other_name_cannot_be_opened_to_keep_it() {
        let scratch = Scratch(
            std::env::temp_dir().join(format!("easylabs-ir-kept-name-{}", std::process::id())),
        );
        fs::create_dir_all(&scratch.0).unwrap();
        let temporary = scratch.0.join(".recipe.json.1.2.tmp");
        let target = scratch.0.join("recipe.json");
        fs::write(&temporary, b"ours").unwrap();
        fs::hard_link(&temporary, &target).unwrap();
        let ours = identity_of_name(&temporary).unwrap();
        // Shares reading and writing, not removing: opening the target to keep its name
        // fails with a sharing violation, as it does on a server that counts per file.
        let hold = |path: &PathBuf| {
            OpenOptions::new()
                .read(true)
                .share_mode(0x1 | 0x2)
                .open(path)
                .unwrap()
        };
        let holder = hold(&target);
        assert!(easylabs_caps::names::open_name(&target).is_err());
        let removal = REAL.remove(&temporary, ours, Some(&target)).unwrap();
        assert_eq!(removal, Removal::Removed);
        assert!(temporary.symlink_metadata().is_err());
        drop(holder);
        assert_eq!(fs::read(&target).unwrap(), b"ours");
        // A target that is another file does not count as the second name.
        let last = scratch.0.join(".recipe.json.1.3.tmp");
        fs::write(&last, b"the only name").unwrap();
        let only = identity_of_name(&last).unwrap();
        let holder = hold(&target);
        let removal = REAL.remove(&last, only, Some(&target)).unwrap();
        drop(holder);
        assert_eq!(removal, Removal::Alone);
        assert_eq!(fs::read(&last).unwrap(), b"the only name");
    }
}
