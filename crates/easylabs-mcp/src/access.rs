//! Opening a path inside the project folder so that nothing can be swapped in between the
//! check and the use.
//!
//! [`walk`] goes from the project folder down, one part of the path at a time. Each part
//! is opened and held open, and every check is made on what was opened: that it is no
//! link, that it does not carry the Windows attribute "hidden" or "system" (unless hidden
//! files are released), and that its name on disk is exactly the name that was asked for,
//! so that neither a short 8.3 name nor another spelling of the case reaches it. The file
//! is then read through the handle that was checked.
//!
//! On Windows a part is opened without sharing the right to delete. While it is held, it
//! and every folder above it can be neither renamed nor removed, so the path keeps leading
//! to what was checked. Elsewhere the identity of a part is compared after opening (device
//! and inode); that closes the gap for reading, but a folder can still be renamed while it
//! is held.
//!
//! A file that has another name too (a hard link) is refused like a link: it may be a file
//! of someone else, or a closed file, under an open name. Writing never changes such a file:
//! a file is written in one step under a new name that then replaces the old one.

use crate::{error::shorten, fault};
use easylabs_ir::{PathError, ReadError};
use std::{
    fs::{self, File, Metadata},
    io::{self, ErrorKind, Read},
    path::{Path, PathBuf},
};

/// Why a path inside the project could not be used.
///
/// A file a tool may not know of is [`AccessError::NotFound`], the same as a file that does
/// not exist, with the same message: a hidden file, one in a closed area reached by another
/// name, and every name on disk that is not exactly the name asked for.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum AccessError {
    /// A part of the path starts with `.`, and hidden files and folders are not released.
    #[error("\"{path}\" names a hidden file or folder, which is not released")]
    Hidden {
        /// The path as it was asked for, shortened.
        path: String,
    },
    /// The path lies in an area of a kind the tool may not read
    /// ([`crate::Settings::areas`]).
    #[error("\"{path}\" lies in an area this tool may not read")]
    Closed {
        /// The path as it was asked for, shortened.
        path: String,
    },
    /// Nothing that may be read is at the path.
    #[error("\"{path}\" was not found")]
    NotFound {
        /// The path as it was asked for, shortened.
        path: String,
    },
    /// The path leads to a folder where a file is needed.
    #[error("\"{path}\" is a folder, not a file")]
    NotAFile {
        /// The path as it was asked for, shortened.
        path: String,
    },
    /// The path leads to a file where a folder is needed.
    #[error("\"{path}\" is a file, not a folder")]
    NotAFolder {
        /// The path as it was asked for, shortened.
        path: String,
    },
    /// The path breaks a text rule, or a part of it is a link or cannot be opened. The
    /// code is the code of the [`PathError`].
    #[error(transparent)]
    Path(#[from] PathError),
    /// The file could not be read or is larger than the limit. The code is the code of
    /// the [`ReadError`].
    #[error(transparent)]
    Read(#[from] ReadError),
}

impl AccessError {
    /// The stable code of this kind of error.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Hidden { .. } => "EL-MCP-501",
            Self::Closed { .. } => "EL-MCP-502",
            Self::NotFound { .. } => "EL-MCP-503",
            Self::NotAFile { .. } => "EL-MCP-504",
            Self::NotAFolder { .. } => "EL-MCP-505",
            Self::Path(error) => error.code(),
            Self::Read(error) => error.code(),
        }
    }

    /// Nothing that may be read is at `relative`.
    pub(crate) fn not_found(relative: &str) -> Self {
        Self::NotFound {
            path: shorten(relative),
        }
    }
}

/// `FILE_ATTRIBUTE_HIDDEN | FILE_ATTRIBUTE_SYSTEM`.
#[cfg(windows)]
const HIDING_ATTRIBUTES: u32 = 0x2 | 0x4;
/// `FILE_ATTRIBUTE_REPARSE_POINT`: links, junctions and every other redirection.
#[cfg(windows)]
const REPARSE_ATTRIBUTE: u32 = 0x400;

/// Whether `metadata` describes an entry Windows hides (attribute hidden or system).
fn is_hidden_entry(metadata: &Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        metadata.file_attributes() & HIDING_ATTRIBUTES != 0
    }
    #[cfg(not(windows))]
    {
        let _ = metadata;
        false
    }
}

/// Whether `metadata`, taken without following links, describes a link of any kind.
pub(crate) fn is_link(metadata: &Metadata) -> bool {
    #[cfg(windows)]
    let redirects = {
        use std::os::windows::fs::MetadataExt;
        metadata.file_attributes() & REPARSE_ATTRIBUTE != 0
    };
    #[cfg(not(windows))]
    let redirects = false;
    metadata.file_type().is_symlink() || redirects
}

/// Whether the entry of a folder listing described by `metadata` is shown under the
/// rule `hidden`: no link and, unless hidden files are released, no hidden entry.
pub(crate) fn is_shown(metadata: &Metadata, hidden: bool) -> bool {
    !is_link(metadata) && (hidden || !is_hidden_entry(metadata))
}

/// Opens the entry at `path` itself, a link as a link, and holds it so that it can be
/// neither renamed nor removed.
fn open_entry(path: &Path) -> io::Result<File> {
    let mut options = fs::OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        /// `FILE_SHARE_READ | FILE_SHARE_WRITE`, without `FILE_SHARE_DELETE`.
        const SHARE: u32 = 0x1 | 0x2;
        /// `FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS`: a link is opened
        /// itself, and a folder can be opened.
        const FLAGS: u32 = 0x0020_0000 | 0x0200_0000;
        options.share_mode(SHARE).custom_flags(FLAGS);
    }
    options.open(path)
}

/// Whether `opened`, the metadata of an open handle, is the entry `checked` described by
/// its path before. On Windows the handle is opened on the entry itself and pins it, so
/// there is nothing to compare.
fn same_entry(checked: &Metadata, opened: &Metadata) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        checked.dev() == opened.dev() && checked.ino() == opened.ino()
    }
    #[cfg(not(unix))]
    {
        let _ = (checked, opened);
        true
    }
}

/// How many names the open file `file`, whose metadata is `opened`, has: more than one for
/// a hard link.
fn names_of(file: &File, opened: &Metadata) -> io::Result<u64> {
    #[cfg(windows)]
    {
        let _ = opened;
        winapi_util::file::information(file).map(|information| information.number_of_links())
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let _ = file;
        Ok(opened.nlink())
    }
    #[cfg(not(any(windows, unix)))]
    {
        let _ = (file, opened);
        Ok(1)
    }
}

/// The project folder, held open for as long as the server lives.
#[derive(Debug)]
pub(crate) struct Root {
    path: PathBuf,
    _held: File,
}

impl Root {
    /// Resolves and opens the folder `root`.
    pub(crate) fn open(root: &Path) -> io::Result<Self> {
        let path = fs::canonicalize(root)?;
        let held = open_entry(&path)?;
        if !held.metadata()?.is_dir() {
            return Err(io::Error::other("it is not a folder"));
        }
        Ok(Self { path, _held: held })
    }

    /// The resolved path of the project folder.
    pub(crate) fn path(&self) -> &Path {
        &self.path
    }
}

/// An entry reached by [`walk`], held open together with every folder on the way.
#[derive(Debug)]
pub(crate) struct Held {
    chain: Vec<File>,
    path: PathBuf,
    is_dir: bool,
}

impl Held {
    /// The path of the entry; while it is held, it leads to the entry that was checked.
    pub(crate) fn path(&self) -> &Path {
        &self.path
    }

    /// Whether the entry is a folder.
    pub(crate) fn is_dir(&self) -> bool {
        self.is_dir
    }

    /// Reads the file through the handle that was checked: at most `max_bytes` bytes, and
    /// only one byte more to know that it is too large.
    pub(crate) fn read(&self, max_bytes: u64) -> Result<Vec<u8>, ReadError> {
        let file_error = |error: io::Error| ReadError::File {
            detail: error.to_string(),
        };
        let file = self
            .chain
            .last()
            .ok_or_else(|| file_error(io::Error::other("no file is held")))?;
        let mut bytes = Vec::new();
        file.take(max_bytes.saturating_add(1))
            .read_to_end(&mut bytes)
            .map_err(file_error)?;
        if u64::try_from(bytes.len()).is_ok_and(|found| found <= max_bytes) {
            Ok(bytes)
        } else {
            Err(ReadError::TooLarge {
                limit: usize::try_from(max_bytes).unwrap_or(usize::MAX),
            })
        }
    }
}

/// Whether the folder `parent` holds an entry named exactly `name`. Only asked for a link,
/// whose name cannot be checked by resolving it.
fn holds_exact_name(parent: &Path, name: &str) -> bool {
    fs::read_dir(parent).is_ok_and(|mut entries| {
        entries.any(|entry| entry.is_ok_and(|entry| entry.file_name() == name))
    })
}

/// Opens `relative`, a path inside `root` that has passed the text rules of
/// `easylabs-ir`, part by part, and holds every part open. `hidden` says whether entries
/// with the Windows attribute hidden or system may be reached.
///
/// A part that is missing, hidden or reached by a name other than its own name on disk
/// gives [`AccessError::NotFound`] for the whole path, so the error tells nothing about
/// what is closed. A link is refused ([`PathError::Link`]) when its own name was asked for.
pub(crate) fn walk(root: &Root, relative: &str, hidden: bool) -> Result<Held, AccessError> {
    let not_found = || AccessError::not_found(relative);
    let mut held = Held {
        chain: Vec::new(),
        path: root.path.clone(),
        is_dir: true,
    };
    let mut walked = String::new();
    for name in relative.split('/') {
        if !held.is_dir {
            return Err(not_found());
        }
        if !walked.is_empty() {
            walked.push('/');
        }
        walked.push_str(name);
        let io_error = |error: io::Error| {
            AccessError::Path(PathError::Io {
                path: shorten(&walked),
                detail: error.to_string(),
            })
        };
        let parent = held.path.clone();
        let path = parent.join(name);
        let checked = match fs::symlink_metadata(&path) {
            Ok(metadata) => metadata,
            Err(error)
                if matches!(error.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) =>
            {
                return Err(not_found());
            }
            Err(error) => return Err(io_error(error)),
        };
        let refuse = |metadata: &Metadata| -> Option<AccessError> {
            if !hidden && is_hidden_entry(metadata) {
                return Some(not_found());
            }
            if is_link(metadata) {
                return Some(if holds_exact_name(&parent, name) {
                    AccessError::Path(PathError::Link {
                        path: shorten(&walked),
                    })
                } else {
                    not_found()
                });
            }
            None
        };
        if let Some(error) = refuse(&checked) {
            return Err(error);
        }
        fault::meddle(&path);
        let file = match open_entry(&path) {
            Ok(file) => file,
            Err(error)
                if matches!(error.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) =>
            {
                return Err(not_found());
            }
            Err(error) => return Err(io_error(error)),
        };
        // From here on the entry is held: every check is made on what was opened.
        let opened = file.metadata().map_err(io_error)?;
        if let Some(error) = refuse(&opened) {
            return Err(error);
        }
        if !same_entry(&checked, &opened) {
            return Err(not_found());
        }
        // A file with another name too (a hard link) may be a file of someone else.
        if !opened.is_dir() && names_of(&file, &opened).map_err(io_error)? > 1 {
            return Err(AccessError::Path(PathError::Link {
                path: shorten(&walked),
            }));
        }
        // Its own name on disk, not a short name or another spelling of the case.
        let resolved = fs::canonicalize(&path).map_err(io_error)?;
        if resolved != path {
            return Err(not_found());
        }
        held.chain.push(file);
        held.path = path;
        held.is_dir = opened.is_dir();
    }
    Ok(held)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session_tests::folder;

    /// Makes `link` a link to the folder `target`: a junction on Windows, a symbolic link
    /// elsewhere, judged by its result.
    fn folder_link(link: &Path, target: &Path) {
        easylabs_ir::test_links::link_folder(link, target);
    }

    /// A project folder `project` with `graphs/main.json`, and next to it a folder
    /// `outside` with a file of the same name, in a folder that goes with the first value.
    fn layout(name: &str) -> (crate::session_tests::Scratch, PathBuf, PathBuf) {
        let base = folder(name);
        let root = base.join("project");
        let outside = base.join("outside");
        for made in [
            fs::create_dir_all(root.join("graphs")),
            fs::create_dir_all(&outside),
            fs::write(root.join("graphs/main.json"), "inside"),
            fs::write(outside.join("main.json"), "outside"),
        ] {
            assert!(made.is_ok(), "{made:?}");
        }
        (base, root, outside)
    }

    /// The file `graphs/main.json` of the project at `root`, held, and the project folder.
    fn held_graph(root: &Path) -> (Root, Held) {
        let opened = Root::open(root).and_then(|root| {
            walk(&root, "graphs/main.json", false)
                .map(|held| (root, held))
                .map_err(io::Error::other)
        });
        match opened {
            Ok(held) => held,
            Err(error) => panic!("{error:?}"),
        }
    }

    #[cfg(windows)]
    #[test]
    fn what_is_held_can_be_neither_renamed_nor_removed() {
        let (_base, root, _outside) = layout("access_held");
        let (_root, held) = held_graph(&root);
        let graphs = root.join("graphs");
        assert!(fs::rename(&graphs, root.join("moved")).is_err());
        assert!(fs::rename(graphs.join("main.json"), graphs.join("moved.json")).is_err());
        assert!(fs::remove_file(graphs.join("main.json")).is_err());
        assert_eq!(held.read(64), Ok(b"inside".to_vec()));
        drop(held);
        assert!(fs::rename(&graphs, root.join("moved")).is_ok());
    }

    /// Elsewhere what is held can be renamed all the same. What was checked is still what is
    /// read, whatever has its name by then.
    #[cfg(not(windows))]
    #[test]
    fn what_is_held_is_read_also_after_something_else_took_its_name() {
        let (_base, root, _outside) = layout("access_held");
        let (_root, held) = held_graph(&root);
        let graphs = root.join("graphs");
        assert!(fs::rename(&graphs, root.join("moved")).is_ok());
        assert!(fs::create_dir(&graphs).is_ok());
        assert!(fs::write(graphs.join("main.json"), "another file").is_ok());
        assert_eq!(held.read(64), Ok(b"inside".to_vec()));
    }

    /// On Windows the link itself is opened and seen as one. Elsewhere what it leads to is
    /// opened, and that is not the folder that was checked.
    #[test]
    fn a_part_swapped_between_check_and_open_is_not_followed() {
        let (_base, root, outside) = layout("access_swapped");
        let graphs = root.join("graphs");
        let swap_root = root.clone();
        fault::meddle_with(Some(Box::new(move |path: &Path| {
            if path.ends_with("graphs") {
                let moved = fs::rename(swap_root.join("graphs"), swap_root.join("graphs-old"));
                assert!(moved.is_ok(), "{moved:?}");
                folder_link(&swap_root.join("graphs"), &outside);
            }
        })));
        let result = Root::open(&root).map(|root| walk(&root, "graphs/main.json", false));
        fault::meddle_with(None);
        let Ok(result) = result else {
            panic!("{result:?}");
        };
        let read = result.and_then(|held| Ok(held.read(64)?));
        assert!(fs::symlink_metadata(&graphs).is_ok_and(|metadata| is_link(&metadata)));
        let refused = if cfg!(windows) {
            AccessError::Path(PathError::Link {
                path: "graphs".to_owned(),
            })
        } else {
            AccessError::not_found("graphs/main.json")
        };
        assert_eq!(read, Err(refused));
    }
}
