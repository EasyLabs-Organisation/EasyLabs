//! Why a file was not written, and how far the write had come.

use crate::{LeftOver, file_names::shown_name, graph_error::printable};
use std::{
    io::{self, ErrorKind},
    path::{Component, Path},
};

/// How far a write that failed had come, and so what the target holds now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WriteStage {
    /// Nothing was written: no temporary file was made, nothing was moved, the target is
    /// as it was.
    NothingWritten,
    /// A temporary file was written, or partly written, and the target is as it was. The
    /// temporary file was removed again, unless another program held it until the end of
    /// the retry time; then it is left behind under a name that ends in
    /// [`TEMPORARY_SUFFIX`](crate::TEMPORARY_SUFFIX), and [`WriteError::left_over`] names it
    /// with the reason. For [`publish_temporary_file`](crate::publish_temporary_file) the
    /// temporary file is the caller's and stays; for [`rename_file`](crate::rename_file)
    /// the file is under its old name.
    TargetUnchanged,
    /// Nothing of the new content reached the target, but the target, which did not exist
    /// before, is an empty file now, or may be one if the drive cannot be reached any more:
    /// on a file system without hard links the write claimed the name with an empty file,
    /// the step after it failed, and removing the empty file again failed too, or claiming
    /// it reported an error and the empty file cannot be told apart from one another
    /// program made at that moment. The message says why; the empty file can be deleted.
    EmptyTarget,
    /// Only for [`rename_file`](crate::rename_file): the file has its new name and still
    /// its old one, both naming the same content. Removing the old name failed, and so
    /// did removing the new one again, which is not tried if the file had both names before
    /// the move. The message says why.
    BothNames,
    /// It is not known whether the target has its new content for good. Either it has, but
    /// the folder could not be flushed, so that the new state may not survive a power
    /// failure. Or a step reported an error and the system did not say what the names hold,
    /// as when the connection to a network drive drops: then the target is as it was or has
    /// its whole new content, never a part, and a file that was moved has its old name, its
    /// new one or both. A caller must not treat what the target held before as still being
    /// there, and must keep every other copy of it.
    Unclear,
}

/// Why a file was not written. Each kind has a stable code.
///
/// Every kind carries the full path of the target in `path`, and in `shown` the name its
/// message uses: the name of the file, or its path inside the project when the write knew
/// the project ([`write_in_project`](crate::write_in_project),
/// [`WriteError::relative_to`]). A message never holds the folders of the machine, which
/// name the person.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum WriteError {
    /// The target exists and may not be replaced: it is a file and `overwrite` is off, or
    /// it is a folder.
    #[error("\"{shown}\" already exists and was not replaced{}", left(left_over.as_deref()))]
    Exists {
        /// The full path of the target.
        path: String,
        /// How far the write had come: [`WriteStage::NothingWritten`] for a folder, which
        /// is found before anything is written, otherwise [`WriteStage::TargetUnchanged`].
        stage: WriteStage,
        /// The name of the target the message uses.
        shown: String,
        /// The temporary file of the write, if it could not be removed (see
        /// [`WriteError::left_over`]).
        left_over: Option<Box<LeftOver>>,
    },
    /// The target has no file name, for example because it ends in `..`.
    #[error("\"{shown}\" does not name a file")]
    NoFileName {
        /// The full path of the target.
        path: String,
        /// The name of the target the message uses.
        shown: String,
    },
    /// The operating system refused a step of the write.
    #[error(
        "writing \"{shown}\" failed while {operation}{}: {detail}{}",
        tries(*attempts),
        left(left_over.as_deref())
    )]
    Io {
        /// The full path of the target.
        path: String,
        /// The step that failed.
        operation: &'static str,
        /// What the operating system reported.
        detail: String,
        /// The kind of error the operating system reported, for a caller that decides by
        /// it.
        kind: ErrorKind,
        /// The error number of the operating system, if it gave one.
        os_code: Option<i32>,
        /// How far the write had come, and so what the target holds now.
        stage: WriteStage,
        /// How many times the step was tried; more than 1 when another program held a file
        /// (see [`RetryLimits`](crate::RetryLimits)).
        attempts: u32,
        /// The name of the target the message uses.
        shown: String,
        /// The temporary file of the write, if it could not be removed (see
        /// [`WriteError::left_over`]).
        left_over: Option<Box<LeftOver>>,
    },
}

/// The part of a message that names a temporary file that stays, if one does.
fn left(left_over: Option<&LeftOver>) -> String {
    left_over.map_or_else(String::new, |left| format!("; {left}"))
}

/// The part of a message that says how often a step was tried, if more than once.
fn tries(attempts: u32) -> String {
    if attempts > 1 {
        format!(" ({attempts} tries)")
    } else {
        String::new()
    }
}

impl WriteError {
    /// The stable code of this kind of error.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Exists { .. } => "EL-IR-221",
            Self::NoFileName { .. } => "EL-IR-222",
            Self::Io { .. } => "EL-IR-223",
        }
    }

    /// How far the write had come, and so what the target holds now.
    pub fn stage(&self) -> WriteStage {
        match self {
            Self::Exists { stage, .. } | Self::Io { stage, .. } => *stage,
            Self::NoFileName { .. } => WriteStage::NothingWritten,
        }
    }

    /// The full path of the target.
    pub fn path(&self) -> &str {
        match self {
            Self::Exists { path, .. } | Self::NoFileName { path, .. } | Self::Io { path, .. } => {
                path
            }
        }
    }

    /// The name of the target the message uses.
    pub fn shown(&self) -> &str {
        match self {
            Self::Exists { shown, .. }
            | Self::NoFileName { shown, .. }
            | Self::Io { shown, .. } => shown,
        }
    }

    /// The temporary file of the write, if it could not be removed: after a failure the
    /// target is as it was ([`WriteStage::TargetUnchanged`]), an empty file
    /// ([`WriteStage::EmptyTarget`]) or has its new content, as far as is known
    /// ([`WriteStage::Unclear`]), and the temporary file holds what was to be written, or
    /// nothing if creating it reported an error.
    /// [`remove_left_over`](crate::remove_left_over) removes it.
    pub fn left_over(&self) -> Option<&LeftOver> {
        match self {
            Self::Exists { left_over, .. } | Self::Io { left_over, .. } => left_over.as_deref(),
            Self::NoFileName { .. } => None,
        }
    }

    /// This error with its message naming the target `shown`, for example its path inside
    /// the project, and a temporary file that stays beside it. Hidden characters are made
    /// visible.
    pub fn with_shown(mut self, shown: &str) -> Self {
        let text = printable(shown);
        match &mut self {
            Self::Exists {
                shown, left_over, ..
            }
            | Self::Io {
                shown, left_over, ..
            } => {
                if let Some(left) = left_over {
                    **left = left.as_ref().clone().beside(&text);
                }
                *shown = text;
            }
            Self::NoFileName { shown, .. } => *shown = text,
        }
        self
    }

    /// This error with `left`, the temporary file of the write that could not be removed.
    pub(crate) fn with_left_over(mut self, left: Option<LeftOver>) -> Self {
        if let Self::Exists { left_over, .. } | Self::Io { left_over, .. } = &mut self {
            *left_over = left.map(Box::new);
        }
        self
    }

    /// This error with `note` added to what the system reported, for what else a failed
    /// step left behind. The kind and the code of the error stay those of the system.
    pub(crate) fn with_note(mut self, note: &str) -> Self {
        if let Self::Io { detail, .. } = &mut self {
            detail.push_str("; ");
            detail.push_str(note);
        }
        self
    }

    /// This error with its message naming the target by its path inside the folder `root`,
    /// written with `/`, if the target lies inside `root` (as given or resolved);
    /// otherwise the error is returned as it is.
    pub fn relative_to(self, root: &Path) -> Self {
        let target = Path::new(self.path());
        let inside = target
            .strip_prefix(root)
            .map(Path::to_path_buf)
            .ok()
            .or_else(|| {
                let resolved = std::fs::canonicalize(root).ok()?;
                target.strip_prefix(&resolved).map(Path::to_path_buf).ok()
            });
        match inside.as_deref().and_then(slash_path) {
            Some(relative) => self.with_shown(&relative),
            None => self,
        }
    }

    /// The error that `path` exists, after a write had come to `stage`.
    pub(crate) fn exists(path: &Path, stage: WriteStage) -> Self {
        Self::Exists {
            path: path.display().to_string(),
            stage,
            shown: shown_name(path),
            left_over: None,
        }
    }

    /// The error that `path` has no file name.
    pub(crate) fn no_file_name(path: &Path) -> Self {
        Self::NoFileName {
            path: path.display().to_string(),
            shown: shown_name(path),
        }
    }

    /// The [`WriteError::Io`] of `failed` on the way to `path`.
    pub(crate) fn io(path: &Path, failed: Failed, stage: WriteStage, attempts: u32) -> Self {
        Self::Io {
            path: path.display().to_string(),
            operation: failed.operation,
            detail: failed.error.to_string(),
            kind: failed.error.kind(),
            os_code: failed.error.raw_os_error(),
            stage,
            attempts,
            shown: shown_name(path),
            left_over: None,
        }
    }
}

/// `relative`, a path of plain parts, written with `/`; `None` if it has another part.
fn slash_path(relative: &Path) -> Option<String> {
    let mut parts = Vec::new();
    for component in relative.components() {
        match component {
            Component::Normal(part) => parts.push(part.to_string_lossy().into_owned()),
            _ => return None,
        }
    }
    (!parts.is_empty()).then(|| parts.join("/"))
}

/// A step of a write that the operating system refused: the step and the error.
#[derive(Debug)]
pub(crate) struct Failed {
    pub(crate) operation: &'static str,
    pub(crate) error: io::Error,
}

impl Failed {
    /// `error` of the step `operation`.
    pub(crate) fn new(operation: &'static str, error: io::Error) -> Self {
        Self { operation, error }
    }
}
