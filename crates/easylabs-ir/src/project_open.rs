//! Opening a file inside a project folder and checking the opened file, not only its path.
//!
//! [`resolve_in_project`] checks a path, and a reader then opens it by name: two steps,
//! between which another program can swap a folder for a junction. [`open_in_project`]
//! narrows that gap with what the standard library offers. It opens the file without
//! following a link at its last part, checks the opened file itself, and then checks the
//! path once more while the file is open.
//!
//! # What is left open
//!
//! A folder of the path can still be swapped for a junction before the file is opened and
//! swapped back before the second check. That is noticed only if the file reached through
//! the junction differs from the file the path names afterwards. On Unix the comparison is
//! exact (device and inode). On Windows the standard library hands out the identity of a
//! file (volume and file index) only in an unstable feature, so the comparison uses what
//! it does hand out: creation time, last write time, size and attributes. A program that
//! sets the times of a file inside the project to those of a file outside can pass it.

use crate::{
    PathError, ReadError,
    graph_error::printable,
    project_path::{is_link, resolve_in_project},
};
use std::{
    fs::{self, File, Metadata, OpenOptions},
    io::{self, Read},
    path::{Path, PathBuf},
};

/// A file inside a project folder, opened by [`open_in_project`] and checked as an opened
/// file: a plain file, no link, within the size limit, and the file its path names.
#[derive(Debug)]
pub struct OpenedFile {
    path: PathBuf,
    file: File,
    size: u64,
}

impl OpenedFile {
    /// The path the file was opened at.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The size of the file in bytes when it was opened.
    pub fn size(&self) -> u64 {
        self.size
    }

    /// The open file.
    pub fn into_file(self) -> File {
        self.file
    }
}

impl Read for OpenedFile {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.file.read(buffer)
    }
}

/// `FILE_SHARE_READ | FILE_SHARE_WRITE`: while the file is open, others may read and
/// write it, but not rename or delete it, nor rename a folder above it.
#[cfg(windows)]
const SHARE_READ_WRITE: u32 = 0x1 | 0x2;

/// `FILE_FLAG_OPEN_REPARSE_POINT`: a link at the last part of the path is opened itself,
/// not followed, so that it can be refused.
#[cfg(windows)]
const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;

/// Opens `path` for reading, without following a link at its last part on Windows.
fn open_unfollowed(path: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options
            .share_mode(SHARE_READ_WRITE)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
    }
    options.open(path)
}

/// Whether `opened`, the metadata of an open file, and `named`, the metadata of the entry
/// the path names now, describe the same file.
fn same_file(opened: &Metadata, named: &Metadata) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        opened.dev() == named.dev() && opened.ino() == named.ino()
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        opened.creation_time() == named.creation_time()
            && opened.last_write_time() == named.last_write_time()
            && opened.file_size() == named.file_size()
            && opened.file_attributes() == named.file_attributes()
    }
    #[cfg(not(any(unix, windows)))]
    {
        opened.len() == named.len()
            && opened.modified().ok() == named.modified().ok()
            && opened.file_type() == named.file_type()
    }
}

/// Opens the file at `relative` inside the project folder `root` for reading, and hands it
/// out only once the opened file itself is checked.
///
/// 1. The path is resolved with [`resolve_in_project`], with all of its rules.
/// 2. The file is opened without following a link at its last part (on Windows). Others
///    may still read and write it, but on Windows not rename or delete it, nor rename a
///    folder above it, while it is open. On Unix what is no plain file is not even opened:
///    opening a pipe would wait until someone writes into it.
/// 3. The opened file has to be a plain file and no link ([`PathError::Link`]), and hold
///    at most `max_file_bytes` bytes ([`ReadError::TooLarge`] in [`PathError::Read`]).
/// 4. The path is resolved once more, and the entry it names now has to be the opened
///    file; otherwise the file or a folder above it changed while it was opened
///    ([`PathError::Io`]).
///
/// Read from the returned file rather than opening the path again. See the module
/// documentation for what is left open.
pub fn open_in_project(
    root: &Path,
    relative: &str,
    max_path_bytes: usize,
    max_file_bytes: u64,
) -> Result<OpenedFile, PathError> {
    let path = resolve_in_project(root, relative, max_path_bytes)?;
    let unreadable = |error: io::Error| {
        PathError::Read(ReadError::File {
            detail: error.to_string(),
        })
    };
    let not_a_file = || {
        PathError::Read(ReadError::File {
            detail: "it is not a file".to_owned(),
        })
    };
    if cfg!(unix) && fs::symlink_metadata(&path).is_ok_and(|found| !found.is_file()) {
        return Err(not_a_file());
    }
    let file = open_unfollowed(&path).map_err(unreadable)?;
    let opened = file.metadata().map_err(unreadable)?;
    if is_link(&opened) {
        return Err(PathError::Link {
            path: printable(relative),
        });
    }
    if !opened.is_file() {
        return Err(not_a_file());
    }
    if opened.len() > max_file_bytes {
        return Err(PathError::Read(ReadError::TooLarge {
            limit: usize::try_from(max_file_bytes).unwrap_or(usize::MAX),
        }));
    }
    let changed = || PathError::Io {
        path: printable(relative),
        detail: "the file or a folder above it changed while it was opened; try again".to_owned(),
    };
    let again = resolve_in_project(root, relative, max_path_bytes)?;
    let named = fs::symlink_metadata(&again).map_err(|_| changed())?;
    if again != path || is_link(&named) || !same_file(&opened, &named) {
        return Err(changed());
    }
    Ok(OpenedFile {
        path,
        file,
        size: opened.len(),
    })
}

/// Reads the whole of `opened`, which may hold at most `max_bytes` bytes; at most one byte
/// more than the limit is read, also when the file grows while it is read.
pub(crate) fn read_all(opened: OpenedFile, max_bytes: u64) -> Result<Vec<u8>, PathError> {
    let mut bytes = Vec::new();
    opened
        .take(max_bytes.saturating_add(1))
        .read_to_end(&mut bytes)
        .map_err(|error| {
            PathError::Read(ReadError::File {
                detail: error.to_string(),
            })
        })?;
    if u64::try_from(bytes.len()).is_ok_and(|found| found <= max_bytes) {
        Ok(bytes)
    } else {
        Err(PathError::Read(ReadError::TooLarge {
            limit: usize::try_from(max_bytes).unwrap_or(usize::MAX),
        }))
    }
}
