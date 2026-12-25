//! The one project folder a server works for, and what one tool may see of it.

use crate::{
    access::{AccessError, Held, Root, is_shown, walk},
    error::{SetupError, shorten},
    settings::{Disclosure, Settings},
};
use easylabs_ir::{PathError, check_relative_path, fingerprint};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
    sync::Arc,
};

/// What an entry of a folder is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum EntryKind {
    /// A file.
    File,
    /// A folder.
    Folder,
}

/// One entry of a [`FolderListing`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FolderEntry {
    /// The name of the entry, as it is on disk.
    pub name: String,
    /// What it is.
    pub kind: EntryKind,
}

/// The entries of a folder a tool may see ([`Project::list`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FolderListing {
    /// The entries, ordered by name: at most [`crate::Limits::max_folder_entries`], the
    /// first ones by name.
    pub entries: Vec<FolderEntry>,
    /// Whether the folder holds more entries the tool may see.
    pub more: bool,
}

/// A folder of [`Settings::areas`], its parts in upper case.
#[derive(Debug)]
struct Area {
    parts: Vec<String>,
    kind: Disclosure,
}

/// What every view of the project shares.
#[derive(Debug)]
struct Shared {
    root: Root,
    max_path_bytes: usize,
    max_file_bytes: u64,
    max_folder_entries: usize,
    areas: Vec<Area>,
    /// The parts of the proposal folder, in upper case.
    proposal_folder: Vec<String>,
}

/// What a view may reach.
#[derive(Debug, Clone, PartialEq, Eq)]
enum View {
    /// Everything: the view of the program and of the server itself.
    Everything,
    /// The view of one tool: the areas of `kinds`, and hidden entries if `hidden`.
    Tool {
        kinds: BTreeSet<Disclosure>,
        hidden: bool,
    },
}

/// An open project folder, and what may be seen of it. Every file the server or a command
/// reads goes through it and through [`crate::access`]: nothing outside the folder can be
/// reached, no link inside it is followed, and what was checked is what is read.
///
/// A tool gets a view of its own: it reaches no hidden file or folder unless
/// [`Disclosure::HiddenPaths`] is released, and no area of [`Settings::areas`] unless the
/// kind of the area is released and the tool declares it ([`crate::ToolHandler::reveals`]).
/// To the tool, what it may not reach does not exist; only a path that names it as text
/// (a part that starts with `.`, a path inside an area) is refused as such. What an
/// acceptance keeps in the proposal folder is closed to every tool, whatever is released: it
/// may hold content of any area.
///
/// The folder is held open while a project of it exists, so it cannot be renamed. It only
/// reads. Writing is left to the server, which writes proposals and nothing else.
#[derive(Debug, Clone)]
pub struct Project {
    shared: Arc<Shared>,
    view: View,
}

impl Project {
    /// Opens the folder `root` with the limits and areas of `settings`, which have to have
    /// passed [`Settings::check`]. This view reaches everything.
    pub fn open(root: &Path, settings: &Settings) -> Result<Self, SetupError> {
        let root = Root::open(root).map_err(|error| SetupError::ProjectFolder {
            detail: error.to_string(),
        })?;
        let areas = settings
            .areas
            .iter()
            .map(|(folder, kind)| Area {
                parts: folder.split('/').map(str::to_uppercase).collect(),
                kind: *kind,
            })
            .collect();
        let limits = &settings.limits;
        let proposal_folder = settings.proposal_folder.split('/');
        Ok(Self {
            shared: Arc::new(Shared {
                root,
                max_path_bytes: limits.max_path_bytes,
                max_file_bytes: limits.max_file_bytes,
                max_folder_entries: limits.max_folder_entries,
                areas,
                proposal_folder: proposal_folder.map(str::to_uppercase).collect(),
            }),
            view: View::Everything,
        })
    }

    /// The view of a tool that declares `reveals`, under the releases of `settings`.
    pub(crate) fn for_tool(&self, reveals: &[Disclosure], settings: &Settings) -> Self {
        Self {
            shared: Arc::clone(&self.shared),
            view: View::Tool {
                kinds: reveals
                    .iter()
                    .copied()
                    .filter(|kind| settings.is_released(*kind))
                    .collect(),
                hidden: settings.is_released(Disclosure::HiddenPaths),
            },
        }
    }

    /// The resolved project folder.
    pub fn root(&self) -> &Path {
        self.shared.root.path()
    }

    /// The longest path inside the folder, in bytes.
    pub fn max_path_bytes(&self) -> usize {
        self.shared.max_path_bytes
    }

    /// The largest file [`Project::read`] reads, in bytes.
    pub fn max_file_bytes(&self) -> u64 {
        self.shared.max_file_bytes
    }

    /// Whether this view reaches hidden files and folders.
    fn hidden(&self) -> bool {
        match &self.view {
            View::Everything => true,
            View::Tool { hidden, .. } => *hidden,
        }
    }

    /// Whether `parts` lie in an area this view may not reach.
    fn is_closed<'a>(&self, parts: impl Iterator<Item = &'a str> + Clone) -> bool {
        let View::Tool { kinds, .. } = &self.view else {
            return false;
        };
        self.shared.areas.iter().any(|area| {
            !kinds.contains(&area.kind)
                && area.parts.len() <= parts.clone().count()
                && area
                    .parts
                    .iter()
                    .zip(parts.clone())
                    .all(|(closed, part)| *closed == part.to_uppercase())
        })
    }

    /// Whether `parts` name something a tool may never reach: a name in the proposal folder
    /// that starts with a dot, as everything does that an acceptance keeps there.
    fn is_kept<'a>(&self, parts: impl Iterator<Item = &'a str> + Clone) -> bool {
        let folder = &self.shared.proposal_folder;
        self.view != View::Everything
            && parts
                .clone()
                .nth(folder.len())
                .is_some_and(|name| name.starts_with('.'))
            && folder
                .iter()
                .zip(parts)
                .all(|(folder, part)| *folder == part.to_uppercase())
    }

    /// Refuses `relative` as text: the text rules of `easylabs-ir`, a hidden part this
    /// view may not reach, a path in an area it may not reach, what an acceptance keeps.
    fn check(&self, relative: &str) -> Result<(), AccessError> {
        check_relative_path(relative, self.shared.max_path_bytes)?;
        let path = || shorten(relative);
        if !self.hidden() && relative.split('/').any(|part| part.starts_with('.')) {
            return Err(AccessError::Hidden { path: path() });
        }
        if self.is_closed(relative.split('/')) || self.is_kept(relative.split('/')) {
            return Err(AccessError::Closed { path: path() });
        }
        Ok(())
    }

    /// Opens `relative` and holds it, see [`crate::access::walk`].
    pub(crate) fn hold(&self, relative: &str) -> Result<Held, AccessError> {
        self.check(relative)?;
        walk(&self.shared.root, relative, self.hidden())
    }

    /// Reads the file at `relative`, which may hold at most `max_bytes` bytes.
    pub(crate) fn read_at_most(
        &self,
        relative: &str,
        max_bytes: u64,
    ) -> Result<Vec<u8>, AccessError> {
        let held = self.hold(relative)?;
        if held.is_dir() {
            return Err(AccessError::NotAFile {
                path: shorten(relative),
            });
        }
        Ok(held.read(max_bytes)?)
    }

    /// Reads the file at `relative`, which may hold at most the file limit.
    pub fn read(&self, relative: &str) -> Result<Vec<u8>, AccessError> {
        self.read_at_most(relative, self.shared.max_file_bytes)
    }

    /// The SHA-256 of the file at `relative`, or `None` if there is none this view may
    /// reach. A folder is refused.
    pub fn fingerprint(&self, relative: &str) -> Result<Option<String>, AccessError> {
        match self.read(relative) {
            Ok(bytes) => Ok(Some(fingerprint(&bytes))),
            Err(AccessError::NotFound { .. }) => Ok(None),
            Err(error) => Err(error),
        }
    }

    /// Whether the plain path `relative` reaches an entry on disk, also under another name
    /// (a short 8.3 name, another spelling of the case) or through a link. For the program
    /// only: a tool must not learn it.
    pub(crate) fn is_taken(&self, relative: &str) -> bool {
        let path = relative
            .split('/')
            .fold(self.root().to_path_buf(), |path, part| path.join(part));
        fs::symlink_metadata(path).is_ok()
    }

    /// The entries of the folder at `relative` (`""` for the project folder) this view
    /// may see: no link, no hidden entry it may not reach, nothing in an area it may not
    /// reach, and no name a path could not name.
    pub fn list(&self, relative: &str) -> Result<FolderListing, AccessError> {
        let held = if relative.is_empty() {
            None
        } else {
            let held = self.hold(relative)?;
            if !held.is_dir() {
                return Err(AccessError::NotAFolder {
                    path: shorten(relative),
                });
            }
            Some(held)
        };
        let folder = held.as_ref().map_or(self.root(), Held::path);
        let io_error = |error: std::io::Error| {
            AccessError::Path(PathError::Io {
                path: shorten(relative),
                detail: error.to_string(),
            })
        };
        let limit = self.shared.max_folder_entries;
        let mut shown = BTreeMap::new();
        let mut more = false;
        for entry in fs::read_dir(folder).map_err(io_error)? {
            let entry = entry.map_err(io_error)?;
            let Ok(name) = entry.file_name().into_string() else {
                continue;
            };
            let child = if relative.is_empty() {
                name.clone()
            } else {
                format!("{relative}/{name}")
            };
            // The listing of a folder is taken without following links.
            let Ok(metadata) = entry.metadata() else {
                continue;
            };
            if self.check(&child).is_err() || !is_shown(&metadata, self.hidden()) {
                continue;
            }
            let kind = if metadata.is_dir() {
                EntryKind::Folder
            } else {
                EntryKind::File
            };
            shown.insert(name, kind);
            if shown.len() > limit {
                shown.pop_last();
                more = true;
            }
        }
        Ok(FolderListing {
            entries: shown
                .into_iter()
                .map(|(name, kind)| FolderEntry { name, kind })
                .collect(),
            more,
        })
    }
}
