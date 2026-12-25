//! Reading a file only once it is known to be the file that was recorded: its size and its
//! SHA-256 checksum.

use crate::{
    BlockSource, DatasetSplit, Limits, LockedFile, PathError,
    checks::is_sha256,
    disk::{Identity, identity_of_open},
    file_names::shown_name,
    graph_error::{preview, printable},
    resolve_in_project,
};
use sha2::{Digest, Sha256};
use std::{
    fs::{File, OpenOptions},
    io::{self, Read, Seek, SeekFrom},
    path::{Path, PathBuf},
};

/// Why a file was not handed out. Each kind has a stable code.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum VerifyError {
    /// The path of the file was refused. The code is the code of the [`PathError`].
    #[error(transparent)]
    Path(#[from] PathError),
    /// The recorded checksum is not a SHA-256 checksum, so nothing can match it.
    #[error("the recorded checksum \"{found}\" is not 64 lower-case hex digits")]
    Expected {
        /// The recorded value, shortened and with control characters made visible.
        found: String,
    },
    /// The file could not be opened or read.
    #[error("\"{shown}\" could not be read: {detail}")]
    Io {
        /// The full path of the file.
        path: String,
        /// What the operating system reported.
        detail: String,
        /// The name of the file the message uses.
        shown: String,
    },
    /// The file is larger than the limit allows.
    #[error("\"{shown}\" is larger than the limit of {limit} bytes")]
    TooLarge {
        /// The full path of the file.
        path: String,
        /// The largest accepted size in bytes.
        limit: u64,
        /// The name of the file the message uses.
        shown: String,
    },
    /// The file does not have the recorded size.
    #[error("\"{shown}\" has {found} bytes, {expected} were recorded")]
    SizeMismatch {
        /// The full path of the file.
        path: String,
        /// The name of the file the message uses.
        shown: String,
        /// The recorded size.
        expected: u64,
        /// The size found.
        found: u64,
    },
    /// The file does not have the recorded checksum: it was changed or replaced.
    #[error("\"{shown}\" has the SHA-256 checksum {found}, {expected} was recorded")]
    ChecksumMismatch {
        /// The full path of the file.
        path: String,
        /// The name of the file the message uses.
        shown: String,
        /// The recorded checksum.
        expected: String,
        /// The checksum found.
        found: String,
    },
}

impl VerifyError {
    /// The stable code of this kind of error.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Path(error) => error.code(),
            Self::Io { .. } => "EL-IR-311",
            Self::TooLarge { .. } => "EL-IR-312",
            Self::SizeMismatch { .. } => "EL-IR-313",
            Self::ChecksumMismatch { .. } => "EL-IR-314",
            Self::Expected { .. } => "EL-IR-315",
        }
    }

    /// The name of the file the message uses, if the error names a file.
    pub fn shown(&self) -> Option<&str> {
        match self {
            Self::Io { shown, .. }
            | Self::TooLarge { shown, .. }
            | Self::SizeMismatch { shown, .. }
            | Self::ChecksumMismatch { shown, .. } => Some(shown),
            Self::Path(_) | Self::Expected { .. } => None,
        }
    }

    /// This error with its message naming the file `shown`, for example its path inside the
    /// project. Hidden characters are made visible.
    pub fn with_shown(mut self, shown: &str) -> Self {
        let text = printable(shown);
        match &mut self {
            Self::Io { shown, .. }
            | Self::TooLarge { shown, .. }
            | Self::SizeMismatch { shown, .. }
            | Self::ChecksumMismatch { shown, .. } => *shown = text,
            Self::Path(_) | Self::Expected { .. } => {}
        }
        self
    }
}

/// An open file whose size and checksum matched what was recorded.
///
/// Only [`verify_file`] makes one. It reads from the start of the file; the engine loads a
/// checkpoint from it (`Session::load` in `easylabs-api`).
#[derive(Debug)]
pub struct VerifiedFile {
    path: PathBuf,
    file: File,
    bytes: u64,
    sha256: String,
}

impl VerifiedFile {
    /// The path the file was opened at.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// What tells the open file apart from others, if the system says it.
    pub(crate) fn identity(&self) -> Option<Identity> {
        identity_of_open(&self.file).ok()
    }

    /// The size of the file in bytes.
    pub fn size(&self) -> u64 {
        self.bytes
    }

    /// The SHA-256 checksum of the file as 64 lower-case hex digits.
    pub fn sha256(&self) -> &str {
        &self.sha256
    }

    /// The open file.
    pub fn into_file(self) -> File {
        self.file
    }
}

impl Read for VerifiedFile {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.file.read(buffer)
    }
}

/// How many bytes are read and hashed at a time.
const CHUNK_BYTES: usize = 64 * 1024;

/// `FILE_SHARE_READ`: while the file is open for the check, others may read it, but not
/// write, rename or delete it.
#[cfg(windows)]
const FILE_SHARE_READ: u32 = 0x1;

/// Opens `path` for reading. On Windows no other program can change, rename or delete the
/// file while it is open, so the bytes that were checked are the bytes that are read.
fn open_for_check(path: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.share_mode(FILE_SHARE_READ);
    }
    options.open(path)
}

/// Opens the file at `path`, reads it once and checks it: at most `max_bytes` bytes, as
/// many as `bytes` if that is given, and the SHA-256 checksum `sha256`. The bytes that
/// were read are added to `keep` if it is given. Returns the open file and its size.
fn check_file(
    path: &Path,
    sha256: &str,
    bytes: Option<u64>,
    max_bytes: u64,
    mut keep: Option<&mut Vec<u8>>,
) -> Result<(File, u64), VerifyError> {
    if !is_sha256(sha256) {
        return Err(VerifyError::Expected {
            found: preview(sha256),
        });
    }
    let full = || printable(&path.display().to_string());
    let shown = || shown_name(path);
    let too_large = || VerifyError::TooLarge {
        path: full(),
        limit: max_bytes,
        shown: shown(),
    };
    let other_size = |expected: u64, found: u64| VerifyError::SizeMismatch {
        path: full(),
        shown: shown(),
        expected,
        found,
    };
    let failed = |error: io::Error| VerifyError::Io {
        path: full(),
        detail: error.to_string(),
        shown: shown(),
    };
    // The most bytes the file may have: the recorded size, if it is within the limit.
    let limit = match bytes {
        Some(expected) if expected > max_bytes => return Err(too_large()),
        Some(expected) => expected,
        None => max_bytes,
    };

    let file = open_for_check(path).map_err(failed)?;
    let listed = file.metadata().map_err(failed)?.len();
    if listed > max_bytes {
        return Err(too_large());
    }
    if let Some(expected) = bytes.filter(|expected| *expected != listed) {
        return Err(other_size(expected, listed));
    }

    // The file may grow while it is read; at most one byte beyond the limit is read.
    let mut reader = (&file).take(limit.saturating_add(1));
    let mut hasher = Sha256::new();
    let mut chunk = vec![0; CHUNK_BYTES];
    let mut total: u64 = 0;
    loop {
        let count = match crate::read_retrying(&mut reader, &mut chunk) {
            Ok(0) => break,
            Ok(count) => count,
            Err(error) => return Err(failed(error)),
        };
        total = total.saturating_add(u64::try_from(count).unwrap_or(u64::MAX));
        if total > limit {
            return Err(match bytes {
                Some(expected) => other_size(expected, total),
                None => too_large(),
            });
        }
        let piece = chunk.get(..count).unwrap_or_default();
        hasher.update(piece);
        if let Some(kept) = keep.as_deref_mut() {
            kept.extend_from_slice(piece);
        }
    }
    if let Some(expected) = bytes.filter(|expected| *expected != total) {
        return Err(other_size(expected, total));
    }
    let found = format!("{:x}", hasher.finalize());
    if found != sha256 {
        return Err(VerifyError::ChecksumMismatch {
            path: full(),
            shown: shown(),
            expected: sha256.to_owned(),
            found,
        });
    }
    (&file).seek(SeekFrom::Start(0)).map_err(failed)?;
    Ok((file, total))
}

/// Opens the file at `path` and hands it out only if it is the file that was recorded.
///
/// The file is read once from start to end while its SHA-256 checksum is formed; it has to
/// equal `sha256` (64 lower-case hex digits). With `bytes`, the file has to have exactly
/// that many bytes. A file over `max_bytes` bytes is refused before it is read, and
/// reading stops as soon as it would pass the limit, also when the file grows meanwhile.
/// Nothing is kept in memory beyond a small buffer, so files of any size can be checked.
///
/// The returned file is positioned at its start. On Windows it is open in a way that keeps
/// other programs from changing, renaming or deleting it, so reading from it gives the
/// bytes that were checked; read from it rather than opening the path again. Other
/// systems offer no such lock in the standard library.
///
/// The path is used as it is given: a path from a project file has to be resolved with
/// [`resolve_in_project`] first, as [`DatasetSplit::open_verified`],
/// [`LockedFile::open_verified`] and [`BlockSource::read_verified`] do.
pub fn verify_file(
    path: &Path,
    sha256: &str,
    bytes: Option<u64>,
    max_bytes: u64,
) -> Result<VerifiedFile, VerifyError> {
    let (file, size) = check_file(path, sha256, bytes, max_bytes, None)?;
    Ok(VerifiedFile {
        path: path.to_owned(),
        file,
        bytes: size,
        sha256: sha256.to_owned(),
    })
}

/// Reads the whole file at `path` and hands out its bytes only if it is the file that was
/// recorded, under the rules of [`verify_file`].
///
/// The bytes are read once; at most `max_bytes` bytes are held in memory.
pub fn read_verified(
    path: &Path,
    sha256: &str,
    bytes: Option<u64>,
    max_bytes: u64,
) -> Result<Vec<u8>, VerifyError> {
    let mut content = Vec::new();
    check_file(path, sha256, bytes, max_bytes, Some(&mut content))?;
    Ok(content)
}

impl DatasetSplit {
    /// Opens the file of the split inside the project folder `project`, once its path, size
    /// and checksum are checked.
    ///
    /// The path is resolved with [`resolve_in_project`]; the file may hold at most
    /// `limits.files.max_streamed_bytes` bytes.
    pub fn open_verified(
        &self,
        project: &Path,
        limits: &Limits,
    ) -> Result<VerifiedFile, VerifyError> {
        let path = resolve_in_project(project, &self.file, limits.graph.max_text_bytes)?;
        verify_file(
            &path,
            &self.sha256,
            Some(self.bytes),
            limits.files.max_streamed_bytes,
        )
        .map_err(|error| error.with_shown(&self.file))
    }
}

impl LockedFile {
    /// Opens the file of a model inside the project folder `project`, once its path, size
    /// and checksum are checked.
    ///
    /// `model_folder` is the folder of the model inside the project, written with `/`; the
    /// path of the file is relative to it. Both are resolved together with
    /// [`resolve_in_project`]; the file may hold at most `limits.files.max_streamed_bytes`
    /// bytes.
    pub fn open_verified(
        &self,
        project: &Path,
        model_folder: &str,
        limits: &Limits,
    ) -> Result<VerifiedFile, VerifyError> {
        let relative = format!("{model_folder}/{}", self.path);
        let path = resolve_in_project(project, &relative, limits.graph.max_text_bytes)?;
        verify_file(
            &path,
            &self.sha256,
            Some(self.bytes),
            limits.files.max_streamed_bytes,
        )
        .map_err(|error| error.with_shown(&relative))
    }
}

impl BlockSource {
    /// Reads the copy of the block source inside the project folder `project`, once its
    /// path and checksum are checked.
    ///
    /// `run_folder` is the folder of the run inside the project, written with `/`; the path
    /// of the copy is relative to it. Both are resolved together with
    /// [`resolve_in_project`]; the copy may hold at most `limits.files.max_file_bytes`
    /// bytes.
    pub fn read_verified(
        &self,
        project: &Path,
        run_folder: &str,
        limits: &Limits,
    ) -> Result<Vec<u8>, VerifyError> {
        let relative = format!("{run_folder}/{}", self.file);
        let path = resolve_in_project(project, &relative, limits.graph.max_text_bytes)?;
        read_verified(&path, &self.sha256, None, limits.files.max_file_bytes)
            .map_err(|error| error.with_shown(&relative))
    }
}
