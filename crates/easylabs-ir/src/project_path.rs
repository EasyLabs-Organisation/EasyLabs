//! Paths inside a project folder, resolved against the folder on disk.
//!
//! A path in a file of a project is text, and a downloaded folder can hold a symbolic link
//! or a junction under a harmless name: `data` may lead to the home folder of the user.
//! [`resolve_in_project`] turns the text into a path of the file system and refuses one
//! that passes through a link or leaves the folder. Every reader and writer of a path that
//! comes from a project file goes through it, or through
//! [`open_in_project`](crate::open_in_project), [`read_in_project`] and
//! [`write_in_project`].
//!
//! # What is left open
//!
//! The check and the use of the path are two steps. A program that runs on the machine at
//! the same time can replace a checked folder by a junction in between; a folder that only
//! came from elsewhere cannot. A reader narrows this with
//! [`open_in_project`](crate::open_in_project), which checks the opened file; a writer does
//! not: [`write_in_project`] writes by name. Hard links are not found: on Windows the
//! standard library does not tell the number of names of a file. They cannot point to
//! another drive, and an archive or a clone does not make one to a file outside of it.

use crate::{
    ReadError, WriteError, WriteOptions, Written,
    file_names::shown_name,
    graph_error::{preview, printable},
    missing::says_missing,
    path_rules::path_fault,
    project_open::{open_in_project, read_all},
    write_atomic,
};
use std::{
    fs::{self, Metadata},
    path::{Path, PathBuf},
};

/// Why a path inside a project folder was refused. Each kind has a stable code.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PathError {
    /// The text is not a path inside a folder.
    #[error("\"{path}\" is not a path inside the project folder: {reason}")]
    Invalid {
        /// The refused text, shortened and with control characters made visible.
        path: String,
        /// The rule that is broken.
        reason: String,
    },
    /// The project folder itself cannot be found or resolved.
    #[error("the project folder \"{shown}\" cannot be resolved: {detail}")]
    Root {
        /// The project folder as it was given, as a full path.
        root: String,
        /// What the operating system reported.
        detail: String,
        /// The name of the project folder the message uses: its own name, without the
        /// folders above it.
        shown: String,
    },
    /// A part of the path is a symbolic link, a junction or another redirection.
    #[error(
        "\"{path}\" is a symbolic link or junction; EasyLabs does not follow links inside a \
         project folder"
    )]
    Link {
        /// The part of the path, from the project folder on, that is a link.
        path: String,
    },
    /// The path leads out of the project folder once the file system has resolved it.
    #[error("\"{path}\" leads out of the project folder")]
    Outside {
        /// The path inside the project, as it was given.
        path: String,
    },
    /// The operating system refused to describe a part of the path.
    #[error("\"{path}\" cannot be checked: {detail}")]
    Io {
        /// The part of the path, from the project folder on.
        path: String,
        /// What the operating system reported.
        detail: String,
    },
    /// The file was found but could not be read. The code is the code of the
    /// [`ReadError`].
    #[error(transparent)]
    Read(#[from] ReadError),
    /// The file could not be written. The code is the code of the [`WriteError`].
    #[error(transparent)]
    Write(#[from] WriteError),
}

impl PathError {
    /// The stable code of this kind of error.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Invalid { .. } => "EL-IR-301",
            Self::Root { .. } => "EL-IR-302",
            Self::Link { .. } => "EL-IR-303",
            Self::Outside { .. } => "EL-IR-304",
            Self::Io { .. } => "EL-IR-305",
            Self::Read(error) => error.code(),
            Self::Write(error) => error.code(),
        }
    }
}

/// `FILE_ATTRIBUTE_REPARSE_POINT`: the entry redirects to something else. Symbolic links
/// and junctions carry it, and so do other kinds of redirection.
#[cfg(windows)]
const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;

/// Whether the entry described by `metadata` is a link of any kind: a symbolic link, a junction or
/// another reparse point of Windows. `metadata` has to come from [`fs::symlink_metadata`], which
/// describes a link and not its target.
pub fn is_link(metadata: &Metadata) -> bool {
    #[cfg(windows)]
    let redirects = {
        use std::os::windows::fs::MetadataExt;
        metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
    };
    #[cfg(not(windows))]
    let redirects = false;
    metadata.file_type().is_symlink() || redirects
}

/// Refuses `relative` if it is not, as text, a path inside a folder of at most
/// `max_path_bytes` bytes, written with `/`.
///
/// These are the text rules of [`resolve_in_project`] and of every `check` of the file
/// formats: not empty, no control character, not absolute, no drive, share or stream, no
/// empty, `.` or `..` part, no part that ends in a dot or a space, no character Windows
/// does not allow in a file name (`< > " | ? *`), no Windows device name (`CON`, `nul.txt`,
/// `COM0`, `LPT¹`, `clock$`, ...), no part in the form of a short 8.3 name (`PROGRA~1`, see
/// [`is_short_name`](crate::is_short_name)). The only error is [`PathError::Invalid`].
///
/// This is the tier for paths a person writes: spaces and letters outside ASCII stay
/// allowed. A path a program names itself is held to the stricter
/// [`check_portable_path`](crate::check_portable_path).
///
/// The text alone says nothing about links on disk: a path that is opened or written has
/// to go through [`resolve_in_project`].
pub fn check_relative_path(relative: &str, max_path_bytes: usize) -> Result<(), PathError> {
    check_text(relative, max_path_bytes)
}

fn check_text(relative: &str, max_path_bytes: usize) -> Result<(), PathError> {
    let reason = if relative.is_empty() {
        Some("it is empty".to_owned())
    } else if relative.len() > max_path_bytes {
        Some(format!(
            "it is {} bytes long, the limit is {max_path_bytes}",
            relative.len()
        ))
    } else if relative.chars().any(char::is_control) {
        Some("it contains a control character".to_owned())
    } else {
        path_fault(relative).map(str::to_owned)
    };
    match reason {
        Some(reason) => Err(PathError::Invalid {
            path: preview(relative),
            reason,
        }),
        None => Ok(()),
    }
}

/// Resolves `relative`, a path inside the project folder `root` written with `/`, to a
/// path of the file system.
///
/// Refused are, in this order:
///
/// 1. text that is not a path inside a folder ([`PathError::Invalid`]): empty, longer than
///    `max_path_bytes`, a control character, absolute, a drive, share or stream, a `.` or
///    `..` part, a part that ends in a dot or a space, a character Windows does not allow,
///    the name of a Windows device, a part in the form of a short 8.3 name;
/// 2. a project folder that cannot be resolved ([`PathError::Root`]);
/// 3. any part of the path that exists and is a symbolic link, a junction or another
///    reparse point, also one that points back into the project ([`PathError::Link`]);
/// 4. a path whose existing part leads out of the project folder once the file system has
///    resolved it ([`PathError::Outside`]), as a second line behind the third rule.
///
/// The project folder itself may be reached through a link; it is resolved first. The
/// path may name a file that does not exist yet, so that it can be written. The result
/// starts with the resolved project folder.
pub fn resolve_in_project(
    root: &Path,
    relative: &str,
    max_path_bytes: usize,
) -> Result<PathBuf, PathError> {
    check_text(relative, max_path_bytes)?;
    let root_error = |detail: String| PathError::Root {
        root: printable(&root.display().to_string()),
        detail,
        shown: shown_name(root),
    };
    let base = fs::canonicalize(root).map_err(|error| root_error(error.to_string()))?;
    if !base.is_dir() {
        return Err(root_error("it is not a folder".to_owned()));
    }

    let mut current = base.clone();
    let mut deepest_existing = base.clone();
    let mut walked = String::new();
    let mut exists = true;
    for part in relative.split('/') {
        current.push(part);
        if !walked.is_empty() {
            walked.push('/');
        }
        walked.push_str(part);
        if !exists {
            continue;
        }
        match fs::symlink_metadata(&current) {
            Ok(metadata) if is_link(&metadata) => {
                return Err(PathError::Link {
                    path: printable(&walked),
                });
            }
            Ok(_) => deepest_existing.clone_from(&current),
            Err(error) if says_missing(&error) => exists = false,
            Err(error) => {
                return Err(PathError::Io {
                    path: printable(&walked),
                    detail: error.to_string(),
                });
            }
        }
    }

    let resolved = fs::canonicalize(&deepest_existing).map_err(|error| PathError::Io {
        path: printable(relative),
        detail: error.to_string(),
    })?;
    if !resolved.starts_with(&base) {
        return Err(PathError::Outside {
            path: printable(relative),
        });
    }
    Ok(current)
}

/// Reads the file at `relative` inside the project folder `root`, which may hold at most
/// `max_file_bytes` bytes.
///
/// The file is opened and checked with [`open_in_project`](crate::open_in_project): the
/// path is resolved, and the opened file is checked again before it is read. At most one
/// byte more than the limit is read.
pub fn read_in_project(
    root: &Path,
    relative: &str,
    max_path_bytes: usize,
    max_file_bytes: u64,
) -> Result<Vec<u8>, PathError> {
    let opened = open_in_project(root, relative, max_path_bytes, max_file_bytes)?;
    read_all(opened, max_file_bytes)
}

/// Writes `bytes` to the file at `relative` inside the project folder `root` with
/// [`write_atomic`], and returns the path it was written to and what the write did.
///
/// The path is resolved with [`resolve_in_project`], so the folder the file is written to
/// and the file itself are no link. The folder has to exist. Messages, also those of a
/// temporary file that could not be removed ([`Written::left_over`]), name files by their
/// path inside the project.
pub fn write_in_project(
    root: &Path,
    relative: &str,
    max_path_bytes: usize,
    bytes: &[u8],
    options: WriteOptions,
) -> Result<(PathBuf, Written), PathError> {
    let path = resolve_in_project(root, relative, max_path_bytes)?;
    let mut written =
        write_atomic(&path, bytes, options).map_err(|error| error.with_shown(relative))?;
    written.left_over = written.left_over.map(|left| left.beside(relative));
    Ok((path, written))
}
