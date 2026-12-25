//! Giving a finished folder its final name, never over anything.
//!
//! A new project, an export and a component are written into a temporary folder next to
//! their final place and then get its name in one step, so that whoever looks finds none
//! or the whole of it. [`rename_folder`] is that step for every crate.
//!
//! Where a folder has to take the place of another one, [`exchange_folders`] gives the two
//! each other's name in one step.

use crate::{
    RetryLimits, WriteError, WriteStage,
    came_to::{Came, Holds, Naming, holds, settle},
    disk::{Disk, Identity, REAL, identity_of_name, says_unsupported},
    retry::{Tried, retry},
    write_error::Failed,
};
use std::{
    io::{self, ErrorKind},
    path::Path,
};

/// Gives the folder `from`, which the caller made next to `to` and filled, the name `to`,
/// unless anything has that name: a file, an empty folder, a folder with something in it,
/// a link, also one that another program makes at the same moment. Nothing is ever
/// replaced.
///
/// On Windows the file system checks the name and renames in one step, on every file
/// system. Elsewhere the standard library has no rename that refuses a taken name: the name
/// is claimed first with an empty folder, which fails if anything has the name, and `from`
/// then takes the place of that empty folder. Another program that puts an empty folder of
/// its own in place of the claim in the moment between loses that empty folder; a file and
/// a folder with something in it are never replaced, since the system refuses both.
///
/// A step another program holds up for a moment, such as a scanner that holds a file in
/// `from`, is tried again for as long as `retry_limits` allows. A taken name is
/// [`WriteError::Exists`]; `from` then stays as it was. Both names have to be on the same
/// drive.
///
/// A rename that took effect and reported an error all the same, as when the connection to
/// a network drive drops, counts by what the names hold; where the system does not say, the
/// error is of the stage [`WriteStage::Unclear`].
pub fn rename_folder(from: &Path, to: &Path, retry_limits: &RetryLimits) -> Result<(), WriteError> {
    rename_folder_with(from, to, retry_limits, rename_folder_once)
}

/// [`rename_folder`] with `once` for one try of the rename.
fn rename_folder_with(
    from: &Path,
    to: &Path,
    retry_limits: &RetryLimits,
    once: impl Fn(&Path, &Path) -> io::Result<()>,
) -> Result<(), WriteError> {
    if to.file_name().is_none() {
        return Err(WriteError::no_file_name(to));
    }
    // The folder that is to get the name, told apart from every other. It stays open here, so
    // that no folder made after another program removed it passes for it.
    let folder = identity_of_name(from).ok();
    let _pin = folder.map(|folder| REAL.pin(from, folder));
    let Tried { result, attempts } = retry(retry_limits, || {
        once(from, to)
            .map(|()| Came::Renamed)
            .or_else(|error| settle(&REAL, Naming::Rename, from, folder, to, error))
    });
    match result {
        Ok(Came::Linked | Came::Renamed) => crate::disk::sync_folder(to).map_err(|error| {
            let failed = Failed::new("flushing the folder", error);
            WriteError::io(to, failed, WriteStage::Unclear, 1)
        }),
        Ok(Came::Unknown(error)) => {
            let failed = Failed::new(NAMING_THE_FOLDER, error);
            Err(WriteError::io(to, failed, WriteStage::Unclear, attempts))
        }
        Err(error) if error.kind() == ErrorKind::AlreadyExists => {
            Err(WriteError::exists(to, WriteStage::TargetUnchanged))
        }
        Err(error) => {
            let failed = Failed::new(NAMING_THE_FOLDER, error);
            Err(WriteError::io(
                to,
                failed,
                WriteStage::TargetUnchanged,
                attempts,
            ))
        }
    }
}

/// The step that gives a finished folder its name.
const NAMING_THE_FOLDER: &str = "giving the folder its name";

/// One try of [`rename_folder`]: [`ErrorKind::AlreadyExists`] if anything has the name.
#[cfg(windows)]
fn rename_folder_once(from: &Path, to: &Path) -> io::Result<()> {
    let folder = easylabs_caps::names::open_name(from)?;
    easylabs_caps::names::rename_open(&folder, to, false)
}

/// One try of [`rename_folder`]: [`ErrorKind::AlreadyExists`] if anything has the name.
#[cfg(not(windows))]
fn rename_folder_once(from: &Path, to: &Path) -> io::Result<()> {
    // Fails if anything has the name, also a dangling link.
    std::fs::create_dir(to)?;
    let claim = identity_of_name(to).ok();
    let Err(error) = std::fs::rename(from, to) else {
        return Ok(());
    };
    let still_claim = claim.is_some() && identity_of_name(to).ok() == claim;
    if still_claim {
        // The empty folder this try made goes again; one that got something in it in the
        // meantime is refused by the system and stays.
        let _ = std::fs::remove_dir(to);
        return Err(error);
    }
    // Another program put something of its own in place of the claim: the name is taken.
    if to.symlink_metadata().is_ok() {
        return Err(io::Error::from(ErrorKind::AlreadyExists));
    }
    Err(error)
}

/// Gives the folder `one` the name `other` and the folder `other` the name `one`, in one step:
/// at every moment each of the names leads to one of the two folders, whole, also after a
/// power failure.
///
/// Only macOS and Linux have such a step, and not for every file system. Elsewhere the error
/// is of the kind [`ErrorKind::Unsupported`], and both keep their names. Both have to be
/// folders on the same drive; a link is refused.
///
/// The step is tried again as [`rename_folder`] does. One that took effect and reported an
/// error all the same counts by what the names hold; where the system does not say, the error
/// is of the stage [`WriteStage::Unclear`].
pub fn exchange_folders(
    one: &Path,
    other: &Path,
    retry_limits: &RetryLimits,
) -> Result<(), WriteError> {
    exchange_folders_with(one, other, retry_limits, exchange_folders_once)
}

/// The step that gives two folders each other's name.
const EXCHANGING_THE_NAMES: &str = "giving two folders each other's name";

/// [`exchange_folders`] with `once` for one try of the step.
fn exchange_folders_with(
    one: &Path,
    other: &Path,
    retry_limits: &RetryLimits,
    once: impl Fn(&Path, &Path) -> io::Result<()>,
) -> Result<(), WriteError> {
    let failed = |path, error, stage, attempts| {
        WriteError::io(
            path,
            Failed::new(EXCHANGING_THE_NAMES, error),
            stage,
            attempts,
        )
    };
    let known = |path| {
        folder_known_by(path).map_err(|error| failed(path, error, WriteStage::TargetUnchanged, 1))
    };
    let (first, second) = (known(one)?, known(other)?);
    // Both stay open here, so that no folder made after another program removed one of them
    // passes for it.
    let _pins = [(one, first), (other, second)]
        .map(|(path, folder)| folder.map(|folder| REAL.pin(path, folder)));
    let Tried { result, attempts } = retry(retry_limits, || {
        once(one, other)
            .map(|()| Came::Renamed)
            .or_else(|error| settle_exchange((one, first), (other, second), error))
    });
    match result {
        Ok(Came::Linked | Came::Renamed) => [one, other]
            .into_iter()
            .try_for_each(crate::disk::sync_folder)
            .map_err(|error| {
                let failed = Failed::new("flushing the folder", error);
                WriteError::io(one, failed, WriteStage::Unclear, 1)
            }),
        Ok(Came::Unknown(error)) => Err(failed(one, error, WriteStage::Unclear, attempts)),
        Err(error) => Err(failed(one, error, WriteStage::TargetUnchanged, attempts)),
    }
}

/// What tells the folder `path` apart from every other; `None` on a file system that does not
/// number its files.
fn folder_known_by(path: &Path) -> io::Result<Option<Identity>> {
    if !path.symlink_metadata()?.is_dir() {
        return Err(ErrorKind::NotADirectory.into());
    }
    match identity_of_name(path) {
        Err(error) if error.kind() == ErrorKind::Unsupported => Ok(None),
        identity => identity.map(Some),
    }
}

/// Says what a try to exchange the names of two folders came to that reported `error`: each
/// comes with the folder it led to before. `Err` with the same error only if both still do, so
/// that the step may be tried again.
fn settle_exchange(
    (one, first): (&Path, Option<Identity>),
    (other, second): (&Path, Option<Identity>),
    error: io::Error,
) -> io::Result<Came> {
    // There is no such step here.
    if error.kind() == ErrorKind::Unsupported {
        return Err(error);
    }
    let (Some(first), Some(second)) = (first, second) else {
        return Ok(Came::Unknown(error));
    };
    let now = |at_one, at_other| {
        holds(&REAL, one, at_one) == Holds::Yes && holds(&REAL, other, at_other) == Holds::Yes
    };
    if now(first, second) {
        Err(error)
    } else if now(second, first) {
        Ok(Came::Renamed)
    } else {
        Ok(Came::Unknown(error))
    }
}

/// One try of [`exchange_folders`], or what a test of another crate put in its place.
fn exchange_folders_once(one: &Path, other: &Path) -> io::Result<()> {
    #[cfg(feature = "faults")]
    if let Some(chosen) = crate::faults::current() {
        return (chosen.exchange)(one, other);
    }
    exchange_names(one, other)
}

/// The step of the system. [`ErrorKind::Unsupported`] if the system or the file system has
/// none: Linux says of a file system without it that the call makes no sense.
pub(crate) fn exchange_names(one: &Path, other: &Path) -> io::Result<()> {
    easylabs_caps::exchange_names(one, other).map_err(|error| {
        if says_unsupported(&error) || error.kind() == ErrorKind::InvalidInput {
            io::Error::new(ErrorKind::Unsupported, error)
        } else {
            error
        }
    })
}

#[cfg(test)]
mod tests {
    use super::{
        exchange_folders, exchange_folders_with, rename_folder, rename_folder_once,
        rename_folder_with,
    };
    use crate::{RetryLimits, WriteError, WriteStage};
    use std::{
        fs, io,
        path::{Path, PathBuf},
        sync::atomic::{AtomicU32, Ordering},
    };

    /// A fresh folder that is removed when the value is dropped, also after a failure.
    struct Scratch(PathBuf);

    impl Scratch {
        fn new(test: &str) -> Self {
            static NEXT: AtomicU32 = AtomicU32::new(0);
            let folder = std::env::temp_dir().join(format!(
                "easylabs-ir-folder-{test}-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            let _ = fs::remove_dir_all(&folder);
            fs::create_dir_all(&folder).unwrap();
            Self(folder)
        }

        /// A finished temporary folder with one file in it.
        fn finished(&self, name: &str) -> PathBuf {
            let folder = self.0.join(name);
            fs::create_dir(&folder).unwrap();
            fs::write(folder.join("easylabs.toml"), b"ours").unwrap();
            folder
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn a_finished_folder_gets_a_free_name() {
        let scratch = Scratch::new("free");
        let from = scratch.finished(".project.1.0.tmp");
        let to = scratch.0.join("project");
        rename_folder(&from, &to, &RetryLimits::NONE).unwrap();
        assert_eq!(fs::read(to.join("easylabs.toml")).unwrap(), b"ours");
        assert!(from.symlink_metadata().is_err());
    }

    #[test]
    fn a_name_that_anything_has_is_never_replaced() {
        let scratch = Scratch::new("taken");
        for (index, kind) in ["file", "empty file", "empty folder", "full folder"]
            .into_iter()
            .enumerate()
        {
            let from = scratch.finished(&format!(".project.1.{index}.tmp"));
            let to = scratch.0.join(format!("project-{index}"));
            match kind {
                "file" => fs::write(&to, b"theirs").unwrap(),
                "empty file" => fs::write(&to, b"").unwrap(),
                "empty folder" => fs::create_dir(&to).unwrap(),
                _ => {
                    fs::create_dir(&to).unwrap();
                    fs::write(to.join("theirs.txt"), b"theirs").unwrap();
                }
            }
            let error = rename_folder(&from, &to, &RetryLimits::NONE).unwrap_err();
            assert_eq!(error.code(), "EL-IR-221", "{kind}: {error}");
            assert_eq!(error.stage(), crate::WriteStage::TargetUnchanged, "{kind}");
            match kind {
                "file" => assert_eq!(fs::read(&to).unwrap(), b"theirs", "{kind}"),
                "empty file" => assert_eq!(fs::read(&to).unwrap(), b"", "{kind}"),
                "empty folder" => assert_eq!(fs::read_dir(&to).unwrap().count(), 0, "{kind}"),
                _ => assert_eq!(
                    fs::read(to.join("theirs.txt")).unwrap(),
                    b"theirs",
                    "{kind}"
                ),
            }
            assert_eq!(
                fs::read(from.join("easylabs.toml")).unwrap(),
                b"ours",
                "{kind}"
            );
            // The message names the folder by its name only.
            assert!(
                !error.to_string().contains(&*scratch.0.to_string_lossy()),
                "{error}"
            );
        }
    }

    #[test]
    fn a_folder_that_got_its_name_despite_an_error_has_it() {
        let scratch = Scratch::new("lost-answer");
        let from = scratch.finished(".project.1.0.tmp");
        let to = scratch.0.join("project");
        let lost = |from: &Path, to: &Path| -> io::Result<()> {
            rename_folder_once(from, to)?;
            Err(io::Error::other("the answer was lost"))
        };
        rename_folder_with(&from, &to, &RetryLimits::NONE, lost).unwrap();
        assert_eq!(fs::read(to.join("easylabs.toml")).unwrap(), b"ours");
        // Another program took the folder away right after: nobody knows what happened,
        // and the error does not say that nothing did.
        let from = scratch.finished(".project.1.1.tmp");
        let to = scratch.0.join("project-2");
        let away = scratch.0.join("away");
        let taken = |from: &Path, to: &Path| -> io::Result<()> {
            rename_folder_once(from, to)?;
            fs::rename(to, &away)?;
            Err(io::Error::other("the answer was lost"))
        };
        let error = rename_folder_with(&from, &to, &RetryLimits::NONE, taken).unwrap_err();
        assert_eq!(error.stage(), WriteStage::Unclear, "{error}");
        // A rename that did nothing leaves the target as it was.
        let from = scratch.finished(".project.1.2.tmp");
        let refused = |_: &Path, _: &Path| -> io::Result<()> { Err(io::Error::other("refused")) };
        let error = rename_folder_with(&from, &to, &RetryLimits::NONE, refused).unwrap_err();
        assert_eq!(error.stage(), WriteStage::TargetUnchanged, "{error}");
        assert!(from.is_dir());
    }

    /// Another program removes the folder and makes one of its own under the new name, which
    /// on some file systems gets the number of the one that is gone.
    #[test]
    fn a_folder_made_once_ours_was_removed_never_passes_for_ours() {
        let scratch = Scratch::new("made-anew");
        let from = scratch.finished(".project.1.0.tmp");
        let to = scratch.0.join("project");
        let swapped = |from: &Path, to: &Path| -> io::Result<()> {
            fs::remove_dir_all(from)?;
            fs::create_dir(to)?;
            Err(io::Error::other("the answer was lost"))
        };
        let error = rename_folder_with(&from, &to, &RetryLimits::NONE, swapped).unwrap_err();
        assert_eq!(error.stage(), WriteStage::Unclear, "{error}");
        assert!(to.is_dir());
    }

    #[test]
    fn a_target_without_a_name_is_refused() {
        let scratch = Scratch::new("no-name");
        let from = scratch.finished(".project.1.0.tmp");
        let error = rename_folder(&from, &scratch.0.join("sub").join(".."), &RetryLimits::NONE)
            .unwrap_err();
        assert_eq!(error.code(), "EL-IR-222", "{error}");
    }

    /// Two folders, each with a file that says which one it is.
    fn two(scratch: &Scratch) -> (PathBuf, PathBuf) {
        let (one, other) = (scratch.0.join("one"), scratch.0.join("below/other"));
        for (folder, text) in [(&one, "one"), (&other, "other")] {
            fs::create_dir_all(folder).unwrap();
            fs::write(folder.join("who.txt"), text).unwrap();
        }
        (one, other)
    }

    /// Which of the two folders of [`two`] has the name `folder` now.
    fn who(folder: &Path) -> String {
        fs::read_to_string(folder.join("who.txt")).unwrap()
    }

    /// The exchange in three steps, for the systems that do not have it in one.
    fn swap(one: &Path, other: &Path) -> io::Result<()> {
        let between = other.with_file_name("between");
        fs::rename(other, &between)?;
        fs::rename(one, other)?;
        fs::rename(&between, one)
    }

    /// The kind of error the system reported.
    fn kind(error: &WriteError) -> io::ErrorKind {
        match error {
            WriteError::Io { kind, .. } => *kind,
            other => panic!("{other}"),
        }
    }

    #[test]
    fn two_folders_take_each_others_name_or_keep_their_own() {
        let scratch = Scratch::new("exchange");
        let (one, other) = two(&scratch);
        let done = exchange_folders(&one, &other, &RetryLimits::NONE);
        if cfg!(any(target_os = "macos", target_os = "linux")) {
            done.unwrap();
            assert_eq!((&*who(&one), &*who(&other)), ("other", "one"));
            exchange_folders(&one, &other, &RetryLimits::NONE).unwrap();
        } else {
            let error = done.unwrap_err();
            assert_eq!(kind(&error), io::ErrorKind::Unsupported, "{error}");
            assert_eq!(error.stage(), WriteStage::TargetUnchanged, "{error}");
        }
        assert_eq!((&*who(&one), &*who(&other)), ("one", "other"));
    }

    #[test]
    fn an_exchange_counts_by_what_the_names_hold_and_not_by_the_answer() {
        let scratch = Scratch::new("exchange-lost-answer");
        let (one, other) = two(&scratch);
        let lost = |one: &Path, other: &Path| -> io::Result<()> {
            swap(one, other)?;
            Err(io::Error::other("the answer was lost"))
        };
        exchange_folders_with(&one, &other, &RetryLimits::NONE, lost).unwrap();
        assert_eq!((&*who(&one), &*who(&other)), ("other", "one"));
        // A step that did nothing leaves both as they were.
        let refused = |_: &Path, _: &Path| -> io::Result<()> { Err(io::Error::other("refused")) };
        let error = exchange_folders_with(&one, &other, &RetryLimits::NONE, refused).unwrap_err();
        assert_eq!(error.stage(), WriteStage::TargetUnchanged, "{error}");
        assert_eq!((&*who(&one), &*who(&other)), ("other", "one"));
        // Half a step, which no system makes: nobody says that nothing happened.
        let away = scratch.0.join("away");
        let half = |one: &Path, _: &Path| -> io::Result<()> {
            fs::rename(one, &away)?;
            Err(io::Error::other("the answer was lost"))
        };
        let error = exchange_folders_with(&one, &other, &RetryLimits::NONE, half).unwrap_err();
        assert_eq!(error.stage(), WriteStage::Unclear, "{error}");
    }

    #[test]
    fn only_two_folders_that_are_there_are_exchanged() {
        let scratch = Scratch::new("exchange-what");
        let (one, other) = two(&scratch);
        let (missing, file) = (scratch.0.join("missing"), one.join("who.txt"));
        let never = |_: &Path, _: &Path| -> io::Result<()> { panic!("nothing is to be tried") };
        for (first, second, expected) in [
            (&one, &missing, io::ErrorKind::NotFound),
            (&missing, &other, io::ErrorKind::NotFound),
            (&file, &other, io::ErrorKind::NotADirectory),
        ] {
            let error =
                exchange_folders_with(first, second, &RetryLimits::NONE, never).unwrap_err();
            assert_eq!(kind(&error), expected, "{error}");
            assert_eq!(error.stage(), WriteStage::TargetUnchanged, "{error}");
        }
        assert_eq!((&*who(&one), &*who(&other)), ("one", "other"));
    }
}
