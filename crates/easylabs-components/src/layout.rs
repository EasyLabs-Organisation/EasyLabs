//! Where installed components live on disk, and the file-system steps that never follow a
//! link out of that place.
//!
//! ```text
//! <root>/
//!   catalog.json             the catalog taken by "check for updates" (optional)
//!   installed/<id>/          one folder per installed entry
//!     receipt.json           written last: what was installed, file by file
//!     files/<path>           the files of the entry
//!   staging/<id>.<p>.<n>/    a download in progress, moved into installed/<id> when complete
//!   downloads/<id>/<rev>/    what a load of the library fetched so far, kept for resuming
//!   journal/<id>.json        a change of installed/<id> that has begun and is not finished
//!   checks/<id>.json         what the last check of the checksums of installed/<id> found
//!   locks/<id>.entry         the lock of an entry (see `lock.rs`)
//!   trash/<name>/            old versions moved aside by earlier builds; no longer written
//! ```
//!
//! Anything in `staging` that no running install uses and no journal names is a leftover
//! of a crash. Only files a receipt lists, with the size and SHA-256 checksum it lists,
//! count as written by EasyLabs; nothing else in `installed` or `trash` is ever deleted.

use crate::{NameFault, check_entry_id};
use std::{
    fs,
    io::{self, ErrorKind},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU32, Ordering},
};

/// The folders and files below the root of the installed components.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Layout {
    root: PathBuf,
    /// The root as the file system resolved it when the components were opened; every step
    /// checks that it still resolves to it (see `pin.rs`).
    resolved: PathBuf,
}

impl Layout {
    /// The layout below `root`, as it is written. [`Components::open`](crate::Components::open)
    /// resolves the root first, so that links in it and above it are followed once, then
    /// never again.
    pub fn new(root: impl Into<PathBuf>) -> Self {
        let root = root.into();
        Self {
            resolved: root.clone(),
            root,
        }
    }

    /// The layout below the folder `root` resolves to now.
    pub(crate) fn resolve(root: &Path) -> io::Result<Self> {
        let resolved = fs::canonicalize(root)?;
        Ok(Self {
            root: crate::pin::plain(&resolved),
            resolved,
        })
    }

    /// The root as it was resolved.
    pub(crate) fn resolved(&self) -> &Path {
        &self.resolved
    }

    /// The root and the folders below it that every step may work in, in this order.
    pub(crate) fn fixed_folders(&self) -> [PathBuf; 7] {
        [
            self.root.clone(),
            self.installed(),
            self.staging(),
            self.journal(),
            self.locks(),
            self.checks(),
            self.downloads(),
        ]
    }

    /// The folder of what the last check of each entry found.
    pub(crate) fn checks(&self) -> PathBuf {
        self.root.join("checks")
    }

    /// The root folder.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// The catalog taken by "check for updates".
    pub fn catalog_file(&self) -> PathBuf {
        self.root.join("catalog.json")
    }

    /// The folder that holds one folder per installed entry.
    pub fn installed(&self) -> PathBuf {
        self.root.join("installed")
    }

    /// The folder downloads are written to before they are complete.
    pub fn staging(&self) -> PathBuf {
        self.root.join("staging")
    }

    /// The folder of the library's downloads that are not installed yet: what came so far
    /// stays here after a stop, so that loading can resume. See
    /// [`Library`](crate::Library).
    pub fn downloads(&self) -> PathBuf {
        self.root.join("downloads")
    }

    /// The folder earlier builds moved old versions to. This build writes nothing there;
    /// what it finds there is listed by [`Components::leftovers`](crate::Components).
    pub fn trash(&self) -> PathBuf {
        self.root.join("trash")
    }

    /// The folder of the journals of changes that have begun and are not finished.
    pub fn journal(&self) -> PathBuf {
        self.root.join("journal")
    }

    /// The folder of the lock files.
    pub fn locks(&self) -> PathBuf {
        self.root.join("locks")
    }

    /// The folder of the entry `id`, if `id` is a valid entry id.
    pub fn entry_folder(&self, id: &str) -> Result<PathBuf, NameFault> {
        check_entry_id(id, usize::MAX)?;
        Ok(self.installed().join(id))
    }
}

/// The name of the receipt inside the folder of an entry.
pub(crate) const RECEIPT_FILE: &str = "receipt.json";
/// The name of the folder of the files inside the folder of an entry.
pub(crate) const FILES_FOLDER: &str = "files";

/// How often a free name for a staging folder is looked for.
const NAME_ATTEMPTS: u32 = 1_000;

/// `base` joined with a checked relative path written with `/`.
pub(crate) fn join_relative(base: &Path, relative: &str) -> PathBuf {
    let mut path = base.to_path_buf();
    path.extend(relative.split('/'));
    path
}

/// Gives the checked file `from` the name `to` through the one way of `easylabs-ir`
/// ([`easylabs_ir::rename_file`]): its content reaches the disk first, and a file of that
/// name is replaced in one step, as a rename does. The error names the file by its name.
pub(crate) fn move_checked_file(from: &Path, to: &Path) -> io::Result<()> {
    let replace = easylabs_ir::WriteOptions { overwrite: true };
    easylabs_ir::rename_file(from, to, replace, &easylabs_ir::RetryLimits::default()).map_err(
        |error| {
            let kind = match &error {
                easylabs_ir::WriteError::Io { kind, .. } => *kind,
                easylabs_ir::WriteError::Exists { .. } => ErrorKind::AlreadyExists,
                _ => ErrorKind::InvalidInput,
            };
            io::Error::new(kind, error.to_string())
        },
    )
}

/// What is found at a relative path below a folder, without following links.
pub(crate) enum Found {
    /// A regular file of this many bytes.
    File(u64),
    /// A real folder.
    Folder,
    /// Nothing.
    Missing,
    /// Something else: a link at the end, or a file or link on the way.
    Other,
}

/// Looks at `relative` below `base` part by part, so that a link in the middle is noticed
/// and never followed.
pub(crate) fn find_below(base: &Path, relative: &str) -> io::Result<Found> {
    let parts: Vec<&str> = relative.split('/').collect();
    let mut path = base.to_path_buf();
    for (index, part) in parts.iter().enumerate() {
        path.push(part);
        let metadata = match fs::symlink_metadata(&path) {
            Ok(metadata) => metadata,
            Err(error) if easylabs_ir::nothing_at(&path, &error) => return Ok(Found::Missing),
            Err(error) => return Err(error),
        };
        let last = index + 1 == parts.len();
        if last && metadata.is_file() {
            return Ok(Found::File(metadata.len()));
        }
        if last && metadata.is_dir() {
            return Ok(Found::Folder);
        }
        if last || !metadata.is_dir() {
            return Ok(Found::Other);
        }
    }
    Ok(Found::Missing)
}

/// Creates a new, empty folder `<parent>/<id>.<process>.<number>` under a name nothing has.
pub(crate) fn create_unique_folder(parent: &Path, id: &str) -> io::Result<PathBuf> {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let mut last_error = None;
    for _ in 0..NAME_ATTEMPTS {
        let number = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = parent.join(format!("{id}.{}.{number}", std::process::id()));
        match fs::create_dir(&path) {
            Ok(()) => return Ok(path),
            Err(error) if error.kind() == ErrorKind::AlreadyExists => last_error = Some(error),
            Err(error) => return Err(error),
        }
    }
    Err(last_error.unwrap_or_else(|| io::Error::other("no folder name was tried")))
}

/// The entry id in the name `<id>.<process>.<number>` of a staging folder, if the name has
/// that form.
pub(crate) fn id_of_staging(name: &str) -> Option<&str> {
    let mut parts = name.rsplitn(3, '.');
    let number = parts.next()?;
    let process = parts.next()?;
    let id = parts.next()?;
    let digits = |text: &str| !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit());
    (digits(number) && digits(process) && check_entry_id(id, usize::MAX).is_ok()).then_some(id)
}

/// Removes `path` whatever it is. A link is removed itself, never what it points to. Only
/// for folders EasyLabs made and filled itself (staging).
pub(crate) fn remove_any(path: &Path) -> io::Result<()> {
    let metadata = fs::symlink_metadata(path)?;
    if metadata.is_dir() {
        fs::remove_dir_all(path)
    } else {
        match fs::remove_file(path) {
            // A link to a folder is removed as a folder on Windows.
            Err(_) if metadata.file_type().is_symlink() => fs::remove_dir(path),
            other => other,
        }
    }
}

/// Removes `folder` if it is a real, empty folder; leaves it otherwise.
pub(crate) fn remove_if_empty(folder: &Path) -> io::Result<()> {
    match fs::symlink_metadata(folder) {
        Ok(metadata) if metadata.is_dir() => {}
        _ => return Ok(()),
    }
    if fs::read_dir(folder)?.next().is_none() {
        match fs::remove_dir(folder) {
            Err(error) if !easylabs_ir::nothing_at(folder, &error) => return Err(error),
            _ => {}
        }
    }
    Ok(())
}

/// Removes the folders on the way to each of `paths` (relative to `base`) that are empty,
/// the deepest first. Files are never touched.
pub(crate) fn remove_emptied_folders<'a>(
    base: &Path,
    paths: impl IntoIterator<Item = &'a str>,
) -> io::Result<()> {
    let mut parents: Vec<String> = Vec::new();
    for path in paths {
        let mut parent = path;
        while let Some((above, _)) = parent.rsplit_once('/') {
            if !parents.iter().any(|known| known == above) {
                parents.push(above.to_owned());
            }
            parent = above;
        }
    }
    parents.sort_by_key(|parent| std::cmp::Reverse(parent.matches('/').count()));
    for parent in parents {
        remove_if_empty(&join_relative(base, &parent))?;
    }
    Ok(())
}

/// Removes every folder below `folder`, and `folder` itself, that holds no file at any
/// depth. Files and links are never touched; a folder that holds one stays.
pub(crate) fn remove_empty_tree(folder: &Path) -> io::Result<()> {
    match fs::symlink_metadata(folder) {
        Ok(metadata) if metadata.is_dir() => {}
        Ok(_) => return Ok(()),
        Err(error) if easylabs_ir::nothing_at(folder, &error) => return Ok(()),
        Err(error) => return Err(error),
    }
    for item in fs::read_dir(folder)? {
        let item = item?;
        if item.file_type()?.is_dir() {
            remove_empty_tree(&item.path())?;
        }
    }
    remove_if_empty(folder)
}

/// Every regular file and link below `folder`, as paths relative to it with `/`, sorted.
/// Links are listed, never entered. A missing folder holds nothing.
pub(crate) fn list_below(folder: &Path) -> io::Result<Vec<String>> {
    let mut found = Vec::new();
    let mut pending = vec![(folder.to_path_buf(), String::new())];
    while let Some((path, prefix)) = pending.pop() {
        let items = match fs::read_dir(&path) {
            Ok(items) => items,
            Err(error) if prefix.is_empty() && easylabs_ir::nothing_at(&path, &error) => {
                return Ok(Vec::new());
            }
            Err(error) => return Err(error),
        };
        for item in items {
            let item = item?;
            let name = item.file_name().to_string_lossy().into_owned();
            let relative = if prefix.is_empty() {
                name
            } else {
                format!("{prefix}/{name}")
            };
            if item.file_type()?.is_dir() {
                pending.push((item.path(), relative));
            } else {
                found.push(relative);
            }
        }
    }
    found.sort();
    Ok(found)
}

/// The folders and files directly in `folder`, if it exists: each name, for messages and
/// comparisons, with its path.
pub(crate) fn names_in(folder: &Path) -> io::Result<Vec<(String, PathBuf)>> {
    let items = match fs::read_dir(folder) {
        Ok(items) => items,
        Err(error) if easylabs_ir::nothing_at(folder, &error) => return Ok(Vec::new()),
        Err(error) => return Err(error),
    };
    let mut names = Vec::new();
    for item in items {
        let item = item?;
        names.push((item.file_name().to_string_lossy().into_owned(), item.path()));
    }
    names.sort();
    Ok(names)
}
