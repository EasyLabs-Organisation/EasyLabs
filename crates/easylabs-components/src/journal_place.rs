//! Putting a file of the new version in its place, never replacing anything (a part of
//! `journal.rs`).

use super::{ChangeError, Journal, io_error, shown, step};
use crate::{
    CatalogLimits, Layout,
    layout::{FILES_FOLDER, join_relative},
    owned::{Held, held},
};
use easylabs_ir::{RetryLimits, WriteError, WriteOptions, rename_file};
use std::{fs, io, path::Path};

/// Moves every file of the new version that is still in staging to its place.
pub(super) fn place_new(
    layout: &Layout,
    limits: &CatalogLimits,
    journal: &Journal,
    from: &Path,
    files: &Path,
) -> Result<(), ChangeError> {
    let mut conflicts = Vec::new();
    for spec in &journal.new {
        let source = join_relative(from, &spec.path);
        if fs::symlink_metadata(&source).is_err() {
            continue;
        }
        let target = join_relative(files, &spec.path);
        // Both folders are real and stay where they are while the file moves.
        let parent = target.parent().unwrap_or(files);
        let _target = crate::pin::real_folder(layout, parent)
            .map_err(io_error(layout, "creating", parent))?;
        let _source =
            crate::pin::parent(layout, &source).map_err(io_error(layout, "looking at", &source))?;
        step()?;
        let placed = place(layout, &source, &target, || {
            Ok(held(layout, files, spec, limits)? == Held::Own)
        });
        match placed {
            Err(ChangeError::Conflict { .. }) => {
                conflicts.push(format!("{FILES_FOLDER}/{}", spec.path));
            }
            other => other?,
        }
    }
    if conflicts.is_empty() {
        Ok(())
    } else {
        Err(ChangeError::Conflict { paths: conflicts })
    }
}

/// Moves the staging file `source` to the name `target`, never replacing anything. If
/// `target` is taken by a file that `is_same` says has the new content (a stop between the
/// two steps of an earlier attempt), the staging copy is deleted instead. A move that
/// cannot be finished leaves the file in staging, where the journal finds it again.
pub(super) fn place(
    layout: &Layout,
    source: &Path,
    target: &Path,
    is_same: impl Fn() -> io::Result<bool>,
) -> Result<(), ChangeError> {
    let keep = WriteOptions { overwrite: false };
    match rename_file(source, target, keep, &RetryLimits::default()) {
        Ok(()) => Ok(()),
        Err(WriteError::Exists { .. }) => {
            if is_same().map_err(io_error(layout, "looking at", target))? {
                fs::remove_file(source).map_err(io_error(layout, "deleting", source))
            } else {
                Err(ChangeError::Conflict {
                    paths: vec![shown(layout, target)],
                })
            }
        }
        Err(error) => Err(ChangeError::Io {
            operation: "moving into place",
            path: shown(layout, target),
            detail: error.to_string(),
        }),
    }
}
