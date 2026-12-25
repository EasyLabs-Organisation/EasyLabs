//! Where catalogs and files come from.
//!
//! A [`Source`] hands out the catalog and the files of entries as streams of known length.
//! [`LocalFolderSource`] reads a folder; a download over the network implements the same
//! trait. A source is not trusted: everything it delivers is checked by the caller against
//! the catalog, and the catalog is checked against the limits of the caller.

use crate::{Entry, FileSpec, check_entry_id, check_relative_path, check_version};
use std::{
    fmt,
    fs::File,
    io::{self, Read},
    path::{Path, PathBuf},
};

/// A stream of bytes and the length the source announces for it.
///
/// The announced length is a claim: the reader may deliver more or fewer bytes, and the
/// caller has to stop reading at the length it expects.
pub struct Download {
    /// The length the source announces, in bytes.
    pub length: u64,
    /// The bytes.
    pub reader: Box<dyn Read + Send>,
}

impl fmt::Debug for Download {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Download")
            .field("length", &self.length)
            .finish_non_exhaustive()
    }
}

/// Why a source could not deliver. Each kind has a stable code.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SourceError {
    /// The source does not have it.
    #[error("the source does not have {what}")]
    NotFound {
        /// What was asked for.
        what: String,
    },
    /// Reading from the source failed.
    #[error("reading {what} from the source failed: {detail}")]
    Io {
        /// What was asked for.
        what: String,
        /// What the system reported.
        detail: String,
    },
    /// The source refuses the request, for example because a name in it is not safe.
    #[error("the source refuses {what}: {reason}")]
    Refused {
        /// What was asked for.
        what: String,
        /// Why.
        reason: String,
    },
}

impl SourceError {
    /// The stable code of this kind of error.
    pub fn code(&self) -> &'static str {
        match self {
            Self::NotFound { .. } => "EL-COMP-101",
            Self::Io { .. } => "EL-COMP-102",
            Self::Refused { .. } => "EL-COMP-103",
        }
    }
}

/// A place that offers a catalog and the files of its entries.
pub trait Source {
    /// Opens the catalog the source offers.
    fn open_catalog(&self) -> Result<Download, SourceError>;

    /// Opens the file `file` of `entry`.
    fn open_file(&self, entry: &Entry, file: &FileSpec) -> Result<Download, SourceError>;
}

/// A source in a local folder, for example a mounted share or an unpacked offline bundle.
///
/// The folder holds the catalog as `catalog.json` and each file of an entry at
/// `files/<entry id>/<version>/<path>`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalFolderSource {
    folder: PathBuf,
}

/// The name of the catalog in a [`LocalFolderSource`].
const CATALOG_FILE: &str = "catalog.json";

impl LocalFolderSource {
    /// A source that reads `folder`.
    pub fn new(folder: impl Into<PathBuf>) -> Self {
        Self {
            folder: folder.into(),
        }
    }

    /// The folder this source reads.
    pub fn folder(&self) -> &Path {
        &self.folder
    }

    /// Where this source keeps its catalog.
    pub fn catalog_path(&self) -> PathBuf {
        self.folder.join(CATALOG_FILE)
    }

    /// Where this source keeps the file `path` of version `version` of the entry `id`.
    ///
    /// The names are checked again here, without length limits, so that no request leads
    /// outside the folder, whoever built it.
    pub fn file_path(&self, id: &str, version: &str, path: &str) -> Result<PathBuf, SourceError> {
        let what = || format!("\"{path}\" of \"{id}\" {version}");
        let refused = |reason: String| SourceError::Refused {
            what: what(),
            reason,
        };
        check_entry_id(id, usize::MAX).map_err(|fault| refused(format!("the id: {fault}")))?;
        check_version(version, usize::MAX)
            .map_err(|fault| refused(format!("the version: {fault}")))?;
        check_relative_path(path, usize::MAX)
            .map_err(|fault| refused(format!("the path: {fault}")))?;
        let mut target = self.folder.join("files").join(id).join(version);
        target.extend(path.split('/'));
        Ok(target)
    }
}

/// Opens the regular file at `path` with its length.
fn open_regular(path: &Path, what: String) -> Result<Download, SourceError> {
    let failed = |error: io::Error| {
        if easylabs_ir::nothing_at(path, &error) {
            SourceError::NotFound { what: what.clone() }
        } else {
            SourceError::Io {
                what: what.clone(),
                detail: error.to_string(),
            }
        }
    };
    let file = File::open(path).map_err(failed)?;
    let metadata = file.metadata().map_err(failed)?;
    if !metadata.is_file() {
        return Err(SourceError::NotFound { what });
    }
    Ok(Download {
        length: metadata.len(),
        reader: Box::new(file),
    })
}

impl Source for LocalFolderSource {
    fn open_catalog(&self) -> Result<Download, SourceError> {
        open_regular(&self.catalog_path(), "the catalog".to_owned())
    }

    fn open_file(&self, entry: &Entry, file: &FileSpec) -> Result<Download, SourceError> {
        let path = self.file_path(&entry.id, &entry.version, &file.path)?;
        open_regular(
            &path,
            format!("\"{}\" of \"{}\" {}", file.path, entry.id, entry.version),
        )
    }
}
