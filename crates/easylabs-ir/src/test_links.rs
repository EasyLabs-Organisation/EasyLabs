//! Links to folders for the tests of this and other crates, judged by their result alone, and
//! whether the rights of files and folders hold for them ([`rights_bind`]).
//!
//! Only with the feature `faults`, which a crate turns on for its tests alone.
//!
//! On Windows a link to a folder is a junction: it needs no special right on NTFS, unlike a
//! symbolic link, and `mklink /J` is the one tool of Windows itself that makes one. Whether
//! it worked is decided by the result alone: the exit code, a reparse point at the link,
//! and the link leading to its target. The output of `mklink` is in the language of the
//! system; it is only shown in an error, never read. On other systems the link is a
//! symbolic link.
//!
//! Some Windows sessions may not go through a junction: Windows refuses to follow one in a
//! session opened over the network, such as SSH, with `ERROR_UNTRUSTED_MOUNT_POINT`. The
//! junction is still made there, a program can still see it and refuse it, but nothing can
//! be read or written through it, and every call that follows it fails: also
//! [`Path::exists`] and [`Path::is_dir`], which then say `false` for a link that is there.
//! [`link_folder`] says which kind of session it is. A test checks a link without following
//! it ([`is_link`], [`fs::symlink_metadata`]); it goes through a link only after
//! [`Link::Followed`], and otherwise says with [`not_checked`] what it could not check.
//!
//! The variable `EASYLABS_TEST_LINKS=not-followed` plays such a session where links can be
//! followed: every link counts as [`Link::NotFollowed`], so that the tests can be run along
//! the way they take there.

use std::{fs, io::Write as _, panic::Location, path::Path};

/// `ERROR_UNTRUSTED_MOUNT_POINT`: this session may not go through a junction.
pub const UNTRUSTED_MOUNT_POINT: i32 = 448;

/// The variable that plays a session that may not go through a link.
pub const PLAY_VARIABLE: &str = "EASYLABS_TEST_LINKS";

/// The value of [`PLAY_VARIABLE`] that plays a session that may not go through a link.
pub const PLAY_NOT_FOLLOWED: &str = "not-followed";

/// What making a link gave.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Link {
    /// The link is there and leads to its target.
    Followed,
    /// The link is there, but this session may not go through it. A program can see and
    /// refuse it; a check that has to read or write through it cannot run here.
    NotFollowed,
}

/// Makes `link` a link to the folder `target`: a junction on Windows, a symbolic link
/// elsewhere. The folder that holds `link` and the folder `target` have to exist, and
/// `link` must not.
///
/// # Errors
///
/// A text that says what went wrong: the link could not be made, it is not there as a link,
/// or it leads somewhere else. A session that may not go through the link is no error but
/// [`Link::NotFollowed`].
pub fn try_link_folder(link: &Path, target: &Path) -> Result<Link, String> {
    make(link, target)?;
    if !is_link(link) {
        return Err(format!("{} is not there as a link", link.display()));
    }
    let meant = fs::canonicalize(target)
        .map_err(|error| format!("the target {} is not there: {error}", target.display()))?;
    match fs::canonicalize(link) {
        Ok(reached) if reached == meant => {
            if played_not_followed() {
                Ok(Link::NotFollowed)
            } else {
                Ok(Link::Followed)
            }
        }
        Err(error) if error.raw_os_error() == Some(UNTRUSTED_MOUNT_POINT) && cfg!(windows) => {
            Ok(Link::NotFollowed)
        }
        reached => Err(format!(
            "the link {} does not lead to {}: {reached:?}",
            link.display(),
            meant.display()
        )),
    }
}

/// Makes `link` a link to the folder `target`, see [`try_link_folder`], and says whether
/// this session may go through it. For a test that checks how a link is refused, which it
/// can do either way, but goes through the link only after [`Link::Followed`].
///
/// # Panics
///
/// If the link could not be made: the test then stops and says why.
#[track_caller]
pub fn link_folder(link: &Path, target: &Path) -> Link {
    match try_link_folder(link, target) {
        Ok(made) => made,
        Err(error) => panic!("{error}"),
    }
}

/// Makes `link` a link to the folder `target`, see [`try_link_folder`], for a test that has
/// to go through it. `false` if this session may not: the error output then says
/// "NOT CHECKED" with the place of the call (see [`not_checked`]), and the caller removes
/// what it made and ends without checking.
///
/// # Panics
///
/// If the link could not be made: the test then stops and says why.
#[must_use = "a test that goes on after `false` checks without the link it needs"]
#[track_caller]
pub fn link_folder_to_go_through(link: &Path, target: &Path) -> bool {
    match link_folder(link, target) {
        Link::Followed => true,
        Link::NotFollowed => {
            not_checked_at(
                Location::caller(),
                "this session may not go through a link to a folder (ERROR_UNTRUSTED_MOUNT_POINT), \
                 so the check that needs one did not run",
            );
            false
        }
    }
}

/// Removes the link `link` to a folder itself, never what it leads to: a junction goes as a
/// folder does, a symbolic link outside Windows as a file does.
///
/// # Panics
///
/// If it could not be removed: the test then stops and says why.
#[track_caller]
pub fn remove_link(link: &Path) {
    let removed = if cfg!(windows) {
        fs::remove_dir(link)
    } else {
        fs::remove_file(link)
    };
    if let Err(error) = removed {
        panic!("removing the link {} failed: {error}", link.display());
    }
}

/// Says on the error output, past the capture of the test harness, that the check `what`
/// did not run, with the place of the call. Every such line starts with "NOT CHECKED", so
/// that a run can count them: the test harness counts such a test as passed.
#[track_caller]
pub fn not_checked(what: &str) {
    not_checked_at(Location::caller(), what);
}

fn not_checked_at(place: &Location<'_>, what: &str) {
    let _ = writeln!(std::io::stderr(), "NOT CHECKED: {place} — {what}");
}

/// Whether the rights of files and folders, such as write protection, bind the user this
/// test runs as, for a test that needs them. On Unix the superuser may read and write
/// whatever they say, and in a container tests often run as that user: `made`, a file or
/// folder this test made, belongs to the superuser then. After `false` the error output says
/// "NOT CHECKED" with the place of the call (see [`not_checked`]), and the caller goes on
/// without that check.
#[must_use = "a test that goes on after `false` checks without the rights it needs"]
#[track_caller]
pub fn rights_bind(made: &Path) -> bool {
    #[cfg(unix)]
    let superuser = {
        use std::os::unix::fs::MetadataExt as _;
        fs::symlink_metadata(made).is_ok_and(|found| found.uid() == 0)
    };
    #[cfg(not(unix))]
    let superuser = {
        let _ = made;
        false
    };
    if superuser {
        not_checked_at(
            Location::caller(),
            "the rights of files and folders do not bind the superuser, so the check that needs \
             them did not run",
        );
    }
    !superuser
}

/// Whether `path` itself is a link: a symbolic link, a junction or another reparse point
/// on Windows. It never follows the link, so it answers also where the session may not go
/// through it, and for a link whose target is gone.
pub fn is_link(path: &Path) -> bool {
    let Ok(found) = fs::symlink_metadata(path) else {
        return false;
    };
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt as _;
        /// `FILE_ATTRIBUTE_REPARSE_POINT`.
        const REPARSE_POINT: u32 = 0x400;
        found.file_attributes() & REPARSE_POINT != 0
    }
    #[cfg(not(windows))]
    {
        found.file_type().is_symlink()
    }
}

/// Whether [`PLAY_VARIABLE`] plays a session that may not go through a link.
fn played_not_followed() -> bool {
    std::env::var_os(PLAY_VARIABLE).is_some_and(|value| value == PLAY_NOT_FOLLOWED)
}

/// Makes the link: `mklink /J` on Windows.
#[cfg(windows)]
fn make(link: &Path, target: &Path) -> Result<(), String> {
    let output = std::process::Command::new("cmd")
        .args(["/d", "/c", "mklink", "/J"])
        .arg(link)
        .arg(target)
        .output()
        .map_err(|error| format!("cmd.exe could not be started: {error}"))?;
    if output.status.success() {
        return Ok(());
    }
    Err(format!(
        "making the junction {} failed: mklink ended with {}, a link is {}there (its output, \
         for reading only: {} {})",
        link.display(),
        output.status,
        if is_link(link) { "" } else { "not " },
        String::from_utf8_lossy(&output.stdout).trim(),
        String::from_utf8_lossy(&output.stderr).trim()
    ))
}

/// Makes the link: a symbolic link.
#[cfg(unix)]
fn make(link: &Path, target: &Path) -> Result<(), String> {
    std::os::unix::fs::symlink(target, link).map_err(|error| {
        format!(
            "making the symbolic link {} failed: {error}",
            link.display()
        )
    })
}

/// No link can be made on this system.
#[cfg(not(any(windows, unix)))]
fn make(link: &Path, _target: &Path) -> Result<(), String> {
    Err(format!(
        "this system has no link to a folder for {}",
        link.display()
    ))
}
