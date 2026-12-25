//! Working only inside the folder of the components, also when a folder of it, the folder
//! itself or a folder above it is a link or is replaced by one while a step runs.
//!
//! Two parts, used together before a step reads, writes or deletes anything:
//!
//! - **The check** is the one of the project files, [`easylabs_ir::resolve_in_project`]
//!   and [`easylabs_ir::open_in_project`]: no part of the way below the root is a symbolic
//!   link, a junction or another reparse point, and nothing leads out of the root. On top,
//!   the root itself has to resolve to the folder it resolved to when it was opened, so a
//!   folder above it that was replaced by a junction since is noticed.
//! - **The pin** keeps the checked way as it is while the step runs: on Windows a folder
//!   that is open without the right to share deletion can be neither renamed nor deleted,
//!   and neither can any folder above it. The folder is opened first and checked after, so
//!   that what was checked is what stays. A step holds the pins of the folders it works in
//!   until it is done; every lock holds the pins of the root and its own folders.
//!
//! On other systems a folder that is open can still be renamed. There the check is made
//! right before each step, and a swap between the check and the step is not noticed.

use crate::Layout;
use easylabs_ir::{OpenedFile, PathError, ReadError, open_in_project, resolve_in_project};
use std::{
    fs::{self, File, OpenOptions},
    io::{self, ErrorKind, Read},
    path::{Path, PathBuf},
};

/// The longest path below the root the checks accept, in bytes.
const MAX_PATH_BYTES: usize = 4096;

/// What a refused link is reported as.
pub(crate) const LINK: &str = "it is a symbolic link or a junction, or a folder above it was \
     replaced by one; EasyLabs does not follow links in the components folder";

/// The error of a refused link or of a root that moved.
pub(crate) fn refused() -> io::Error {
    io::Error::other(LINK)
}

/// Folders held open so that they stay where they are. Dropping it lets go.
#[derive(Debug, Default)]
pub(crate) struct Pins {
    _folders: Vec<File>,
}

/// `FILE_SHARE_READ | FILE_SHARE_WRITE`: others may read and write in the folder, but not
/// rename or delete it, nor a folder above it.
#[cfg(windows)]
const SHARE_READ_WRITE: u32 = 0x1 | 0x2;

/// `FILE_FLAG_BACKUP_SEMANTICS`, which a folder needs to be opened at all, and
/// `FILE_FLAG_OPEN_REPARSE_POINT`, which opens a link itself so that it can be refused.
#[cfg(windows)]
const OPEN_FOLDER_UNFOLLOWED: u32 = 0x0200_0000 | 0x0020_0000;

/// `FILE_ATTRIBUTE_REPARSE_POINT`: the entry redirects to something else.
#[cfg(windows)]
const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;

/// Whether `metadata` describes a link of any kind (a junction too).
pub(crate) fn is_link(metadata: &fs::Metadata) -> bool {
    #[cfg(windows)]
    let redirects = {
        use std::os::windows::fs::MetadataExt;
        metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
    };
    #[cfg(not(windows))]
    let redirects = false;
    metadata.file_type().is_symlink() || redirects
}

/// Opens the folder `path` and keeps it open; refused if it is a link or not a folder.
fn hold(path: &Path) -> io::Result<File> {
    #[cfg(windows)]
    let file = {
        use std::os::windows::fs::OpenOptionsExt;
        OpenOptions::new()
            .read(true)
            .share_mode(SHARE_READ_WRITE)
            .custom_flags(OPEN_FOLDER_UNFOLLOWED)
            .open(path)?
    };
    #[cfg(not(windows))]
    let file = {
        if fs::symlink_metadata(path).is_ok_and(|metadata| is_link(&metadata)) {
            return Err(refused());
        }
        OpenOptions::new().read(true).open(path)?
    };
    let metadata = file.metadata()?;
    if is_link(&metadata) || !metadata.is_dir() {
        return Err(refused());
    }
    Ok(file)
}

/// `path` below the root as text with `/`; refused if it is not below the root.
fn relative(layout: &Layout, path: &Path) -> io::Result<String> {
    let below = path.strip_prefix(layout.root()).map_err(|_| refused())?;
    let mut parts = Vec::new();
    for part in below.components() {
        match part {
            std::path::Component::Normal(name) => {
                parts.push(name.to_str().ok_or_else(refused)?.to_owned());
            }
            _ => return Err(refused()),
        }
    }
    Ok(parts.join("/"))
}

/// The error of a refused check, as an error of the step.
fn path_error(error: PathError) -> io::Error {
    match error {
        PathError::Link { .. } | PathError::Outside { .. } | PathError::Root { .. } => refused(),
        other => io::Error::other(other.to_string()),
    }
}

/// Checks that the root still resolves to the folder it resolved to when it was opened,
/// and that the way from it to `path` holds no link.
fn check(layout: &Layout, path: &Path) -> io::Result<()> {
    if fs::canonicalize(layout.root())? != layout.resolved() {
        return Err(refused());
    }
    let below = relative(layout, path)?;
    if below.is_empty() {
        return Ok(());
    }
    resolve_in_project(layout.root(), &below, MAX_PATH_BYTES)
        .map(|_| ())
        .map_err(path_error)
}

/// Holds the folder `path` (the root or a folder below it) and checks the way to it.
pub(crate) fn folder(layout: &Layout, path: &Path) -> io::Result<Pins> {
    let held = hold(path)?;
    check(layout, path)?;
    Ok(Pins {
        _folders: vec![held],
    })
}

/// Holds the folder that holds `path` and checks the way to it.
pub(crate) fn parent(layout: &Layout, path: &Path) -> io::Result<Pins> {
    match path.parent() {
        Some(above) if above.starts_with(layout.root()) => folder(layout, above),
        _ => Err(refused()),
    }
}

/// Holds the root and the folders of the layout that every step works in, and checks them.
///
/// The root is held first and checked to resolve as it did; each folder of the layout is
/// then a direct child of a held root, so opening it without following a link and finding
/// a real folder is the whole check, without resolving the way again.
pub(crate) fn store(layout: &Layout) -> io::Result<Pins> {
    let mut held = Vec::new();
    let mut folders = layout.fixed_folders().into_iter();
    if let Some(root) = folders.next() {
        held.push(hold(&root)?);
        check(layout, &root)?;
    }
    for path in folders {
        held.push(hold(&path)?);
    }
    #[cfg(not(windows))]
    for path in layout.fixed_folders() {
        check(layout, &path)?;
    }
    Ok(Pins { _folders: held })
}

/// Makes `path`, below the root, a real folder: every missing part is created, and a part
/// that is a link or a file is refused. Returns the pin of the folder.
pub(crate) fn real_folder(layout: &Layout, path: &Path) -> io::Result<Pins> {
    let below = relative(layout, path)?;
    let mut current = layout.root().to_path_buf();
    let mut pins = folder(layout, &current)?;
    for part in below.split('/').filter(|part| !part.is_empty()) {
        current.push(part);
        match fs::create_dir(&current) {
            Ok(()) => {}
            Err(error) if error.kind() == ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error),
        }
        // The folder above stays pinned while the next one is checked and pinned.
        let next = folder(layout, &current)?;
        pins = next;
    }
    Ok(pins)
}

/// Opens the regular file `path` below the root for reading, through
/// [`easylabs_ir::open_in_project`]: no link on the way or at the end, and the opened file
/// is the one the path names. `NotFound` if nothing is there; a file over `max_bytes` is
/// [`ErrorKind::FileTooLarge`].
pub(crate) fn open_file(layout: &Layout, path: &Path, max_bytes: u64) -> io::Result<OpenedFile> {
    fs::symlink_metadata(path)?;
    let below = relative(layout, path)?;
    open_in_project(layout.root(), &below, MAX_PATH_BYTES, max_bytes).map_err(|error| match error {
        PathError::Read(ReadError::TooLarge { .. }) => {
            io::Error::new(ErrorKind::FileTooLarge, "the file is too large")
        }
        other => path_error(other),
    })
}

/// Reads the regular file `path` below the root if it holds at most `max_bytes` bytes;
/// `None` if it is larger. Nothing is read through a link.
pub(crate) fn read_bounded(
    layout: &Layout,
    path: &Path,
    max_bytes: u64,
) -> io::Result<Option<Vec<u8>>> {
    let _pins = parent(layout, path)?;
    let opened = match open_file(layout, path, max_bytes) {
        Ok(opened) => opened,
        Err(error) if error.kind() == ErrorKind::FileTooLarge => return Ok(None),
        Err(error) => return Err(error),
    };
    let mut bytes = Vec::new();
    opened
        .take(max_bytes.saturating_add(1))
        .read_to_end(&mut bytes)?;
    Ok(u64::try_from(bytes.len())
        .ok()
        .filter(|length| *length <= max_bytes)
        .map(|_| bytes))
}

/// The path a person can use for `canonical`, the resolved root: on Windows without the
/// `\\?\` prefix where the plain form names the same folder.
pub(crate) fn plain(canonical: &Path) -> PathBuf {
    #[cfg(windows)]
    {
        let text = canonical.to_string_lossy();
        let candidate = if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
            Some(format!(r"\\{rest}"))
        } else {
            text.strip_prefix(r"\\?\")
                .filter(|rest| rest.as_bytes().get(1) == Some(&b':'))
                .map(str::to_owned)
        };
        if let Some(candidate) = candidate
            && fs::canonicalize(&candidate).is_ok_and(|again| again == canonical)
        {
            return PathBuf::from(candidate);
        }
    }
    canonical.to_path_buf()
}
