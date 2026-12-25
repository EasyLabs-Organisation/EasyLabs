//! Replacing a file of a project only while it still is the one the user's work was made
//! from. Graphs and recipes are both saved this way.

use crate::{
    CoreError, GraphBase, GraphWrite,
    project_write::{check_json_size, json_bytes},
};
use easylabs_ir::{
    LeftOver, Limits, PathError, ReadError, WriteOptions, read_in_project, resolve_in_project,
    write_in_project,
};
use std::{fs, io::ErrorKind, path::Path};

/// A JSON file directly in a folder of a project, whose name was checked.
#[derive(Clone, Copy)]
pub(crate) struct NamedFile<'a> {
    /// The folder of the project.
    pub(crate) root: &'a Path,
    /// The folder inside the project, made if it is missing.
    pub(crate) folder: &'a str,
    /// The file, relative to the project.
    pub(crate) relative: &'a str,
    /// The limits of the project.
    pub(crate) limits: &'a Limits,
    /// What identifies the value in the bytes of such a file; an error if they hold none
    /// this build reads.
    pub(crate) identity: fn(&[u8]) -> Result<String, CoreError>,
}

impl NamedFile<'_> {
    /// Writes `bytes` to the file if `base` allows it; `changed` is the error for a file
    /// that someone else changed or made. A file that already holds the
    /// same value is no conflict. The file is looked at right before it is replaced; a
    /// program that writes it in that very moment is not noticed.
    ///
    /// Returns what identifies the content of the file now, and the temporary file of the
    /// write that could not be removed, if one stays.
    pub(crate) fn save(
        self,
        bytes: &[u8],
        base: &GraphBase,
        changed: impl Fn() -> CoreError,
    ) -> Result<(String, Option<LeftOver>), CoreError> {
        // The file is written only if it can be read again.
        check_json_size(bytes, self.relative, self.limits)?;
        // Of what a reader of the file will find, not of the value in memory.
        let fingerprint = (self.identity)(bytes)?;
        let write = match base {
            GraphBase::Any => GraphWrite::Replace,
            GraphBase::New | GraphBase::Read(_) => match self.on_disk()? {
                OnDisk::Nothing => GraphWrite::New,
                OnDisk::Known(found) if found == fingerprint => GraphWrite::Replace,
                OnDisk::Known(found) if matches!(base, GraphBase::Read(read) if *read == found) => {
                    GraphWrite::Replace
                }
                OnDisk::Known(_) | OnDisk::Other => return Err(changed()),
            },
        };
        match self.write(bytes, write) {
            Ok(left) => Ok((fingerprint, left)),
            // Another program made the file after the look at it.
            Err(error @ CoreError::Publish { .. })
                if !matches!(self.on_disk(), Ok(OnDisk::Nothing)) =>
            {
                let left = error.left_over().into_iter().cloned().collect();
                Err(changed().leaving(left))
            }
            Err(error) => Err(error),
        }
    }

    /// Writes `bytes` to the file, and makes its folder first if it is missing.
    pub(crate) fn write(
        self,
        bytes: &[u8],
        write: GraphWrite,
    ) -> Result<Option<LeftOver>, CoreError> {
        let max_path = self.limits.graph.max_text_bytes;
        let folder = resolve_in_project(self.root, self.folder, max_path)?;
        match fs::create_dir(&folder) {
            Ok(()) => {}
            Err(error) if error.kind() == ErrorKind::AlreadyExists => {}
            Err(error) => {
                return Err(CoreError::Invalid {
                    what: format!("the folder \"{}\"", self.folder),
                    reason: format!("it could not be made: {error}"),
                });
            }
        }
        let left_over = if write == GraphWrite::Replace {
            // The folder may have been made just now; the path is resolved again inside.
            let (_, written) = write_in_project(
                self.root,
                self.relative,
                max_path,
                bytes,
                WriteOptions { overwrite: true },
            )?;
            written.left_over
        } else {
            let (_, left_over) =
                crate::project::write_new(self.root, self.relative, bytes, self.limits)?;
            left_over
        };
        Ok(left_over)
    }

    /// Looks at the file.
    fn on_disk(self) -> Result<OnDisk, CoreError> {
        if is_missing(self.root, self.relative, self.limits)? {
            return Ok(OnDisk::Nothing);
        }
        let bytes = match read_in_project(
            self.root,
            self.relative,
            self.limits.graph.max_text_bytes,
            json_bytes(self.limits),
        ) {
            Ok(bytes) => bytes,
            Err(PathError::Read(ReadError::TooLarge { .. })) => return Ok(OnDisk::Other),
            Err(error) => return Err(error.into()),
        };
        Ok((self.identity)(&bytes).map_or(OnDisk::Other, OnDisk::Known))
    }
}

/// What is at the place of a file now.
enum OnDisk {
    /// Nothing.
    Nothing,
    /// A value of the kind that is to be saved, with this fingerprint.
    Known(String),
    /// A file that holds nothing of that kind this build reads.
    Other,
}

/// Whether nothing is at `relative` inside `root`.
pub(crate) fn is_missing(root: &Path, relative: &str, limits: &Limits) -> Result<bool, CoreError> {
    let path = resolve_in_project(root, relative, limits.graph.max_text_bytes)?;
    Ok(easylabs_ir::is_missing(&path))
}
