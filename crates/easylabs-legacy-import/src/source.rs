//! Reading the old project folder: only plain files inside it, through no link.

use crate::LegacyError;
use std::{
    fs::{self, File, Metadata, OpenOptions},
    io::Read,
    path::{Path, PathBuf},
};

/// `FILE_ATTRIBUTE_REPARSE_POINT`: the entry redirects to something else. Symbolic links,
/// junctions and other redirections carry it.
#[cfg(windows)]
const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;

/// `FILE_FLAG_OPEN_REPARSE_POINT`: opening a redirection opens the redirection itself, not
/// what it points to, so that a file swapped for a link after the check is seen as a link.
#[cfg(windows)]
const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;

/// `FILE_SHARE_READ`: while a file is open here, others may read it but not change, rename
/// or delete it, so the bytes read are the bytes of one state of the file.
#[cfg(windows)]
const FILE_SHARE_READ: u32 = 0x1;

/// Whether `metadata`, from [`fs::symlink_metadata`], a folder entry or an open file,
/// describes a link of any kind: a symbolic link, a junction or another redirection.
pub(crate) fn is_link(metadata: &Metadata) -> bool {
    #[cfg(windows)]
    let redirects = {
        use std::os::windows::fs::MetadataExt;
        metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
    };
    #[cfg(not(windows))]
    let redirects = false;
    metadata.file_type().is_symlink() || redirects
}

/// The old project folder, resolved once, from which files are only read.
#[derive(Debug, Clone)]
pub(crate) struct OldFolder {
    root: PathBuf,
}

impl OldFolder {
    /// The folder `root`, which has to be a folder and not itself a link. Links above it
    /// are the choice of the caller and are resolved.
    pub(crate) fn new(root: &Path) -> Result<Self, LegacyError> {
        let shown = || crate::error::Place::described("(the old folder)");
        let metadata = fs::symlink_metadata(root).map_err(|error| LegacyError::Read {
            path: shown(),
            detail: error.to_string().into(),
        })?;
        if is_link(&metadata) || !metadata.is_dir() {
            return Err(LegacyError::Path {
                path: shown(),
                reason: "the old project has to be a folder, not a link".into(),
            });
        }
        let root = fs::canonicalize(root).map_err(|error| LegacyError::Read {
            path: shown(),
            detail: error.to_string().into(),
        })?;
        Ok(Self { root })
    }

    /// The resolved folder.
    pub(crate) fn root(&self) -> &Path {
        &self.root
    }

    /// Opens the plain file `relative` (with `/`) for reading.
    ///
    /// Refused is a path that is not a path inside a folder, a part of it that is a link, a
    /// file that is not a plain file, and a file that became a link between the check and
    /// the opening. On Windows the file is opened so that nobody can change it while it is
    /// open.
    pub(crate) fn open(&self, relative: &str) -> Result<(File, u64), LegacyError> {
        let refused = |reason: String| LegacyError::Path {
            path: crate::error::Place::inside(relative),
            reason: reason.into(),
        };
        let path = easylabs_ir::resolve_in_project(&self.root, relative, usize::MAX)
            .map_err(|error| refused(format!("{error} ({})", error.code())))?;
        let mut options = OpenOptions::new();
        options.read(true);
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            options
                .share_mode(FILE_SHARE_READ)
                .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
        }
        let file = options.open(&path).map_err(|error| LegacyError::Read {
            path: crate::error::Place::inside(relative),
            detail: error.to_string().into(),
        })?;
        let metadata = file.metadata().map_err(|error| LegacyError::Read {
            path: crate::error::Place::inside(relative),
            detail: error.to_string().into(),
        })?;
        if is_link(&metadata) || !metadata.is_file() || !same_entry(&path, &metadata) {
            return Err(refused(
                "it is not a plain file, or it became a link after it was checked".to_owned(),
            ));
        }
        Ok((file, metadata.len()))
    }

    /// Reads the plain file `relative`, which may hold at most `limit` bytes; at most one
    /// byte more is read.
    pub(crate) fn read(&self, relative: &str, limit: u64) -> Result<Vec<u8>, LegacyError> {
        let (file, length) = self.open(relative)?;
        let too_large = || LegacyError::TooLarge {
            path: crate::error::Place::inside(relative),
            limit,
        };
        if length > limit {
            return Err(too_large());
        }
        let mut bytes = Vec::new();
        file.take(limit.saturating_add(1))
            .read_to_end(&mut bytes)
            .map_err(|error| LegacyError::Read {
                path: crate::error::Place::inside(relative),
                detail: error.to_string().into(),
            })?;
        if u64::try_from(bytes.len()).map_or(true, |read| read > limit) {
            return Err(too_large());
        }
        Ok(bytes)
    }
}

/// Whether the entry at `path` is still the file that was opened: on Unix the same device
/// and file number, so that a link put in its place after the opening is noticed. Windows
/// opened the entry itself, not what it might point to, so the open file is checked
/// directly.
#[cfg(unix)]
fn same_entry(path: &Path, opened: &Metadata) -> bool {
    use std::os::unix::fs::MetadataExt;
    fs::symlink_metadata(path).is_ok_and(|now| {
        !now.file_type().is_symlink() && now.dev() == opened.dev() && now.ino() == opened.ino()
    })
}

#[cfg(not(unix))]
fn same_entry(_path: &Path, _opened: &Metadata) -> bool {
    true
}

#[cfg(test)]
mod tests {
    use super::OldFolder;
    use std::{fs, path::PathBuf};

    fn scratch(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!(
            "easylabs-legacy-source-{name}-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).expect("scratch");
        folder
    }

    #[test]
    fn a_folder_swapped_for_a_link_after_the_survey_is_not_read() {
        let old = scratch("old");
        let outside = scratch("outside");
        fs::create_dir(old.join("sub")).expect("sub");
        fs::write(old.join("sub/file.json"), b"{}").expect("file");
        fs::write(outside.join("file.json"), b"{\"secret\":1}").expect("outside");
        let folder = OldFolder::new(&old).expect("folder");
        assert_eq!(folder.read("sub/file.json", 100).expect("plain"), b"{}");
        fs::remove_dir_all(old.join("sub")).expect("remove");
        // Judged by its result, never skipped; refusing it does not go through it.
        easylabs_ir::test_links::link_folder(&old.join("sub"), &outside);
        let error = folder
            .read("sub/file.json", 100)
            .expect_err("through a link");
        assert_eq!(error.code(), "EL-LEGACY-010");
        assert!(folder.read("../x", 100).is_err());
        assert!(folder.read("sub", 100).is_err(), "a folder is no file");
        let _ = fs::remove_dir_all(&old);
        let _ = fs::remove_dir_all(&outside);
    }
}
