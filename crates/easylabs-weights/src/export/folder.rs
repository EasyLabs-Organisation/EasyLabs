//! The export folder: where it may be, and how it appears whole or not at all.
//!
//! Every file of an export is written into a temporary folder next to the export folder,
//! `.<name>.<process>.<number>.tmp`. Only when every file is written and flushed does the
//! temporary folder take the name of the export folder, in one step. A reader therefore
//! finds a complete export or none; a crash leaves at most the temporary folder, whose name
//! marks it as one and which is safe to delete.

use super::ExportError;
use easylabs_ir::{
    RetryLimits, WriteError, Written, check_relative_path, is_device_name, remove_left_over,
    rename_folder,
};
use std::{
    fs,
    io::{self, ErrorKind},
    path::{Component, Path, PathBuf, Prefix},
    sync::atomic::{AtomicU32, Ordering},
    thread,
    time::Duration,
};

/// Folders an export may not go into.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ExportPlaces {
    /// The project folder the run belongs to: an export is output for other programs and
    /// goes outside it.
    pub project: Option<PathBuf>,
    /// The folder of the settings of EasyLabs.
    pub settings: Option<PathBuf>,
}

/// The longest name of the export folder, in bytes.
const MAX_NAME_BYTES: usize = 255;
/// How often a temporary folder is tried under a new name.
const TEMPORARY_ATTEMPTS: u32 = 1_000;
/// How often a step another program holds up for a moment is tried.
const HELD_ATTEMPTS: u32 = 40;
/// The pause between two tries of such a step.
const HELD_PAUSE: Duration = Duration::from_millis(50);

/// The export folder, checked.
#[derive(Debug)]
pub(crate) struct Target {
    /// The folder that holds the export folder, resolved by the file system.
    parent: PathBuf,
    /// The name of the export folder.
    name: String,
    /// Whether the export folder exists as an empty folder, which the export takes the
    /// place of.
    empty_folder: bool,
    /// The export folder as the caller wrote it, for messages.
    shown: String,
}

impl Target {
    /// Checks the export folder `path`, which messages name `shown`.
    ///
    /// Refused are: a path with a `..` part, the name of a Windows device in any part or a
    /// device path (`\\.\`), a name a folder cannot have, a folder that is a link or
    /// junction, something that exists and is not an empty folder, a folder whose parent
    /// does not exist, and a place inside `places`.
    pub(crate) fn check(
        path: &Path,
        shown: &str,
        places: &ExportPlaces,
    ) -> Result<Self, ExportError> {
        let refused = |reason: &str| ExportError::TargetName {
            shown: shown.to_owned(),
            reason: reason.to_owned(),
        };
        for component in path.components() {
            match component {
                Component::Prefix(prefix) if matches!(prefix.kind(), Prefix::DeviceNS(_)) => {
                    return Err(refused("it names a device, not a folder"));
                }
                Component::ParentDir => {
                    return Err(refused("it holds \"..\"; write the folder without it"));
                }
                Component::Normal(part) if is_device_name(&part.to_string_lossy()) => {
                    return Err(refused(
                        "a part of it is the name of a Windows device, such as CON or NUL",
                    ));
                }
                _ => {}
            }
        }
        let Some(Component::Normal(last)) = path.components().next_back() else {
            return Err(refused("it does not end in the name of a folder"));
        };
        let Some(name) = last.to_str() else {
            return Err(refused("its name is not valid text"));
        };
        check_relative_path(name, MAX_NAME_BYTES).map_err(|error| {
            refused(&match error {
                easylabs_ir::PathError::Invalid { reason, .. } => reason,
                other => other.to_string(),
            })
        })?;
        let parent = match path.parent() {
            Some(parent) if !parent.as_os_str().is_empty() => parent.to_owned(),
            _ => PathBuf::from("."),
        };
        let parent = fs::canonicalize(&parent)
            .and_then(|parent| {
                if parent.is_dir() {
                    Ok(parent)
                } else {
                    Err(io::Error::new(
                        ErrorKind::NotADirectory,
                        "it is not a folder",
                    ))
                }
            })
            .map_err(|error| ExportError::TargetParent {
                shown: shown.to_owned(),
                detail: error.to_string(),
            })?;
        let target = parent.join(name);
        let in_place = |place: &Option<PathBuf>| {
            place
                .as_ref()
                .and_then(|place| fs::canonicalize(place).ok())
                .is_some_and(|place| target.starts_with(place))
        };
        if in_place(&places.project) {
            return Err(ExportError::TargetInProject {
                shown: shown.to_owned(),
            });
        }
        if in_place(&places.settings) {
            return Err(ExportError::TargetInSettings {
                shown: shown.to_owned(),
            });
        }
        let empty_folder = match fs::symlink_metadata(&target) {
            Err(error) if easylabs_ir::nothing_at(&target, &error) => false,
            Err(error) => {
                return Err(ExportError::Folder {
                    operation: "looking at the export folder",
                    shown: shown.to_owned(),
                    detail: error.to_string(),
                });
            }
            Ok(metadata) if is_link(&metadata) => {
                return Err(ExportError::TargetLink {
                    shown: shown.to_owned(),
                });
            }
            Ok(metadata) if metadata.is_dir() => {
                let mut entries = fs::read_dir(&target).map_err(|error| ExportError::Folder {
                    operation: "reading the export folder",
                    shown: shown.to_owned(),
                    detail: error.to_string(),
                })?;
                if entries.next().is_some() {
                    return Err(ExportError::TargetExists {
                        shown: shown.to_owned(),
                    });
                }
                true
            }
            Ok(_) => {
                return Err(ExportError::TargetExists {
                    shown: shown.to_owned(),
                });
            }
        };
        Ok(Self {
            parent,
            name: name.to_owned(),
            empty_folder,
            shown: shown.to_owned(),
        })
    }

    /// The error of the step `operation` with the export folder.
    fn failed(&self, operation: &'static str, error: &io::Error) -> ExportError {
        ExportError::Folder {
            operation,
            shown: self.shown.clone(),
            detail: error.to_string(),
        }
    }

    /// Makes the empty temporary folder the files of the export are written into. It is
    /// removed again when the returned value is dropped, unless it was published.
    pub(crate) fn temporary(&self) -> Result<Temporary, ExportError> {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let mut last = None;
        for _ in 0..TEMPORARY_ATTEMPTS {
            let number = NEXT.fetch_add(1, Ordering::Relaxed);
            let path = self.parent.join(format!(
                ".{}.{}.{number}.tmp",
                self.name,
                std::process::id()
            ));
            match fs::create_dir(&path) {
                Ok(()) => {
                    return Ok(Temporary {
                        path,
                        armed: true,
                        shown: self.shown.clone(),
                    });
                }
                Err(error) if error.kind() == ErrorKind::AlreadyExists => last = Some(error),
                Err(error) => return Err(self.failed("making the temporary folder", &error)),
            }
        }
        let error = last.unwrap_or_else(|| io::Error::other("no name was tried"));
        Err(self.failed("making the temporary folder", &error))
    }

    /// Gives the temporary folder the name of the export folder, through the one way that
    /// never replaces anything ([`rename_folder`]). An empty export folder that was there
    /// when the export was checked is removed first; anything that has the name when the
    /// folder gets it, a file, a folder or a link, also one another program made a moment
    /// before, is never replaced, and the export fails with
    /// [`ExportError::TargetExists`]. A scanner that still reads a large file of the export
    /// is waited for ([`RetryLimits::LARGE_FOLDER`]).
    pub(crate) fn publish(&self, mut temporary: Temporary) -> Result<(), ExportError> {
        let target = self.parent.join(&self.name);
        if self.empty_folder {
            // Only an empty folder can be removed this way; one that got files meanwhile
            // stays, and naming the export then fails below.
            match held(|| fs::remove_dir(&target)) {
                Ok(()) => {}
                Err(error) if easylabs_ir::nothing_at(&target, &error) => {}
                Err(error) => return Err(self.failed("making room for the export", &error)),
            }
        }
        match rename_folder(&temporary.path, &target, &RetryLimits::LARGE_FOLDER) {
            Ok(()) => {
                temporary.armed = false;
                Ok(())
            }
            Err(error) => {
                if self.empty_folder {
                    // Puts the empty folder back, unless something has the name by now.
                    let _ = fs::create_dir(&target);
                }
                Err(match error {
                    WriteError::Exists { .. } => ExportError::TargetExists {
                        shown: self.shown.clone(),
                    },
                    WriteError::Io { detail, .. } => ExportError::Folder {
                        operation: "naming the export folder",
                        shown: self.shown.clone(),
                        detail,
                    },
                    other => ExportError::Folder {
                        operation: "naming the export folder",
                        shown: self.shown.clone(),
                        detail: other.to_string(),
                    },
                })
            }
        }
    }
}

/// The temporary folder of an export. Dropping it removes it with everything in it, unless
/// it was published.
#[derive(Debug)]
pub(crate) struct Temporary {
    path: PathBuf,
    armed: bool,
    /// The export folder as the caller wrote it, for messages.
    shown: String,
}

impl Temporary {
    /// The path of the file `name` inside the temporary folder.
    pub(crate) fn file(&self, name: &str) -> PathBuf {
        self.path.join(name)
    }

    /// The number of bytes `written` put into the file `name`, once the temporary folder
    /// holds nothing but the files of the export. A temporary file the write could not
    /// remove is removed now; if it stays, the export stops with its name, for this folder
    /// is to become the export with nothing else in it.
    pub(crate) fn settled(&self, name: &str, written: Written) -> Result<u64, ExportError> {
        let Some(left) = written.left_over else {
            return Ok(written.bytes);
        };
        let reason = match remove_left_over(&self.file(name), &RetryLimits::default()) {
            Ok(cleanup) => cleanup
                .failed
                .into_iter()
                .find(|failed| failed.path == left.path)
                .map_or_else(|| left.reason.clone(), |failed| failed.reason),
            Err(error) => error.to_string(),
        };
        if Path::new(&left.path).symlink_metadata().is_err() {
            return Ok(written.bytes);
        }
        Err(ExportError::Folder {
            operation: "removing a temporary file",
            shown: self.shown.clone(),
            detail: format!("the temporary file \"{}\" stays: {reason}", left.shown),
        })
    }
}

impl Drop for Temporary {
    fn drop(&mut self) {
        if self.armed {
            let _ = held(|| fs::remove_dir_all(&self.path));
        }
    }
}

/// Runs `step`, and again for a short time while another program holds a file it needs,
/// as a virus scanner or an indexer does on Windows for a moment.
fn held<T>(mut step: impl FnMut() -> io::Result<T>) -> io::Result<T> {
    let mut attempt = 1;
    loop {
        match step() {
            Err(error) if attempt < HELD_ATTEMPTS && is_held(&error) => {
                attempt += 1;
                thread::sleep(HELD_PAUSE);
            }
            result => return result,
        }
    }
}

/// Whether `error` says that another program holds the file for a moment.
fn is_held(error: &io::Error) -> bool {
    // ERROR_ACCESS_DENIED and ERROR_SHARING_VIOLATION.
    cfg!(windows) && matches!(error.raw_os_error(), Some(5 | 32))
}

/// `FILE_ATTRIBUTE_REPARSE_POINT`: the entry redirects to something else. Symbolic links
/// and junctions carry it.
#[cfg(windows)]
const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;

/// Whether the entry `metadata` describes, from [`fs::symlink_metadata`], is a link of any
/// kind.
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
