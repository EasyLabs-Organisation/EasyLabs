//! Removing a file an operation made, only while its name still holds that file.
//!
//! A step that made files removes them again when a later step fails. Removing by name
//! alone would remove whatever has the name by then, also a file another program put there
//! meanwhile. [`OwnFile`] remembers which file it was, and [`remove_own`] removes the name
//! only while it still holds that file: on Windows in one step, through a handle that keeps
//! other programs from renaming or replacing the name between the check and the removal;
//! elsewhere checked right before the removal, which leaves the window of a few system calls.
//!
//! On some file systems of Linux, ext4 among them, the next file often gets the number of
//! one that is gone. There a file made at another time counts as another file, also when it
//! has the same number.

use crate::{
    RetryLimits,
    came_to::{Holds, holds},
    disk::{
        Disk, Identity, Removal, identity_of_name, identity_of_open, nothing_has_the_name,
        with_steps,
    },
    retry::retry,
};
use std::{
    fs::{File, Metadata},
    io,
    path::Path,
    time::SystemTime,
};

/// A file an operation made, known by what it is and not only by its name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OwnFile {
    identity: Identity,
    /// When the file was made, where its number does not tell it apart for good.
    made: Option<SystemTime>,
}

impl OwnFile {
    /// The file `file` is open on. Taken while the operation still holds the file it
    /// wrote, it is exactly that file.
    ///
    /// # Errors
    ///
    /// The system cannot tell files apart.
    pub fn of_open(file: &File) -> io::Result<Self> {
        Ok(Self {
            identity: identity_of_open(file)?,
            made: made(|| file.metadata()),
        })
    }

    /// The file that has the name `path` now, without following a link. Between making
    /// the file and this call another program may have put its own file under the name;
    /// [`OwnFile::of_open`] has no such window.
    ///
    /// # Errors
    ///
    /// Nothing has the name, or the system cannot tell files apart.
    pub fn of_name(path: &Path) -> io::Result<Self> {
        Ok(Self {
            identity: identity_of_name(path)?,
            made: made(|| path.symlink_metadata()),
        })
    }
}

/// When the file that `metadata` describes was made, if that is needed to tell it apart and
/// the file system says it.
///
/// Only Linux needs it. NTFS, ReFS and APFS give no number twice, and on Windows and macOS
/// the time can change while the file stays the same.
fn made(metadata: impl FnOnce() -> io::Result<Metadata>) -> Option<SystemTime> {
    if cfg!(target_os = "linux") {
        metadata().ok()?.created().ok()
    } else {
        None
    }
}

/// Whether the name `path` holds a file that was made at another time than `own`.
fn made_anew(path: &Path, own: OwnFile) -> bool {
    own.made.is_some() && OwnFile::of_name(path).is_ok_and(|now| now.made != own.made)
}

/// What [`remove_own`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OwnRemoval {
    /// The name held the file and is gone.
    Removed,
    /// Nothing had the name, or the name does not hold the file any more although removing
    /// it reported an error.
    Gone,
    /// Another file has the name. It stays as it is.
    NotOurs,
}

/// Removes the name `path` only while it holds the file `own`. A name another program
/// holds open for a moment, as a virus scanner does, is tried again within `retry_limits`.
///
/// # Errors
///
/// The operating system refused the removal; the name stays.
pub fn remove_own(path: &Path, own: OwnFile, retry_limits: &RetryLimits) -> io::Result<OwnRemoval> {
    with_steps(|disk| remove_own_with(path, own, retry_limits, disk))
}

/// [`remove_own`] on the file system `disk`.
fn remove_own_with(
    path: &Path,
    own: OwnFile,
    retry_limits: &RetryLimits,
    disk: &dyn Disk,
) -> io::Result<OwnRemoval> {
    let removed = retry(retry_limits, || {
        if made_anew(path, own) {
            return Ok(Removal::Other);
        }
        disk.remove(path, own.identity, None)
    });
    match removed.result {
        Ok(Removal::Removed) => Ok(OwnRemoval::Removed),
        // Without a second name to keep, `Alone` cannot happen; it would mean the name
        // stays, as for another file.
        Ok(Removal::Other | Removal::Alone) => Ok(OwnRemoval::NotOurs),
        Err(error) if nothing_has_the_name(&error) => Ok(OwnRemoval::Gone),
        // A removal can take effect and report an error all the same.
        Err(_) if holds(disk, path, own.identity) == Holds::No || made_anew(path, own) => {
            Ok(OwnRemoval::Gone)
        }
        Err(error) => Err(error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::disk::{REAL_STEPS, Steps};
    use std::{fs, path::PathBuf, time::Duration};

    fn scratch(test: &str) -> PathBuf {
        let folder =
            std::env::temp_dir().join(format!("easylabs-own-{test}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).unwrap();
        folder
    }

    #[test]
    fn the_own_file_is_removed() {
        let folder = scratch("removed");
        let path = folder.join("made.txt");
        let file = File::create_new(&path).unwrap();
        let own = OwnFile::of_open(&file).unwrap();
        drop(file);
        let removed = remove_own(&path, own, &RetryLimits::NONE).unwrap();
        let gone = !path.exists();
        let again = remove_own(&path, own, &RetryLimits::NONE).unwrap();
        let _ = fs::remove_dir_all(&folder);
        assert_eq!(removed, OwnRemoval::Removed);
        assert!(gone);
        assert_eq!(again, OwnRemoval::Gone);
    }

    #[test]
    fn a_file_another_program_put_under_the_name_stays() {
        let folder = scratch("theirs");
        let path = folder.join("made.txt");
        let file = File::create_new(&path).unwrap();
        let own = OwnFile::of_open(&file).unwrap();
        drop(file);
        // Another program puts its own file under the name.
        let theirs = folder.join("theirs.txt");
        fs::write(&theirs, b"theirs").unwrap();
        fs::remove_file(&path).unwrap();
        fs::rename(&theirs, &path).unwrap();
        let result = remove_own(&path, own, &RetryLimits::NONE).unwrap();
        let kept = fs::read(&path).unwrap();
        let _ = fs::remove_dir_all(&folder);
        assert_eq!(result, OwnRemoval::NotOurs);
        assert_eq!(kept, b"theirs");
    }

    /// Another program removes the file and makes one of its own under the same name, which
    /// can get the number of the file that is gone.
    #[test]
    fn a_file_made_anew_under_the_name_stays() {
        let folder = scratch("anew");
        let path = folder.join("made.txt");
        let file = File::create_new(&path).unwrap();
        let own = OwnFile::of_open(&file).unwrap();
        drop(file);
        let make_anew = || {
            // A file system notes the time in steps of a few milliseconds.
            std::thread::sleep(Duration::from_millis(50));
            fs::remove_file(&path).unwrap();
            fs::write(&path, b"theirs").unwrap();
        };
        make_anew();
        let result = remove_own(&path, own, &RetryLimits::NONE);
        let kept = fs::read(&path);
        // The same after a removal that took effect and reported an error.
        fs::write(&path, b"ours").unwrap();
        let own = OwnFile::of_name(&path).unwrap();
        let lost = |_: &Path| -> io::Result<()> {
            make_anew();
            Err(io::Error::other("the answer was lost"))
        };
        let losing = Steps {
            remove: &lost,
            ..REAL_STEPS
        };
        let gone = remove_own_with(&path, own, &RetryLimits::NONE, &losing);
        let kept_too = fs::read(&path);
        let _ = fs::remove_dir_all(&folder);
        assert_eq!(result.unwrap(), OwnRemoval::NotOurs);
        assert_eq!(kept.unwrap(), b"theirs");
        assert_eq!(gone.unwrap(), OwnRemoval::Gone);
        assert_eq!(kept_too.unwrap(), b"theirs");
    }

    #[test]
    fn a_removal_that_took_effect_and_reported_an_error_is_done() {
        let folder = scratch("lost");
        let path = folder.join("made.txt");
        let file = File::create_new(&path).unwrap();
        let own = OwnFile::of_open(&file).unwrap();
        drop(file);
        let lost = |path: &Path| -> io::Result<()> {
            fs::remove_file(path)?;
            Err(io::Error::other("the answer was lost"))
        };
        let refused = |_: &Path| -> io::Result<()> { Err(io::Error::other("refused")) };
        let refusing = Steps {
            remove: &refused,
            ..REAL_STEPS
        };
        let losing = Steps {
            remove: &lost,
            ..REAL_STEPS
        };
        let stays = remove_own_with(&path, own, &RetryLimits::NONE, &refusing);
        let there = path.exists();
        let goes = remove_own_with(&path, own, &RetryLimits::NONE, &losing);
        let _ = fs::remove_dir_all(&folder);
        assert!(stays.is_err() && there, "{stays:?}");
        assert_eq!(goes.unwrap(), OwnRemoval::Gone);
    }

    #[test]
    fn a_folder_another_program_put_under_the_name_stays() {
        let folder = scratch("folder");
        let path = folder.join("made.txt");
        let file = File::create_new(&path).unwrap();
        let own = OwnFile::of_open(&file).unwrap();
        drop(file);
        fs::remove_file(&path).unwrap();
        fs::create_dir(&path).unwrap();
        let result = remove_own(&path, own, &RetryLimits::NONE).unwrap();
        let kept = path.is_dir();
        let _ = fs::remove_dir_all(&folder);
        assert_eq!(result, OwnRemoval::NotOurs);
        assert!(kept);
    }

    #[test]
    fn an_own_file_is_gone_once_its_folder_is_a_file() {
        let folder = scratch("below-a-file");
        let inner = folder.join("inner");
        fs::create_dir(&inner).unwrap();
        let path = inner.join("made.txt");
        fs::write(&path, b"made").unwrap();
        let own = OwnFile::of_name(&path).unwrap();
        fs::remove_dir_all(&inner).unwrap();
        fs::write(&inner, b"theirs").unwrap();
        let result = remove_own(&path, own, &RetryLimits::NONE);
        let kept = fs::read(&inner);
        let _ = fs::remove_dir_all(&folder);
        assert_eq!(result.unwrap(), OwnRemoval::Gone);
        assert_eq!(kept.unwrap(), b"theirs");
    }

    #[test]
    fn the_file_a_name_holds_is_the_file_made() {
        let folder = scratch("name");
        let path = folder.join("made.txt");
        let file = File::create_new(&path).unwrap();
        let by_handle = OwnFile::of_open(&file).unwrap();
        let by_name = OwnFile::of_name(&path).unwrap();
        let other = folder.join("other.txt");
        fs::write(&other, b"other").unwrap();
        let different = OwnFile::of_name(&other).unwrap();
        drop(file);
        let _ = fs::remove_dir_all(&folder);
        assert_eq!(by_handle, by_name);
        assert_ne!(by_handle, different);
    }
}
