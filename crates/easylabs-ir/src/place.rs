//! Giving a file that is kept elsewhere a second place, such as a file of an installed
//! model a place in a project folder.
//!
//! This is part of the one way files get their names (see [`write_atomic`]): nothing is ever
//! replaced, the content is on the disk before it has the new name, and only the file whose
//! size and checksum were recorded is placed.
//!
//! [`write_atomic`]: crate::write_atomic

use crate::{
    RetryLimits, StreamError, VerifiedFile, VerifyError, WriteError, WriteLimits, WriteOptions,
    WriteStage, Written,
    atomic::flush_folder,
    came_to::{Came, Naming, settle},
    disk::{Disk, Removal, nothing_has_the_name, source_replaced, with_steps},
    verify_file, write_atomic_by,
    write_error::Failed,
};
use sha2::{Digest, Sha256};
use std::{
    io::{self, ErrorKind, Read, Write},
    path::Path,
};

/// How many bytes are copied at a time.
const CHUNK_BYTES: usize = 64 * 1024;

/// What [`link_or_copy`] did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Placed {
    /// Whether the new name is a second name of the same file (a hard link), which takes no
    /// space of its own. Otherwise the file is a copy.
    pub linked: bool,
    /// The size of the file, and the temporary file of a copy that could not be removed.
    pub written: Written,
}

/// Why [`link_or_copy`] placed nothing.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PlaceError {
    /// The file to be placed is not the file that was recorded, or could not be read.
    #[error(transparent)]
    Source(#[from] VerifyError),
    /// The new name could not be given.
    #[error(transparent)]
    Target(#[from] WriteError),
}

impl PlaceError {
    /// The stable code of the error it carries.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Source(error) => error.code(),
            Self::Target(error) => error.code(),
        }
    }
}

/// Gives the file `source` the additional name `path`: with a hard link where the file
/// system makes one, otherwise as a copy.
///
/// `source` has to have exactly `bytes` bytes and the SHA-256 checksum `sha256`; it is read
/// once to check that, under the rules of [`verify_file`], and stays open until it is
/// placed, so that on Windows no other program can change or replace it in between. A copy
/// is hashed again while it is written and gets its name only if its bytes are the recorded
/// ones.
///
/// Nothing is ever replaced: a taken name is [`WriteError::Exists`]. The folder of `path`
/// has to exist. A link that is refused for any other reason (another drive, a file system
/// without hard links, a file with too many names, a missing right) leads to the copy, so
/// the reason is not reported.
///
/// With a link both names lead to one file: a program that writes into the file in place
/// changes it under both names. EasyLabs never writes into a file in place, it replaces the
/// name, and it checks the checksum of a model file before every use.
pub fn link_or_copy(
    source: &Path,
    sha256: &str,
    bytes: u64,
    path: &Path,
    retry_limits: &RetryLimits,
) -> Result<Placed, PlaceError> {
    with_steps(|disk| link_or_copy_with(source, sha256, bytes, path, retry_limits, disk))
}

/// [`link_or_copy`], with the link made on the file system `disk`.
fn link_or_copy_with(
    source: &Path,
    sha256: &str,
    bytes: u64,
    path: &Path,
    retry_limits: &RetryLimits,
    disk: &dyn Disk,
) -> Result<Placed, PlaceError> {
    if path.file_name().is_none() {
        return Err(WriteError::no_file_name(path).into());
    }
    if disk.look(path).is_ok() {
        return Err(WriteError::exists(path, WriteStage::NothingWritten).into());
    }
    // Flushing needs the right to write on some systems, which the check below takes from
    // everyone, so it comes first. A file that cannot be flushed is copied.
    let flushed = disk.sync_file(source).is_ok();
    let checked = verify_file(source, sha256, Some(bytes), bytes)?;
    if flushed && link(&checked, path, disk)?.is_ok() {
        return Ok(Placed {
            linked: true,
            written: Written {
                bytes,
                left_over: None,
            },
        });
    }
    let limits = WriteLimits {
        max_bytes: bytes,
        retry: *retry_limits,
    };
    let written = write_atomic_by(path, WriteOptions { overwrite: false }, &limits, |target| {
        copy_checked(checked, target)
    })?;
    Ok(Placed {
        linked: false,
        written,
    })
}

/// Gives the checked file `checked` the additional name `path` with a hard link, and never
/// makes a copy: for a file whose second name has to be the very same file, such as that of a
/// program that runs, which Windows lets be replaced only while it has another name.
///
/// The content is not flushed: it is that of a file that has a name already. Nothing is ever
/// replaced: a taken name is [`WriteError::Exists`]. The folder of `path` has to exist.
///
/// # Errors
///
/// [`WriteError`] with the reason, for example on a drive that gives a file one name only.
/// Then there is no such name.
pub fn link_verified(checked: &VerifiedFile, path: &Path) -> Result<(), WriteError> {
    with_steps(|disk| {
        if path.file_name().is_none() {
            return Err(WriteError::no_file_name(path));
        }
        link(checked, path, disk)?.map_err(|error| {
            let failed = Failed::new("linking the file", error);
            WriteError::io(path, failed, WriteStage::TargetUnchanged, 1)
        })
    })
}

/// Gives the checked file the second name `path`; the reason if there is no such name
/// afterwards, and the file may be copied instead.
///
/// Only the file that was checked is linked. On Windows the link is made through a handle on
/// that very file. Elsewhere the name `source` is checked right before it is linked, and a
/// file put under it in that moment gets the name instead: such a link goes again. A file
/// another program put under `path` itself is never removed; the name is taken then.
fn link(
    checked: &VerifiedFile,
    path: &Path,
    disk: &dyn Disk,
) -> Result<io::Result<()>, WriteError> {
    // Without what tells the file apart from others nothing could prove the link.
    let Some(own) = checked.identity() else {
        return Ok(Err(ErrorKind::Unsupported.into()));
    };
    let replaced = || Ok(Err(source_replaced()));
    let unclear = |operation: &'static str, error: io::Error| {
        WriteError::io(path, Failed::new(operation, error), WriteStage::Unclear, 1)
    };
    match disk.link(checked.path(), Some(own), path) {
        Ok(()) => {}
        Err(error) if error.kind() == ErrorKind::AlreadyExists => {
            return Err(WriteError::exists(path, WriteStage::TargetUnchanged));
        }
        // A link can be made and report an error all the same.
        Err(error) => match settle(disk, Naming::Link, checked.path(), Some(own), path, error) {
            Ok(Came::Linked | Came::Renamed) => {}
            Ok(Came::Unknown(error)) => return Err(unclear("linking the file", error)),
            Err(error) => return Ok(Err(error)),
        },
    }
    let named = match disk.identity(path) {
        Ok(named) if named == own => {
            flush_folder(disk, path)?;
            return Ok(Ok(()));
        }
        Ok(named) => named,
        Err(error) if nothing_has_the_name(&error) => return replaced(),
        Err(error) => return Err(unclear("looking at the new name", error)),
    };
    // The new name goes again only while it is a second name of the file that has the name
    // of the source now: then the link was made to that file, and the file keeps its name.
    match disk.remove(path, named, Some(checked.path())) {
        Ok(Removal::Removed) => replaced(),
        Ok(Removal::Other | Removal::Alone) => {
            Err(WriteError::exists(path, WriteStage::TargetUnchanged))
        }
        Err(error) if nothing_has_the_name(&error) => replaced(),
        Err(error) => Err(unclear(
            "removing the link to a file that was replaced",
            error,
        )),
    }
}

/// Copies `checked` to `target` and fails at the end unless the bytes are the checked ones.
fn copy_checked(mut checked: VerifiedFile, target: &mut dyn Write) -> Result<(), StreamError> {
    let mut hasher = Sha256::new();
    let mut chunk = vec![0; CHUNK_BYTES];
    loop {
        let count = match checked.read(&mut chunk) {
            Ok(0) => break,
            Ok(count) => count,
            Err(error) if error.kind() == ErrorKind::Interrupted => continue,
            Err(error) => return Err(StreamError::Source(error)),
        };
        let piece = chunk.get(..count).unwrap_or_default();
        hasher.update(piece);
        target.write_all(piece)?;
    }
    if format!("{:x}", hasher.finalize()) == checked.sha256() {
        Ok(())
    } else {
        Err(StreamError::Source(io::Error::other(
            "the file changed while it was copied",
        )))
    }
}

#[cfg(test)]
mod tests {
    use super::{PlaceError, Placed, link_or_copy, link_or_copy_with};
    use crate::{
        RetryLimits,
        disk::{REAL_STEPS, Steps, real_link, real_remove, real_rename},
        fingerprint,
    };
    use std::{
        fs,
        io::{Error, ErrorKind},
        path::{Path, PathBuf},
    };

    /// A folder with `library/model.bin` and an empty folder `project`.
    struct Shelf(PathBuf);

    const CONTENT: &[u8] = b"the numbers of a model";

    impl Shelf {
        fn new(name: &str) -> Self {
            let root =
                std::env::temp_dir().join(format!("easylabs-place-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&root);
            fs::create_dir_all(root.join("library")).unwrap();
            fs::create_dir_all(root.join("project")).unwrap();
            fs::write(root.join("library/model.bin"), CONTENT).unwrap();
            Self(root)
        }

        fn source(&self) -> PathBuf {
            self.0.join("library/model.bin")
        }

        fn target(&self) -> PathBuf {
            self.0.join("project/model.bin")
        }

        /// The names in the folder `project`.
        fn placed(&self) -> Vec<String> {
            fs::read_dir(self.0.join("project"))
                .unwrap()
                .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
                .collect()
        }

        fn place(&self, steps: &Steps<'_>) -> Result<Placed, PlaceError> {
            link_or_copy_with(
                &self.source(),
                &fingerprint(CONTENT),
                CONTENT.len() as u64,
                &self.target(),
                &RetryLimits::NONE,
                steps,
            )
        }
    }

    impl Drop for Shelf {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn a_file_gets_a_second_name_and_survives_the_loss_of_the_first() {
        let shelf = Shelf::new("link");
        let placed = shelf.place(&REAL_STEPS).unwrap();
        assert!(placed.linked, "the folder for tests has hard links");
        assert_eq!(placed.written.bytes, CONTENT.len() as u64);
        assert_eq!(shelf.placed(), ["model.bin"]);
        // One file under two names: what is written into it shows under both.
        fs::write(shelf.source(), b"written in place").unwrap();
        assert_eq!(fs::read(shelf.target()).unwrap(), b"written in place");
        // Removing it from the library leaves it in the project.
        fs::remove_file(shelf.source()).unwrap();
        assert_eq!(fs::read(shelf.target()).unwrap(), b"written in place");
    }

    #[test]
    fn a_file_that_cannot_be_linked_is_copied() {
        for kind in [
            ErrorKind::Unsupported,
            ErrorKind::CrossesDevices,
            ErrorKind::TooManyLinks,
            ErrorKind::PermissionDenied,
        ] {
            let shelf = Shelf::new("copy");
            let refuse = |_: &Path, _: &Path| Err(Error::from(kind));
            let steps = Steps {
                link: &refuse,
                rename: &real_rename,
                remove: &real_remove,
            };
            let placed = shelf.place(&steps).unwrap();
            assert!(!placed.linked, "{kind:?}");
            assert_eq!(placed.written.left_over, None);
            assert_eq!(shelf.placed(), ["model.bin"]);
            fs::write(shelf.source(), b"written in place").unwrap();
            assert_eq!(fs::read(shelf.target()).unwrap(), CONTENT);
        }
    }

    #[test]
    fn a_link_that_was_made_and_reported_an_error_counts() {
        let shelf = Shelf::new("lost-answer");
        let lost = |from: &Path, to: &Path| {
            real_link(from, to)?;
            Err(Error::other("the answer was lost"))
        };
        let steps = Steps {
            link: &lost,
            rename: &real_rename,
            remove: &real_remove,
        };
        let placed = shelf.place(&steps).unwrap();
        assert!(placed.linked);
        assert_eq!(shelf.placed(), ["model.bin"]);
    }

    #[test]
    fn a_taken_name_is_never_replaced() {
        let shelf = Shelf::new("taken");
        fs::write(shelf.target(), b"mine").unwrap();
        let error = shelf.place(&REAL_STEPS).unwrap_err();
        assert_eq!(error.code(), "EL-IR-221", "{error}");
        assert_eq!(fs::read(shelf.target()).unwrap(), b"mine");
        // The name is taken by another program at the last moment.
        let shelf = Shelf::new("taken-late");
        let late = |from: &Path, to: &Path| {
            fs::write(to, b"mine")?;
            real_link(from, to)
        };
        let steps = Steps {
            link: &late,
            rename: &real_rename,
            remove: &real_remove,
        };
        let error = shelf.place(&steps).unwrap_err();
        assert_eq!(error.code(), "EL-IR-221", "{error}");
        assert_eq!(fs::read(shelf.target()).unwrap(), b"mine");
    }

    #[test]
    fn a_file_that_is_not_the_recorded_one_is_not_placed() {
        let shelf = Shelf::new("changed");
        let place = |sha256: &str, bytes: u64| {
            link_or_copy(
                &shelf.source(),
                sha256,
                bytes,
                &shelf.target(),
                &RetryLimits::NONE,
            )
            .unwrap_err()
        };
        let length = CONTENT.len() as u64;
        let other = place(&fingerprint(b"another file"), length);
        assert_eq!(other.code(), "EL-IR-314", "{other}");
        let longer = place(&fingerprint(CONTENT), length + 1);
        assert_eq!(longer.code(), "EL-IR-313", "{longer}");
        fs::remove_file(shelf.source()).unwrap();
        let gone = place(&fingerprint(CONTENT), length);
        assert_eq!(gone.code(), "EL-IR-311", "{gone}");
        assert!(shelf.placed().is_empty());
    }

    /// On Windows the checked file is open so that nobody can put another one in its place.
    #[cfg(not(windows))]
    #[test]
    fn a_link_to_a_file_that_was_replaced_goes_again() {
        let shelf = Shelf::new("replaced");
        let stranger = shelf.0.join("library/stranger.bin");
        fs::write(&stranger, b"another file altogether").unwrap();
        // The other file gets the name of the source right before the link is made.
        let swapped = |from: &Path, to: &Path| {
            real_rename(&stranger, from)?;
            real_link(from, to)
        };
        let steps = Steps {
            link: &swapped,
            rename: &real_rename,
            remove: &real_remove,
        };
        let placed = shelf.place(&steps).unwrap();
        assert!(!placed.linked);
        assert_eq!(fs::read(shelf.target()).unwrap(), CONTENT);
        assert_eq!(
            fs::read(shelf.source()).unwrap(),
            b"another file altogether"
        );
    }

    #[test]
    fn a_file_another_program_put_under_the_new_name_stays() {
        let shelf = Shelf::new("theirs");
        // Another program has replaced the new name by the time it is looked at.
        let replaced = |_: &Path, to: &Path| fs::write(to, b"theirs");
        let steps = Steps {
            link: &replaced,
            rename: &real_rename,
            remove: &real_remove,
        };
        let error = shelf.place(&steps).unwrap_err();
        assert_eq!(error.code(), "EL-IR-221", "{error}");
        assert_eq!(fs::read(shelf.target()).unwrap(), b"theirs");
        assert_eq!(fs::read(shelf.source()).unwrap(), CONTENT);
    }
}
